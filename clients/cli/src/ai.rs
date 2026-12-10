//! `korri ai ask`: the AI interface's first caller (ADR 0121).
use crate::{
    error::CliError,
    module::{Context, Module},
    output::{self, Output},
};
use clap::{Arg, ArgAction, ArgMatches, Command};
use korrid::{
    ai::{AiAskOutcome, AiAskRequest, AiFile},
    RpcRequest, RpcResponse,
};

pub struct Ai;
impl Module for Ai {
    fn command(&self) -> Command {
        Command::new("ai")
            .about("Ask this device's AI provider plugin")
            .subcommand_required(true)
            .subcommand(
                Command::new("ask")
                    .about("Send a typed question and print the answer")
                    .arg(
                        Arg::new("schema")
                            .long("schema")
                            .value_name("FILE")
                            .help("A JSON Schema file; the answer is JSON that fits it"),
                    )
                    .arg(
                        Arg::new("file")
                            .long("file")
                            .value_name("PATH")
                            .action(ArgAction::Append)
                            .help("Send this text file's contents with the question; repeatable"),
                    )
                    .arg(
                        Arg::new("game")
                            .long("game")
                            .value_name("GAME_ID")
                            .help("Let the model read and list inside this game's own folders"),
                    )
                    .arg(
                        Arg::new("question")
                            .value_name("QUESTION")
                            .required(true)
                            .num_args(1..)
                            .action(ArgAction::Append),
                    ),
            )
    }

    fn run(&self, args: &ArgMatches, context: &Context) -> Result<Output, CliError> {
        let Some(("ask", args)) = args.subcommand() else {
            return Err(CliError::usage("Choose ai ask."));
        };
        let question = args
            .get_many::<String>("question")
            .into_iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        let schema = args
            .get_one::<String>("schema")
            .map(|path| read_schema(path))
            .transpose()?;
        let files = args
            .get_many::<String>("file")
            .into_iter()
            .flatten()
            .map(|path| read_file(path))
            .collect::<Result<Vec<_>, _>>()?;
        let game = args.get_one::<String>("game").cloned();
        let response = context.rpc(&RpcRequest::AiAsk(AiAskRequest {
            question,
            schema,
            files,
            game,
        }))?;
        let human = match &response {
            RpcResponse::AiAsk(AiAskOutcome::Ok(answer)) => {
                let calls = answer.tool_calls.iter().map(|call| {
                    format!(
                        "tool: {} {} -> {}\n",
                        output::text(&call.name),
                        output::text(&call.path),
                        output::text(&call.outcome)
                    )
                });
                let text: String = answer
                    .json
                    .as_ref()
                    .map_or_else(
                        || answer.answer.clone(),
                        |json| serde_json::to_string_pretty(json).unwrap_or_default(),
                    )
                    .chars()
                    .map(|c| match c {
                        '\n' | '\t' => c,
                        c if c.is_control() => '\u{fffd}',
                        c => c,
                    })
                    .collect();
                calls.chain(std::iter::once(text)).collect()
            }
            RpcResponse::AiAsk(AiAskOutcome::Err(failure)) => format!(
                "AI: {} ({})",
                output::text(&failure.message),
                output::text(&failure.code)
            ),
            _ => output::unknown("AI", &response),
        };
        Ok(Output::one(response, human))
    }
}

/// The CLI reads each file as the person running it, and sends its text:
/// korrid never opens a path the CLI names.
fn read_file(path: &str) -> Result<AiFile, CliError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CliError::usage(format!("Cannot read {path} as text: {error}")))?;
    Ok(AiFile {
        name: path.to_owned(),
        text,
    })
}

fn read_schema(path: &str) -> Result<serde_json::Value, CliError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CliError::usage(format!("Cannot read the schema {path}: {error}")))?;
    serde_json::from_str(&text)
        .map_err(|error| CliError::usage(format!("The schema {path} is not JSON: {error}")))
}
