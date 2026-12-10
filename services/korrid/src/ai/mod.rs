//! The AI interface, first slice (ADR 0121): a typed question in, the
//! answer text out. A provider plugin's `ai.ask` handler builds its vendor's
//! request and reads its vendor's answer; korrid sends the request with the
//! plugin's credential (ADR 0034) in request turns (ADR 0016). No files, no
//! answer schema, no tools: the acquisition POST limit (8,192 characters)
//! and the plugin's own `timeoutMs` stay as they are.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::acquisition::{
    turns::{self, PluginHttpResponse, ProviderContext, ProviderError},
    DownloadEngine,
};
use crate::plugin::PluginRegistry;
use crate::RpcFailure;

/// The provider plugin's operation.
pub const AI_ASK: &str = "ai.ask";

/// `app.ai.ask`: one question for the device's provider plugin.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiAskRequest {
    pub question: String,
}

/// The answer, and the plugin that gave it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiAnswer {
    pub plugin_id: String,
    pub answer: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum AiAskOutcome {
    Ok(AiAnswer),
    Err(RpcFailure),
}

/// `ai.ask` handler input: the question and the responses so far.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AskInput<'a> {
    question: &'a str,
    responses: Vec<PluginHttpResponse>,
}

pub(crate) async fn ask(state: &crate::AppState, request: AiAskRequest) -> AiAskOutcome {
    let state = state.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        let (_, registry) = state.acquisition_context()?;
        let secrets = crate::plugin_secrets::PluginSecrets::new(state.private_state_root());
        prepare(&registry, &secrets)
    })
    .await
    .unwrap_or_else(|_| {
        Err(failure(
            "AiUnavailable",
            "Korri could not read its plugins.",
        ))
    });
    match prepared {
        Ok((context, engine)) => answer(&engine, &context, &request.question).await,
        Err(failure) => AiAskOutcome::Err(failure),
    }
}

/// The one enabled plugin with an `ai.ask` handler, its turn context and
/// the engine its turns use. Reading the registry evaluates plugins: the
/// caller runs this off the async threads.
pub(crate) fn prepare(
    registry: &PluginRegistry,
    secrets: &crate::plugin_secrets::PluginSecrets,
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
    let credential = registry
        .plugin_credential_host(id)
        .map(|host| {
            secrets
                .credential_declared(id, host, registry.plugin_credential_token_url(id))
                .map_err(|_| failure("AiUnavailable", "Korri could not read the plugin's key."))?
                .map(Arc::new)
                .ok_or_else(|| {
                    failure(
                        "CredentialMissing",
                        format!("Set the key first: korri plugins credential set {id}"),
                    )
                })
        })
        .transpose()?;
    let context = ProviderContext {
        provider_id: id.to_owned(),
        source: Arc::new(source),
        hosts: Arc::new(registry.plugin_hosts(id).to_vec()),
        credential,
    };
    // ADR 0113: an owner-placed folder may reach its declared names on
    // private and tailnet addresses, such as the owner's AI gateway.
    let engine = if registry.owner_placed(id) {
        DownloadEngine::for_private_network()
    } else {
        DownloadEngine::default()
    };
    Ok((context, engine.with_json_posts()))
}

/// Run the plugin's `ai.ask` turns to its answer text.
pub(crate) async fn answer(
    engine: &DownloadEngine,
    context: &ProviderContext,
    question: &str,
) -> AiAskOutcome {
    let question = question.trim().to_owned();
    if question.is_empty() {
        return AiAskOutcome::Err(failure("InvalidQuestion", "Type a question."));
    }
    let input = move |responses| {
        serde_json::to_string(&AskInput {
            question: &question,
            responses,
        })
    };
    match turns::run(engine, context, AI_ASK, input, turns::decode_turn::<String>).await {
        Ok(answer) => AiAskOutcome::Ok(AiAnswer {
            plugin_id: context.provider_id.clone(),
            answer,
        }),
        Err(error) => AiAskOutcome::Err(match error {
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
        }),
    }
}

fn failure(code: &str, message: impl Into<String>) -> RpcFailure {
    RpcFailure::new(code, message)
}

#[cfg(test)]
mod tests;
