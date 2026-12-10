//! The AI interface (ADR 0121): a typed question in, the answer text out,
//! or, with an answer schema, JSON that fits it. A provider plugin's `ai.ask` handler builds its vendor's
//! request and reads its vendor's answer; korrid sends the request with the
//! plugin's credential in place of `{credential:<name>}` (ADR 0117) in
//! request turns (ADR 0016). Providers
//! enforce an answer schema unevenly, so korrid checks the answer against it
//! itself (`schema.rs`). The question may carry attached files (their text,
//! read by the CLI) and, for one game, the tools of `tools.rs`. korrid runs
//! the conversation: when the plugin hands back the model's tool calls,
//! korrid runs them under its checks and calls the plugin again with every
//! round so far, until the model answers or `MAX_TOOL_ROUNDS` is reached.
//! An AI turn's POST may reach 1 MiB (`DownloadEngine::with_ai_turns`).

use std::sync::Arc;

use crate::plugin_secrets::Credentials;
use serde::{Deserialize, Serialize};

use crate::acquisition::{
    turns::{self, PluginHttpResponse, ProviderContext, ProviderError},
    DownloadEngine,
};
use crate::plugin::PluginRegistry;
use crate::RpcFailure;

/// The provider plugin's operation.
pub const AI_ASK: &str = "ai.ask";

/// The most rounds of tool calls in one question; the answer must come in
/// the next turn.
pub(crate) const MAX_TOOL_ROUNDS: usize = 8;
/// The most tool calls in one round.
const MAX_CALLS_PER_ROUND: usize = 16;

pub use tools::AiToolCall;

/// A file sent with the question: its name and its text.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiFile {
    pub name: String,
    pub text: String,
}

/// `app.ai.ask`: one question for the device's provider plugin.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiAskRequest {
    pub question: String,
    /// A JSON Schema the answer must fit. With one, the answer is JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<serde_json::Value>,
    /// Files sent with the question.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<AiFile>,
    /// A library game: the model may read and list inside its own folders.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
}

/// The answer, and the plugin that gave it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiAnswer {
    pub plugin_id: String,
    pub answer: String,
    /// The answer as JSON, present when the request had a schema; korrid
    /// checked that it fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json: Option<serde_json::Value>,
    /// The tool calls korrid ran for the model, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<AiToolCall>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum AiAskOutcome {
    Ok(AiAnswer),
    Err(RpcFailure),
}

/// `ai.ask` handler input: the question, its files and tools, every round
/// of tool calls so far, and this turn's responses.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AskInput<'a> {
    question: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    schema: Option<&'a serde_json::Value>,
    #[serde(skip_serializing_if = "<[AiFile]>::is_empty")]
    files: &'a [AiFile],
    #[serde(skip_serializing_if = "<[tools::ToolSpec]>::is_empty")]
    tools: &'a [tools::ToolSpec],
    #[serde(skip_serializing_if = "<[Round]>::is_empty")]
    rounds: &'a [Round],
    responses: Vec<PluginHttpResponse>,
}

/// One round of tool calls: the model's message as the plugin keeps it
/// (opaque to korrid) and korrid's results.
#[derive(Serialize)]
struct Round {
    message: serde_json::Value,
    results: Vec<tools::ToolResult>,
}

/// What an `ai.ask` turn ends with: the answer text, or the model's tool
/// calls, `{_tag: "ToolCalls", message, calls}`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Reply {
    Answer(String),
    ToolCalls(ToolCalls),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolCalls {
    #[serde(rename = "_tag")]
    tag: ToolCallsTag,
    message: serde_json::Value,
    calls: Vec<tools::ToolCall>,
}

#[derive(Deserialize)]
enum ToolCallsTag {
    ToolCalls,
}

/// A question as korrid sends it.
pub(crate) struct Ask<'a> {
    pub question: &'a str,
    pub schema: Option<&'a serde_json::Value>,
    pub files: &'a [AiFile],
    pub roots: Option<&'a tools::Roots>,
}

