use std::{sync::Arc, time::Duration};

use korri_inputd::{
    korrid_client::{
        ExactPanelOutcome, ExactStopOutcome, KorridClient, LocalControlError, LocalControlLimits,
        SessionStatus,
    },
    virtual_targets::InputOwner,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
    sync::Mutex,
};

const LAUNCH_ID: &str = "0123456789abcdef0123456789abcdef";

fn limits(status_attempts: usize) -> LocalControlLimits {
    LocalControlLimits {
        operation_timeout: Duration::from_millis(500),
        status_attempts,
        retry_delay: Duration::from_millis(5),
        max_response_bytes: 4096,
    }
}

async fn reply(stream: &mut tokio::net::UnixStream, body: &str) {
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        body.len(), body
    );
    stream.write_all(response.as_bytes()).await.unwrap();
}

async fn request_body(stream: &mut tokio::net::UnixStream) -> serde_json::Value {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        assert!(head.len() < 4096, "request headers exceeded test limit");
        stream.read_exact(&mut byte).await.unwrap();
        head.push(byte[0]);
    }
    let length = std::str::from_utf8(&head)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .unwrap()
        .trim()
        .parse::<usize>()
        .unwrap();
    let mut body = vec![0_u8; length];
    stream.read_exact(&mut body).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

fn status_ok(phase: &str) -> String {
    serde_json::json!({
        "_tag": "app.session.status",
        "outcome": {
            "_tag": "Ok",
            "payload": { "active": { "launchId": LAUNCH_ID, "phase": phase } }
        }
    })
    .to_string()
}

fn status_error(code: &str) -> String {
    serde_json::json!({
        "_tag": "app.session.status",
        "outcome": { "_tag": "Err", "payload": { "code": code, "message": "test" } }
    })
    .to_string()
}

#[test]
fn restart_owner_is_derived_from_exact_live_session_phase() {
    assert_eq!(
        SessionStatus::Running {
            launch_id: LAUNCH_ID.into(),
        }
        .input_owner(),
        InputOwner::Game
    );
    for status in [
        SessionStatus::Frozen {
            launch_id: LAUNCH_ID.into(),
        },
        SessionStatus::FocusFailed {
            launch_id: LAUNCH_ID.into(),
        },
        SessionStatus::Stopping {
            launch_id: LAUNCH_ID.into(),
        },
        SessionStatus::NoActive,
        SessionStatus::Completed,
        SessionStatus::RecoveryBlocked,
    ] {
        assert_eq!(status.input_owner(), InputOwner::Portal);
    }
}

#[tokio::test]
async fn status_reads_the_exact_running_launch() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert_eq!(
            request_body(&mut stream).await,
            serde_json::json!({"_tag":"app.session.status", "payload":{}})
        );
        let mut next = [0_u8; 1];
        assert!(
            tokio::time::timeout(Duration::from_millis(25), stream.read(&mut next))
                .await
                .is_err(),
            "the client must not half-close before reading the response"
        );
        reply(&mut stream, &status_ok("running")).await;
    });

    assert_eq!(
        KorridClient::with_limits(path, limits(1))
            .status()
            .await
            .unwrap(),
        SessionStatus::Running {
            launch_id: LAUNCH_ID.into()
        }
    );
    server.await.unwrap();
}

#[tokio::test]
async fn exact_panel_freezes_running_and_thaws_frozen_without_retargeting() {
    for (phase, tag, state, expected) in [
        (
            "running",
            "app.session.leave",
            "frozen",
            ExactPanelOutcome::Opened,
        ),
        (
            "frozen",
            "app.session.resume",
            "running",
            ExactPanelOutcome::Returned,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&requests);
        let server = tokio::spawn(async move {
            let (mut status, _) = listener.accept().await.unwrap();
            observed.lock().await.push(request_body(&mut status).await);
            reply(&mut status, &status_ok(phase)).await;
            drop(status);
            let (mut mutation, _) = listener.accept().await.unwrap();
            observed
                .lock()
                .await
                .push(request_body(&mut mutation).await);
            reply(
                &mut mutation,
                &serde_json::json!({
                    "_tag": tag,
                    "outcome": { "_tag": "Ok", "payload": {
                        "launchId": LAUNCH_ID, "state": state, "changed": true
                    }}
                })
                .to_string(),
            )
            .await;
        });

        assert_eq!(
            KorridClient::with_limits(path, limits(1))
                .toggle_panel_exact()
                .await
                .unwrap(),
            expected,
        );
        server.await.unwrap();
        let requests = requests.lock().await;
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1]["_tag"], tag);
        assert_eq!(requests[1]["payload"]["expectedLaunchId"], LAUNCH_ID);
    }
}

