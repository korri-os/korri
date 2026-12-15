//! `korri saves cloud [play-anyway|retry]`: the Steam Cloud question a launch
//! on this device waits at (Core ADR 0083). The screen asks it with Play
//! anyway and Retry; a launch started over SSH needs the same answer here.
use crate::output;
use clap::{builder::PossibleValuesParser, Arg, ArgMatches, Command};
use korrid::{
    steam_engine::cloud_answer::{
        CloudAnswer, SavesCloud, SavesCloudOutcome, SavesCloudQuestion, SavesCloudRequest,
    },
    RpcRequest, RpcResponse,
};

pub(crate) const COMMAND: &str = "cloud";

pub(crate) fn command(command: Command) -> Command {
    command.subcommand(
        Command::new(COMMAND)
            .about("Show or answer the Steam Cloud question a launch here waits at")
            .arg(
                Arg::new("answer")
                    .value_name("ANSWER")
                    .value_parser(PossibleValuesParser::new(["play-anyway", "retry"]))
                    .help("play-anyway starts with the save in Steam Cloud now; retry asks Steam again"),
            ),
    )
}

pub(crate) fn request(args: &ArgMatches) -> RpcRequest {
    RpcRequest::SavesCloud(SavesCloudRequest {
        answer: args
            .get_one::<String>("answer")
            .map(|answer| match answer.as_str() {
                "play-anyway" => CloudAnswer::PlayAnyway,
                _ => CloudAnswer::Retry,
            }),
    })
}

pub(crate) fn human(response: &RpcResponse) -> Option<String> {
    let RpcResponse::SavesCloud(SavesCloudOutcome::Ok(cloud)) = response else {
        return None;
    };
    Some(describe(cloud))
}

fn describe(cloud: &SavesCloud) -> String {
    let Some(question) = &cloud.question else {
        return "No launch waits at a Steam Cloud question.".into();
    };
    let asked = asked(question);
    match cloud.answered {
        Some(CloudAnswer::PlayAnyway) => format!("{asked}\nAnswered: play anyway."),
        Some(CloudAnswer::Retry) => format!("{asked}\nAnswered: retry."),
        None => format!("{asked}\nAnswer with: korri saves cloud play-anyway|retry"),
    }
}

fn asked(question: &SavesCloudQuestion) -> String {
    let operations = question
        .operations
        .iter()
        .map(|operation| match &operation.machine {
            Some(machine) => format!(
                "{} from {}",
                output::text(&operation.operation),
                output::text(machine)
            ),
            None => output::text(&operation.operation),
        })
        .collect::<Vec<_>>();
    format!(
        "Launch {} (Steam app {}) waits for another device's Steam Cloud operation: {}",
        output::text(&question.launch_id),
        question.appid,
        if operations.is_empty() {
            "unknown".into()
        } else {
            operations.join(", ")
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use korrid::steam_engine::cloud_answer::SavesCloudOperation;

    fn question() -> SavesCloudQuestion {
        SavesCloudQuestion {
            launch_id: "73593aef".into(),
            appid: 588650,
            operations: vec![SavesCloudOperation {
                operation: "upload_pending".into(),
                machine: Some("aka".into()),
            }],
        }
    }

    #[test]
    fn the_words_say_what_waits_and_how_to_answer() {
        let none = SavesCloud {
            question: None,
            answered: None,
        };
        assert_eq!(
            describe(&none),
            "No launch waits at a Steam Cloud question."
        );
        let open = SavesCloud {
            question: Some(question()),
            answered: None,
        };
        assert_eq!(
            describe(&open),
            "Launch 73593aef (Steam app 588650) waits for another device's Steam Cloud operation: upload_pending from aka\nAnswer with: korri saves cloud play-anyway|retry"
        );
        let answered = SavesCloud {
            answered: Some(CloudAnswer::PlayAnyway),
            ..open
        };
        assert!(describe(&answered).ends_with("Answered: play anyway."));
    }

    #[test]
    fn the_answer_word_becomes_the_request() {
        let command = command(Command::new("saves"));
        let matches = command
            .clone()
            .try_get_matches_from(["saves", "cloud", "play-anyway"])
            .unwrap();
        let (_, args) = matches.subcommand().unwrap();
        assert!(matches!(
            request(args),
            RpcRequest::SavesCloud(SavesCloudRequest {
                answer: Some(CloudAnswer::PlayAnyway)
            })
        ));
        let matches = command
            .clone()
            .try_get_matches_from(["saves", "cloud"])
            .unwrap();
        let (_, args) = matches.subcommand().unwrap();
        assert!(matches!(
            request(args),
            RpcRequest::SavesCloud(SavesCloudRequest { answer: None })
        ));
        assert!(command
            .try_get_matches_from(["saves", "cloud", "skip"])
            .is_err());
    }
}