pub(crate) async fn ask(state: &crate::AppState, request: AiAskRequest) -> AiAskOutcome {
    let roots = match &request.game {
        Some(game) => {
            let game = game.clone();
            match crate::library_paths::on_host_worker(state, move |host| {
                tools::game_roots(&host, &game)
            })
            .await
            {
                Ok(roots) => Some(roots),
                Err(failure) => return AiAskOutcome::Err(failure),
            }
        }
        None => None,
    };
    let state = state.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        let (_, registry) = state.acquisition_context()?;
        prepare(
            &registry,
            crate::plugin_secrets::AdminCredentials::from_env(),
        )
    })
    .await
    .unwrap_or_else(|_| {
        Err(failure(
            "AiUnavailable",
            "Korri could not read its plugins.",
        ))
    });
    match prepared {
        Ok((context, engine)) => {
            converse(
                &engine,
                &context,
                Ask {
                    question: &request.question,
                    schema: request.schema.as_ref(),
                    files: &request.files,
                    roots: roots.as_ref(),
                },
            )
            .await
        }
        Err(failure) => AiAskOutcome::Err(failure),
    }
}

/// ADR 0121, slice E: a plugin may call the AI interface only when it
/// declares `usesAi`, which the person accepted when they installed it.
pub(crate) fn may_call(registry: &PluginRegistry, caller: &str) -> Result<(), RpcFailure> {
    match registry.plugin(caller) {
        Some(plugin) if plugin.uses_ai() => Ok(()),
        Some(_) => Err(failure(
            "AiNotDeclared",
            format!("{caller} does not declare usesAi, so it may not call the AI interface."),
        )),
        None => Err(failure(
            "AiNotDeclared",
            format!("{caller} is not an installed plugin."),
        )),
    }
}

/// The one enabled plugin with an `ai.ask` handler, its turn context and
/// the engine its turns use. Reading the registry evaluates plugins: the
/// caller runs this off the async threads.
pub(crate) fn prepare(
    registry: &PluginRegistry,
    credentials: Credentials,
) -> Result<(ProviderContext, DownloadEngine), RpcFailure> {
    let providers: Vec<&str> = registry
        .enabled_plugin_ids()
        .into_iter()
        .filter(|id| {
            registry.plugin_source(id).is_ok_and(|source| {
                crate::script::has_plugin_operation_snapshot(&source, AI_ASK) == Ok(true)
            })
        })
        .collect();
    let id = match providers.as_slice() {
        [id] => *id,
        [] => {
            return Err(failure(
                "NoAiProvider",
                "No AI provider plugin is on. Install one, such as @korri:chat-completions.",
            ))
        }
        many => {
            return Err(failure(
                "AiProviderAmbiguous",
                format!(
                    "More than one AI provider plugin is on ({}). Turn all but one off.",
                    many.join(", ")
                ),
            ))
        }
    };
    let source = registry
        .plugin_source(id)
        .map_err(|error| failure("AiUnavailable", error.to_string()))?;
    let context = ProviderContext {
        provider_id: id.to_owned(),
        plugin_id: id.to_owned(),
        source: Arc::new(source),
        credentials,
    };
    // ADR 0113: an owner-placed folder may reach private and tailnet
    // addresses, such as the owner's AI gateway.
    let engine = if registry.owner_placed(id) {
        DownloadEngine::for_private_network()
    } else {
        DownloadEngine::default()
    };
    Ok((context, engine.with_ai_turns()))
}

/// A question with no files and no tools.
#[cfg(test)]
pub(crate) async fn answer(
    engine: &DownloadEngine,
    context: &ProviderContext,
    question: &str,
    schema: Option<&serde_json::Value>,
) -> AiAskOutcome {
    converse(
        engine,
        context,
        Ask {
            question,
            schema,
            files: &[],
            roots: None,
        },
    )
    .await
}