#[tokio::test]
async fn replacement_before_exact_freeze_never_enters_portal_or_retargets() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        assert_eq!(
            request_body(&mut status).await["_tag"],
            "app.session.status"
        );
        reply(&mut status, &status_ok("running")).await;
        drop(status);
        let (mut freeze, _) = listener.accept().await.unwrap();
        let request = request_body(&mut freeze).await;
        assert_eq!(request["_tag"], "app.session.leave");
        assert_eq!(request["payload"]["expectedLaunchId"], LAUNCH_ID);
        reply(
            &mut freeze,
            r#"{"_tag":"app.session.leave","outcome":{"_tag":"Err","payload":{"code":"SelectedRemoteSessionReplaced","message":"launch was replaced"}}}"#,
        )
        .await;
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err(),
            "a refused exact freeze must not trigger another request"
        );
    });

    assert_eq!(
        KorridClient::with_limits(path, limits(1))
            .toggle_panel_exact()
            .await
            .unwrap(),
        ExactPanelOutcome::LeaveRefused
    );
    server.await.unwrap();
}

#[tokio::test]
async fn home_on_recovered_focus_failure_refreezes_exact_launch_and_recreates_intent() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&requests);
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        observed.lock().await.push(request_body(&mut status).await);
        reply(&mut status, &status_ok("frozen")).await;
        drop(status);
        let (mut thaw, _) = listener.accept().await.unwrap();
        observed.lock().await.push(request_body(&mut thaw).await);
        reply(&mut thaw, r#"{"_tag":"app.session.resume","outcome":{"_tag":"Err","payload":{"code":"HostFocusFailed","message":"focus refused"}}}"#).await;
        drop(thaw);
        let (mut status, _) = listener.accept().await.unwrap();
        observed.lock().await.push(request_body(&mut status).await);
        reply(&mut status, &status_ok("focus-failed")).await;
        drop(status);
        let (mut freeze, _) = listener.accept().await.unwrap();
        let request = request_body(&mut freeze).await;
        observed.lock().await.push(request.clone());
        assert_eq!(request["payload"]["expectedLaunchId"], LAUNCH_ID);
        reply(
            &mut freeze,
            &serde_json::json!({
                "_tag": "app.session.leave",
                "outcome": { "_tag": "Ok", "payload": {
                    "launchId": LAUNCH_ID, "state": "frozen", "changed": true
                }}
            })
            .to_string(),
        )
        .await;
    });

    let client = KorridClient::with_limits(path, limits(1));
    assert_eq!(
        client.toggle_panel_exact().await.unwrap(),
        ExactPanelOutcome::FocusFailed,
    );
    assert_eq!(
        client.toggle_panel_exact().await.unwrap(),
        ExactPanelOutcome::Opened,
    );
    server.await.unwrap();
    let requests = requests.lock().await;
    assert_eq!(
        requests
            .iter()
            .map(|request| request["_tag"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "app.session.status",
            "app.session.resume",
            "app.session.status",
            "app.session.leave",
        ]
    );
}

#[tokio::test]
async fn rapid_home_presses_serialize_status_and_freezer_mutations() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&requests);
    let (first_status_seen_tx, first_status_seen_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let mut first_status_seen_tx = Some(first_status_seen_tx);
        for (index, (phase, tag, state)) in [
            ("running", "app.session.leave", "frozen"),
            ("frozen", "app.session.resume", "running"),
        ]
        .into_iter()
        .enumerate()
        {
            let (mut status, _) = listener.accept().await.unwrap();
            observed.lock().await.push(request_body(&mut status).await);
            if index == 0 {
                first_status_seen_tx.take().unwrap().send(()).unwrap();
            }
            reply(&mut status, &status_ok(phase)).await;
            drop(status);
            let (mut mutation, _) = listener.accept().await.unwrap();
            observed
                .lock()
                .await
                .push(request_body(&mut mutation).await);
            reply(
                &mut mutation,
                &serde_json::json!({
                    "_tag": tag,
                    "outcome": { "_tag": "Ok", "payload": {
                        "launchId": LAUNCH_ID, "state": state, "changed": true
                    }}
                })
                .to_string(),
            )
            .await;
        }
    });

    let client = Arc::new(KorridClient::with_limits(path, limits(1)));
    let first_client = Arc::clone(&client);
    let first = tokio::spawn(async move { first_client.toggle_panel_exact().await.unwrap() });
    first_status_seen_rx.await.unwrap();
    let second_client = Arc::clone(&client);
    let second = tokio::spawn(async move { second_client.toggle_panel_exact().await.unwrap() });

    assert_eq!(first.await.unwrap(), ExactPanelOutcome::Opened);
    assert_eq!(second.await.unwrap(), ExactPanelOutcome::Returned);
    server.await.unwrap();
    let tags = requests
        .lock()
        .await
        .iter()
        .map(|request| request["_tag"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        tags,
        [
            "app.session.status",
            "app.session.leave",
            "app.session.status",
            "app.session.resume",
        ]
    );
}

