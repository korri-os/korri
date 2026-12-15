//! `app.saves.cloud`: the Steam Cloud question a launch on this device waits
//! at (ADR 0083, owner decision 2026-11-21), for the CLI. The surface asks
//! the same question on screen; a launch started over SSH has no screen to
//! answer it on. The CLI reads the question, or answers it as the surface's
//! Play anyway and Retry do.
use serde::{Deserialize, Serialize};

use super::{
    protocol::Answer,
    sessions::{CloudQuestion, Sessions},
};
use crate::RpcFailure;

/// The person's answer, as the CLI names it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloudAnswer {
    PlayAnyway,
    Retry,
}

impl From<CloudAnswer> for Answer {
    fn from(answer: CloudAnswer) -> Self {
        match answer {
            CloudAnswer::PlayAnyway => Answer::PlayAnyway,
            CloudAnswer::Retry => Answer::Retry,
        }
    }
}

/// Read the open question; with `answer`, answer it.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavesCloudRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<CloudAnswer>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SavesCloudOutcome {
    Ok(SavesCloud),
    Err(RpcFailure),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavesCloud {
    /// The question a launch waits at; absent when none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<SavesCloudQuestion>,
    /// The answer korrid sent to that launch's Steam engine host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered: Option<CloudAnswer>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavesCloudQuestion {
    pub launch_id: String,
    pub appid: u32,
    pub operations: Vec<SavesCloudOperation>,
}

/// One of Steam's pending operations, as the host read it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavesCloudOperation {
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

impl From<CloudQuestion> for SavesCloudQuestion {
    fn from(question: CloudQuestion) -> Self {
        Self {
            launch_id: question.launch_id,
            appid: question.appid,
            operations: question
                .operations
                .into_iter()
                .map(|operation| SavesCloudOperation {
                    operation: operation.operation,
                    machine: operation.machine,
                })
                .collect(),
        }
    }
}

/// The `app.saves.cloud` response on this device.
pub fn respond(request: &SavesCloudRequest) -> crate::RpcResponse {
    crate::RpcResponse::SavesCloud(match answer(super::started_sessions(), request) {
        Ok(value) => SavesCloudOutcome::Ok(value),
        Err(error) => SavesCloudOutcome::Err(error),
    })
}

fn answer(
    sessions: Option<&Sessions>,
    request: &SavesCloudRequest,
) -> Result<SavesCloud, RpcFailure> {
    let question = sessions.and_then(Sessions::cloud_question);
    let Some(answer) = request.answer else {
        return Ok(SavesCloud {
            question: question.map(Into::into),
            answered: None,
        });
    };
    let (Some(sessions), Some(question)) = (sessions, question) else {
        return Err(RpcFailure::new(
            "NoSteamCloudQuestion",
            "no launch on this device waits at a Steam Cloud question",
        ));
    };
    sessions
        .answer(&question.launch_id, question.appid, answer.into())
        .map_err(|reason| RpcFailure::new("SteamCloudAnswerFailed", reason))?;
    Ok(SavesCloud {
        question: Some(question.into()),
        answered: Some(answer),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_session_there_is_no_question_and_nothing_to_answer() {
        assert_eq!(
            answer(None, &SavesCloudRequest::default()).unwrap(),
            SavesCloud {
                question: None,
                answered: None
            }
        );
        let refused = answer(
            None,
            &SavesCloudRequest {
                answer: Some(CloudAnswer::PlayAnyway),
            },
        )
        .unwrap_err();
        assert_eq!(refused.code, "NoSteamCloudQuestion");
    }

    #[test]
    fn the_request_names_the_answer_as_the_cli_does() {
        let request: SavesCloudRequest =
            serde_json::from_str(r#"{"answer":"play-anyway"}"#).unwrap();
        assert_eq!(request.answer, Some(CloudAnswer::PlayAnyway));
        assert!(serde_json::from_str::<SavesCloudRequest>(r#"{"answer":"skip"}"#).is_err());
        assert!(serde_json::from_str::<SavesCloudRequest>(r#"{"other":1}"#).is_err());
    }

    /// The CLI's answer reaches the launch's host, as the surface's does.
    #[test]
    fn an_answer_goes_to_the_launch_that_asks() {
        use super::super::{
            host::Channel,
            protocol::Command,
            sessions::tests::{silent_sessions, LAUNCH},
        };
        use std::time::{Duration, Instant};
        let temp = tempfile::tempdir().unwrap();
        let (sessions, plan) = silent_sessions(
            temp.path(),
            r#"channel="$(dirname "$fifo")"
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    "launched "*) echo '{"event":"cloud_pending","appid":588650,"operations":[{"operation":"upload_pending","machine":"aka"}]}' ;;
    "play-anyway "*) echo "$line" >> "$channel/answers"; echo '{"event":"cloud_pending_answered","appid":588650}' ;;
    shutdown) exit 0 ;;
  esac
done"#,
        );
        sessions.start(LAUNCH, &plan, None).unwrap();
        Channel::open(&sessions.channel(LAUNCH))
            .send_within(Command::Launched(588650), Duration::from_secs(5))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let asked = loop {
            let read = answer(Some(&sessions), &SavesCloudRequest::default()).unwrap();
            if read.question.is_some() {
                break read;
            }
            assert!(Instant::now() < deadline, "no question");
            std::thread::sleep(Duration::from_millis(20));
        };
        let question = SavesCloudQuestion {
            launch_id: LAUNCH.into(),
            appid: 588650,
            operations: vec![SavesCloudOperation {
                operation: "upload_pending".into(),
                machine: Some("aka".into()),
            }],
        };
        assert_eq!(asked.question.as_ref(), Some(&question));
        let play = SavesCloudRequest {
            answer: Some(CloudAnswer::PlayAnyway),
        };
        assert_eq!(
            answer(Some(&sessions), &play).unwrap(),
            SavesCloud {
                question: Some(question),
                answered: Some(CloudAnswer::PlayAnyway)
            }
        );
        let answers = sessions.channel(LAUNCH).join("answers");
        while !answers.exists() {
            assert!(Instant::now() < deadline, "the host got no answer");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            std::fs::read_to_string(&answers).unwrap(),
            "play-anyway 588650\n"
        );
        assert_eq!(
            answer(Some(&sessions), &play).unwrap_err().code,
            "NoSteamCloudQuestion",
            "answered once"
        );
        sessions.finish(LAUNCH, Duration::from_millis(100)).unwrap();
    }
}