/// Run the conversation to its answer text: the plugin's `ai.ask` turns,
/// and between them the tool calls the model asks for. With a schema, check
/// that the answer is JSON that fits it.
pub(crate) async fn converse(
    engine: &DownloadEngine,
    context: &ProviderContext,
    ask: Ask<'_>,
) -> AiAskOutcome {
    let question = ask.question.trim();
    if question.is_empty() {
        return AiAskOutcome::Err(failure("InvalidQuestion", "Type a question."));
    }
    // A schema Korri cannot use is refused before anything is sent.
    let checker = match ask.schema.map(schema::AnswerSchema::compile).transpose() {
        Ok(checker) => checker,
        Err(failure) => return AiAskOutcome::Err(failure),
    };
    let specs = ask.roots.map(tools::specs).unwrap_or_default();
    let mut rounds: Vec<Round> = Vec::new();
    let mut history: Vec<AiToolCall> = Vec::new();
    let answer = loop {
        let input = |responses| {
            serde_json::to_string(&AskInput {
                question,
                schema: ask.schema,
                files: ask.files,
                tools: &specs,
                rounds: &rounds,
                responses,
            })
        };
        let calls = match turns::run(engine, context, AI_ASK, input, turns::decode_turn::<Reply>)
            .await
        {
            Ok(Reply::Answer(answer)) => break answer,
            Ok(Reply::ToolCalls(calls)) => calls,
            Err(error) => return AiAskOutcome::Err(provider_failure(error, &context.plugin_id)),
        };
        let ToolCalls {
            tag: ToolCallsTag::ToolCalls,
            message,
            calls,
        } = calls;
        let Some(roots) = ask.roots else {
            return AiAskOutcome::Err(failure(
                "ProviderFailed",
                "The model asked for a tool, but this question has none.",
            ));
        };
        if rounds.len() == MAX_TOOL_ROUNDS {
            return AiAskOutcome::Err(failure(
                "AiToolRoundsExceeded",
                format!(
                    "The model still asked for tools after {MAX_TOOL_ROUNDS} rounds. Korri stopped it."
                ),
            ));
        }
        if calls.is_empty() || calls.len() > MAX_CALLS_PER_ROUND {
            return AiAskOutcome::Err(failure(
                "ProviderFailed",
                format!("A round must hold 1 to {MAX_CALLS_PER_ROUND} tool calls."),
            ));
        }
        let roots = roots.clone();
        let ran = tokio::task::spawn_blocking(move || {
            calls
                .iter()
                .map(|call| tools::run(&roots, call))
                .collect::<Vec<_>>()
        })
        .await;
        let Ok(ran) = ran else {
            return AiAskOutcome::Err(failure("AiUnavailable", "A tool call was interrupted."));
        };
        let (results, seen): (Vec<_>, Vec<_>) = ran.into_iter().unzip();
        log::info!("ai: tool round {}: {:?}", rounds.len() + 1, seen);
        history.extend(seen);
        rounds.push(Round { message, results });
    };
    let json = match checker.map(|checker| checker.check(&answer)).transpose() {
        Ok(json) => json,
        Err(failure) => return AiAskOutcome::Err(failure),
    };
    AiAskOutcome::Ok(AiAnswer {
        plugin_id: context.provider_id.clone(),
        answer,
        json,
        tool_calls: history,
    })
}

fn provider_failure(error: ProviderError, plugin_id: &str) -> RpcFailure {
    match error {
        ProviderError::CredentialMissing { name } => failure(
            "CredentialMissing",
            format!(
                "Set the key first: korri plugins credential set {plugin_id} {name} --credential-stdin"
            ),
        ),
        ProviderError::Unreachable(_) => failure(
            "ProviderUnreachable",
            "The AI provider is not answering. Check the address and the connection.",
        ),
        ProviderError::Unauthorized => failure(
            "CredentialUnauthorized",
            "The AI provider refused the plugin's key.",
        ),
        // Redacted of the key by `turns::run`; the plugin's own words.
        ProviderError::Failed(why) => failure("ProviderFailed", why),
        ProviderError::CredentialRepeated { host } => failure(
            "ProviderFailed",
            format!("{host} repeated the plugin's key. Korri did not use that answer."),
        ),
    }
}

pub(crate) fn failure(code: &str, message: impl Into<String>) -> RpcFailure {
    RpcFailure::new(code, message)
}

mod schema;
pub(crate) mod tools;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod conversation_tests;