#[tokio::test]
async fn rapid_home_serializes_the_delayed_portal_focus_before_game_return() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let server_events = Arc::clone(&events);
    let (focus_entered_tx, focus_entered_rx) = tokio::sync::oneshot::channel();
    let (release_focus_tx, release_focus_rx) = tokio::sync::oneshot::channel();
    let (second_started_tx, second_started_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut status).await;
        reply(&mut status, &status_ok("running")).await;
        drop(status);
        let (mut freeze, _) = listener.accept().await.unwrap();
        let request = request_body(&mut freeze).await;
        assert_eq!(request["_tag"], "app.session.leave");
        server_events.lock().await.push("freeze");
        server_events.lock().await.push("portal-focus-start");
        focus_entered_tx.send(()).unwrap();
        second_started_rx.await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
        release_focus_rx.await.unwrap();
        server_events.lock().await.push("portal-focus-end");
        reply(
            &mut freeze,
            &serde_json::json!({
                "_tag": "app.session.leave",
                "outcome": { "_tag": "Ok", "payload": {
                    "launchId": LAUNCH_ID, "state": "frozen", "changed": true
                }}
            })
            .to_string(),
        )
        .await;
        drop(freeze);
        let (mut status, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut status).await;
        reply(&mut status, &status_ok("frozen")).await;
        drop(status);
        let (mut thaw, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut thaw).await;
        server_events.lock().await.push("game-focus");
        reply(
            &mut thaw,
            &serde_json::json!({
                "_tag": "app.session.resume",
                "outcome": { "_tag": "Ok", "payload": {
                    "launchId": LAUNCH_ID, "state": "running", "changed": true
                }}
            })
            .to_string(),
        )
        .await;
    });

    let client = Arc::new(KorridClient::with_limits(path, limits(1)));
    let first_client = Arc::clone(&client);
    let first = tokio::spawn(async move { first_client.toggle_panel_exact().await.unwrap() });
    focus_entered_rx.await.unwrap();

    let second_client = Arc::clone(&client);
    let second = tokio::spawn(async move {
        second_started_tx.send(()).unwrap();
        second_client.toggle_panel_exact().await.unwrap()
    });
    tokio::time::sleep(Duration::from_millis(75)).await;
    release_focus_tx.send(()).unwrap();

    assert_eq!(first.await.unwrap(), ExactPanelOutcome::Opened);
    assert_eq!(second.await.unwrap(), ExactPanelOutcome::Returned);
    server.await.unwrap();
    assert_eq!(
        *events.lock().await,
        [
            "freeze",
            "portal-focus-start",
            "portal-focus-end",
            "game-focus"
        ]
    );
}

#[tokio::test]
async fn exact_stop_uses_the_observed_launch_id_and_mutates_once() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&requests);
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        observed.lock().await.push(request_body(&mut status).await);
        reply(&mut status, &status_ok("running")).await;
        drop(status);
        let (mut stop, _) = listener.accept().await.unwrap();
        observed.lock().await.push(request_body(&mut stop).await);
        reply(
            &mut stop,
            r#"{"_tag":"app.session.end","outcome":{"_tag":"Ok","payload":{"phase":"ended"}}}"#,
        )
        .await;
    });

    assert_eq!(
        KorridClient::with_limits(path, limits(2))
            .stop_active_exact()
            .await
            .unwrap(),
        ExactStopOutcome::Completed
    );
    server.await.unwrap();
    let requests = requests.lock().await;
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1]["_tag"], "app.session.end");
    assert_eq!(requests[1]["payload"]["expectedLaunchId"], LAUNCH_ID);
}

