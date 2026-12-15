//! asama, 2026-12-14: a local game failed after its first frame. korrid
//! kept answering `HostLaunchFailed`, the person dismissed the problem, and
//! every later launch from the library was dropped without a word until
//! korrid restarted.
use super::*;

/// korrid's side: End resolves the failed launch, as its Failed state does.
fn failed_launch_hub() -> (
    Arc<SurfaceHub>,
    Outcomes,
    Arc<std::sync::Mutex<Vec<Value>>>,
    tempfile::TempDir,
) {
    use crate::surface::korrid::Mapping;
    let mut answers = idle_outcomes(2);
    answers.insert(
        "app.session.status".into(),
        json!({ "_tag": "Ok", "payload": { "active": { "launchId": "failed", "gameId": "g00000",
            "phase": "running", "initialHandoff": "observed" } } }),
    );
    answers.insert(
        "app.session.end".into(),
        json!({ "_tag": "Ok", "payload": { "phase": "ended" } }),
    );
    answers.insert(
        "app.session.reserve".into(),
        json!({ "_tag": "Ok", "payload": { "gameId": "g00001", "launchId": "next" } }),
    );
    answers.insert(
        "app.session.start".into(),
        json!({ "_tag": "Ok", "payload": { "session": { "gameId": "g00001", "launchId": "next" }, "warnings": [] } }),
    );
    let answers = Arc::new(std::sync::Mutex::new(answers));
    let requests = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let base = in_memory_korrid(Arc::clone(&answers));
    let outcomes = Arc::clone(&answers);
    let korrid = Korrid::new(Arc::new({
        let requests = Arc::clone(&requests);
        move |request: RpcRequest| {
            let base = base.clone();
            let requests = Arc::clone(&requests);
            let answers = Arc::clone(&answers);
            Box::pin(async move {
                let wire = serde_json::to_value(&request).unwrap();
                let status = match wire["_tag"].as_str() {
                    Some("app.session.end") => Some(json!({ "_tag": "Err", "payload": {
                        "code": "SessionCompleted", "message": "host launch failed completed" } })),
                    Some("app.session.reserve") => Some(json!({ "_tag": "Ok", "payload": {
                        "pendingLaunches": [{ "session": { "gameId": "g00001", "launchId": "next" },
                            "phase": "committing" }] } })),
                    _ => None,
                };
                if let Some(status) = status {
                    answers
                        .lock()
                        .unwrap()
                        .insert("app.session.status".into(), status);
                }
                requests.lock().unwrap().push(wire);
                base.rpc(Mapping::Unreachable, request)
                    .await
                    .map_err(|failure| Refusal::Unreachable(failure.message))
            })
        }
    }));
    let directory = tempfile::tempdir().unwrap();
    let intent = crate::overlay_intent::OverlayIntent::default();
    let hub = SurfaceHub::new(
        korrid,
        directory.path().join("private"),
        intent.subscribe(),
        Arc::default(),
    );
    (hub, outcomes, requests, directory)
}

#[tokio::test]
async fn a_launch_after_a_dismissed_local_failure_ends_it_and_starts() {
    let (hub, outcomes, requests, _directory) = failed_launch_hub();
    settled(&hub, "pico").await;
    hub.root().launchables.poll_local_session().await;
    // The running game fails; korrid answers HostLaunchFailed from now on.
    outcomes.lock().unwrap().insert(
        "app.session.status".into(),
        json!({ "_tag": "Err", "payload": { "code": "HostLaunchFailed",
            "message": "host launch failed failed: game unit failed with signal 9",
            "cause": { "_tag": "GameClosedAtStart" } } }),
    );
    read_session_again(&hub).await;
    assert!(
        session_read_problem(&hub).is_some(),
        "{:?}",
        hub.model("pico").unwrap().status
    );
    hub.request("pico", SurfaceRequest::Dismiss).unwrap();
    assert_eq!(hub.model("pico").unwrap().status, SurfaceStatus::Browsing);

    hub.request(
        "pico",
        SurfaceRequest::LaunchGame {
            game_id: "game:g00001".into(),
            launch_location_id: None,
        },
    )
    .unwrap();
    let tags = || {
        requests
            .lock()
            .unwrap()
            .iter()
            .filter_map(|call| {
                let tag = call["_tag"].as_str()?;
                matches!(
                    tag,
                    "app.session.end" | "app.session.reserve" | "app.session.start"
                )
                .then(|| (tag.to_owned(), call["payload"].clone()))
            })
            .collect::<Vec<_>>()
    };
    for _ in 0..600 {
        if tags().iter().any(|(tag, _)| tag == "app.session.start") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let calls = tags();
    let order: Vec<&str> = calls.iter().map(|(tag, _)| tag.as_str()).collect();
    assert_eq!(
        order,
        [
            "app.session.end",
            "app.session.reserve",
            "app.session.start"
        ],
        "{:?}",
        hub.model("pico").unwrap().status
    );
    assert_eq!(calls[0].1["expectedLaunchId"], "failed");
    assert_eq!(calls[1].1["gameId"], "g00001");
}
