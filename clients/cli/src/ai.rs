//! `korri ai ask`: the AI interface's first caller (ADR 0121).
use crate::{
    error::CliError,
    module::{Context, Module},
    output::{self, Output},
};
use clap::{Arg, ArgAction, ArgMatches, Command};
use korrid::{
    ai::{AiAskOutcome, AiAskRequest},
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
        let response = context.rpc(&RpcRequest::AiAsk(AiAskRequest { question }))?;
        let human = match &response {
            RpcResponse::AiAsk(AiAskOutcome::Ok(answer)) => answer
                .answer
                .chars()
                .map(|c| match c {
                    '\n' | '\t' => c,
                    c if c.is_control() => '\u{fffd}',
                    c => c,
                })
                .collect(),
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