#[tokio::test]
async fn stopping_returns_already_stopping_without_a_stop_mutation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut status).await;
        reply(&mut status, &status_ok("stopping")).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
    });

    assert_eq!(
        KorridClient::with_limits(path, limits(1))
            .stop_active_exact()
            .await
            .unwrap(),
        ExactStopOutcome::AlreadyStopping
    );
    server.await.unwrap();
}

#[tokio::test]
async fn terminal_and_recovery_statuses_never_send_a_stop() {
    for (code, expected) in [
        ("NoActiveSession", ExactStopOutcome::NoActive),
        ("SelectedRemoteSessionReplaced", ExactStopOutcome::NoActive),
        ("HostRecoveryBlocked", ExactStopOutcome::RecoveryBlocked),
        ("SessionCompleted", ExactStopOutcome::Completed),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (mut status, _) = listener.accept().await.unwrap();
            let _ = request_body(&mut status).await;
            reply(&mut status, &status_error(code)).await;
            assert!(
                tokio::time::timeout(Duration::from_millis(50), listener.accept())
                    .await
                    .is_err()
            );
        });

        assert_eq!(
            KorridClient::with_limits(path, limits(1))
                .stop_active_exact()
                .await
                .unwrap(),
            expected
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn stop_outcomes_distinguish_stale_and_already_stopping() {
    for (stop_body, expected) in [
        (
            r#"{"_tag":"app.session.end","outcome":{"_tag":"Err","payload":{"code":"StaleLaunchIdentity","message":"stale"}}}"#,
            ExactStopOutcome::StaleIdentity,
        ),
        (
            r#"{"_tag":"app.session.end","outcome":{"_tag":"Err","payload":{"code":"SelectedRemoteSessionReplaced","message":"replaced"}}}"#,
            ExactStopOutcome::StaleIdentity,
        ),
        (
            r#"{"_tag":"app.session.end","outcome":{"_tag":"Ok","payload":{"phase":"pending"}}}"#,
            ExactStopOutcome::AlreadyStopping,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (mut status, _) = listener.accept().await.unwrap();
            let _ = request_body(&mut status).await;
            reply(&mut status, &status_ok("running")).await;
            drop(status);
            let (mut stop, _) = listener.accept().await.unwrap();
            let _ = request_body(&mut stop).await;
            reply(&mut stop, stop_body).await;
        });

        assert_eq!(
            KorridClient::with_limits(path, limits(1))
                .stop_active_exact()
                .await
                .unwrap(),
            expected
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn read_only_status_retries_but_stop_is_never_retried() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut first_status, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut first_status).await;
        drop(first_status);
        let (mut second_status, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut second_status).await;
        reply(&mut second_status, &status_ok("running")).await;
        drop(second_status);
        let (mut stop, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut stop).await;
        drop(stop);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
    });

    let error = KorridClient::with_limits(path, limits(2))
        .stop_active_exact()
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        LocalControlError::InvalidHttpResponse | LocalControlError::Read(_)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn response_framing_requires_one_exact_bounded_content_length() {
    for response in [
        "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{}".to_owned(),
        "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nContent-Length: 2\r\n\r\n{}".to_owned(),
        "HTTP/1.1 200 OK\r\ncontent-length: nope\r\n\r\n{}".to_owned(),
        "HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\n{}".to_owned(),
        "HTTP/1.1 200 OK\r\ncontent-length: 1\r\n\r\n{}".to_owned(),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = request_body(&mut stream).await;
            stream.write_all(response.as_bytes()).await.unwrap();
        });

        assert!(matches!(
            KorridClient::with_limits(path, limits(1)).status().await,
            Err(LocalControlError::InvalidHttpResponse)
        ));
        server.await.unwrap();
    }

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut stream).await;
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 99999\r\n\r\n")
            .await
            .unwrap();
    });
    assert!(matches!(
        KorridClient::with_limits(path, limits(1)).status().await,
        Err(LocalControlError::ResponseTooLarge)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn response_size_is_bounded() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut stream).await;
        stream.write_all(&vec![b'x'; 1024]).await.unwrap();
    });
    let mut bounded = limits(1);
    bounded.max_response_bytes = 128;

    assert!(matches!(
        KorridClient::with_limits(path, bounded).status().await,
        Err(LocalControlError::ResponseTooLarge)
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn refused_portal_focus_is_rolled_back_inside_leave_without_a_second_client_effect() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        assert_eq!(
            request_body(&mut status).await["_tag"],
            "app.session.status"
        );
        reply(&mut status, &status_ok("running")).await;
        drop(status);
        let (mut leave, _) = listener.accept().await.unwrap();
        let request = request_body(&mut leave).await;
        assert_eq!(request["_tag"], "app.session.leave");
        assert_eq!(request["payload"]["expectedLaunchId"], LAUNCH_ID);
        reply(&mut leave, r#"{"_tag":"app.session.leave","outcome":{"_tag":"Err","payload":{"code":"HostFreezerFailed","message":"portal focus refused; exact game restored"}}}"#).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
    });
    assert_eq!(
        KorridClient::with_limits(path, limits(1))
            .toggle_panel_exact()
            .await
            .unwrap(),
        ExactPanelOutcome::LeaveRefused
    );
    server.await.unwrap();
}

#[tokio::test]
async fn failed_game_focus_during_leave_rollback_remains_portal_owned() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut status).await;
        reply(&mut status, &status_ok("running")).await;
        drop(status);
        let (mut leave, _) = listener.accept().await.unwrap();
        let request = request_body(&mut leave).await;
        assert_eq!(request["payload"]["expectedLaunchId"], LAUNCH_ID);
        reply(&mut leave, r#"{"_tag":"app.session.leave","outcome":{"_tag":"Err","payload":{"code":"HostFocusFailed","message":"exact game focus could not be restored"}}}"#).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
    });
    assert_eq!(
        KorridClient::with_limits(path, limits(1))
            .toggle_panel_exact()
            .await
            .unwrap(),
        ExactPanelOutcome::FocusFailed
    );
    server.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn panel_uses_its_bounded_modeset_budget_without_retrying_or_extending_status() {
    use korri_inputd::korrid_client::PANEL_TRANSACTION_TIMEOUT;
    // Socket readiness is real I/O. Keep virtual time still until the test
    // advances it, rather than letting idle-time advancement race the socket.
    let clock_guard = tokio::spawn(async {
        loop {
            tokio::task::yield_now().await;
        }
    });
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut status, _) = listener.accept().await.unwrap();
        let _ = request_body(&mut status).await;
        reply(&mut status, &status_ok("running")).await;
        drop(status);
        let (mut leave, _) = listener.accept().await.unwrap();
        let request = request_body(&mut leave).await;
        assert_eq!(request["payload"]["expectedLaunchId"], LAUNCH_ID);
        entered_tx.send(()).unwrap();
        release_rx.await.unwrap();
        reply(&mut leave, &serde_json::json!({"_tag":"app.session.leave", "outcome":{"_tag":"Ok", "payload":{"launchId":LAUNCH_ID,"state":"frozen","changed":true}}}).to_string()).await;
    });
    let operation_budget = limits(1).operation_timeout;
    let client = KorridClient::with_limits(path, limits(1));
    let toggle = tokio::spawn(async move { client.toggle_panel_exact().await });
    entered_rx.await.unwrap();
    tokio::time::advance(operation_budget + Duration::from_millis(1)).await;
    assert!(
        !toggle.is_finished(),
        "a measured modeset is not a status request"
    );
    assert!(PANEL_TRANSACTION_TIMEOUT > operation_budget);
    release_tx.send(()).unwrap();
    assert_eq!(toggle.await.unwrap().unwrap(), ExactPanelOutcome::Opened);
    server.await.unwrap();
    clock_guard.abort();
}

#[tokio::test(start_paused = true)]
async fn only_panel_mutations_get_three_seconds_and_timed_out_mutations_never_retry() {
    use korri_inputd::korrid_client::PANEL_TRANSACTION_TIMEOUT;
    assert_eq!(PANEL_TRANSACTION_TIMEOUT, Duration::from_secs(3));
    let clock_guard = tokio::spawn(async {
        loop {
            tokio::task::yield_now().await;
        }
    });
    for stalled in ["status", "stop", "panel"] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut status, _) = listener.accept().await.unwrap();
            let _ = request_body(&mut status).await;
            let held = if stalled == "status" {
                status
            } else {
                reply(&mut status, &status_ok("running")).await;
                drop(status);
                let (mut mutation, _) = listener.accept().await.unwrap();
                let request = request_body(&mut mutation).await;
                assert_eq!(
                    request["_tag"],
                    if stalled == "stop" {
                        "app.session.end"
                    } else {
                        "app.session.leave"
                    }
                );
                mutation
            };
            entered_tx.send(()).unwrap();
            release_rx.await.unwrap();
            drop(held);
            listener.into_std().unwrap()
        });
        let client =
            KorridClient::with_limits(path, limits(if stalled == "status" { 1 } else { 2 }));
        let operation = tokio::spawn(async move {
            if stalled == "stop" {
                client.stop_active_exact().await.map(|_| ())
            } else {
                client.toggle_panel_exact().await.map(|_| ())
            }
        });
        entered_rx.await.unwrap();
        let budget = if stalled == "panel" {
            PANEL_TRANSACTION_TIMEOUT
        } else {
            limits(1).operation_timeout
        };
        tokio::time::advance(budget + Duration::from_millis(1)).await;
        assert!(
            matches!(operation.await.unwrap(), Err(LocalControlError::TimedOut)),
            "{stalled}"
        );
        release_tx.send(()).unwrap();
        let listener = server.await.unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "{stalled}: a timed-out mutation must not open a retry connection"
        );
    }
    clock_guard.abort();
}

#[tokio::test]
async fn the_display_key_tap_swaps_and_its_hold_toggles_the_companion_power() {
    use korri_inputd::system_keys::{DisplayKey, DisplayKeyAction, SystemKey};
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("control.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let peer = tokio::spawn(async move {
        for tag in ["app.displays.swap", "app.displays.companion.toggle"] {
            let (mut stream, _) = listener.accept().await.unwrap();
            assert_eq!(
                request_body(&mut stream).await,
                serde_json::json!({"_tag": tag, "payload": {}})
            );
            reply(
                &mut stream,
                &format!(r#"{{"_tag":"{tag}","outcome":{{"_tag":"Ok"}}}}"#),
            )
            .await;
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
    });
    let client = KorridClient::with_limits(socket, limits(3));
    let start = std::time::Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut key = DisplayKey::default();
    // Only the Thor's AYN node gives the display key; a tap, then a hold.
    let presses = [
        (false, 1, 0),
        (false, 0, 100),
        (true, 1, 0),
        (true, 0, 100),
        (true, 1, 1000),
        (true, 2, 1200),
    ];
    for (thor_ayn, value, ms) in presses {
        if let Some(SystemKey::DisplayKey { value }) =
            SystemKey::from_key("source".to_owned(), thor_ayn, 194, value)
        {
            if key.key(value, at(ms)) == Some(DisplayKeyAction::Tap) {
                client.swap_displays().await.unwrap();
            }
        }
    }
    assert_eq!(key.advance(at(1500)), Some(DisplayKeyAction::Hold));
    client.toggle_companion_power().await.unwrap();
    assert_eq!(key.key(0, at(1700)), None);
    peer.await.unwrap();
}

#[tokio::test]
async fn home_with_no_game_asks_korrid_to_leave_watching_once() {
    // ADR 0123: korrid pauses the movie and gives the shell focus on one
    // display (paused), and changes nothing otherwise.
    for (paused, expected) in [
        (true, ExactPanelOutcome::WatchingLeft),
        (false, ExactPanelOutcome::NoActive),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            assert_eq!(
                request_body(&mut stream).await["_tag"],
                "app.session.status"
            );
            let none = serde_json::json!({
                "_tag": "app.session.status",
                "outcome": { "_tag": "Ok", "payload": { "active": null } }
            });
            reply(&mut stream, &none.to_string()).await;
            // The client reads each answer to its end.
            drop(stream);
            let (mut stream, _) = listener.accept().await.unwrap();
            assert_eq!(
                request_body(&mut stream).await,
                serde_json::json!({"_tag": "app.watching.leave", "payload": {}})
            );
            let left = serde_json::json!({
                "_tag": "app.watching.leave",
                "outcome": { "_tag": "Ok", "payload": { "paused": paused } }
            });
            reply(&mut stream, &left.to_string()).await;
        });
        let outcome = KorridClient::with_limits(path, limits(1))
            .toggle_panel_exact()
            .await
            .unwrap();
        assert_eq!(outcome, expected);
        server.await.unwrap();
    }
}
