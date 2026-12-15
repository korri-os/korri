//! A game's later release program launches without the save check: its
//! saves stay on this device, so no peer is asked and no history is read.
//! The first release program still checks its saves.
use super::*;

const GAME: &str = "super-mario-64";
const PROGRAM: &str = "@korri:native/program";
const RENDER96: &str = "usa-render96ex-f6e9e1b";

fn answers() -> HashMap<String, Value> {
    let mut outcomes = idle_outcomes(0);
    outcomes.insert(
        "app.catalog.snapshot".into(),
        json!({ "_tag": "Ok", "payload": { "games": [{
            "id": GAME, "title": "Super Mario 64", "supportsRunnerSelection": true,
            "identity": { "kind": "hash", "value": "sha256:17ce077343c6133f8c9f2d6d6d9a4ab62c8cd2aa57c40aea1f490b4c8bb21d91" },
            "source": { "label": "This device", "isLocal": true } }] } }),
    );
    outcomes.insert(
        "app.local-games.list".into(),
        json!({ "_tag": "Ok", "payload": { "games": [
            { "id": GAME, "title": "Super Mario 64", "system": "N64",
                "identity": { "kind": "hash", "value": "sha256:17ce077343c6133f8c9f2d6d6d9a4ab62c8cd2aa57c40aea1f490b4c8bb21d91" } }
        ] } }),
    );
    // A peer is in reach, and the game's saves are split there.
    outcomes.insert(
        "app.peer.list".into(),
        json!({ "_tag": "Ok", "payload": { "peers": [
            { "devicePublicKey": "peer", "label": "aka", "state": "ready", "updatedAt": 1 }
        ] } }),
    );
    outcomes.insert(
        "app.saves.check".into(),
        json!({ "_tag": "Ok", "payload": { "warnings": [], "status": "Split", "inUse": [] } }),
    );
    outcomes.insert(
        "app.local-games.routes".into(),
        json!({ "_tag": "Ok", "payload": {
            "gameId": GAME,
            "routes": [
                { "runnerId": PROGRAM, "systemId": "n64", "runnerBuild": "/nix/store/x-native",
                  "program": "/nix/store/x-ghostship/bin/Ghostship", "releaseId": "usa-ghostship-74828c5", "warnings": [] },
                { "runnerId": PROGRAM, "systemId": "n64", "runnerBuild": "/nix/store/x-native",
                  "program": "/nix/store/x-render96ex/bin/Render96ex", "releaseId": RENDER96, "localSaves": true, "warnings": [] }
            ],
            "selection": { "_tag": "Selected", "runnerId": PROGRAM },
            "gameRunner": PROGRAM,
            "systemRunners": {},
            "revisions": { "device": "d1", "games": "g1" }
        } }),
    );
    outcomes.insert(
        "app.session.reserve".into(),
        json!({ "_tag": "Ok", "payload": { "gameId": GAME, "launchId": "exact" } }),
    );
    outcomes.insert(
        "app.session.start".into(),
        json!({ "_tag": "Ok", "payload": { "session": { "gameId": GAME, "launchId": "exact" }, "warnings": [] } }),
    );
    outcomes
}

/// Open the chooser, press row `row`'s Launch once, and return what korrid
/// was asked until the start, or until the launch stopped to ask.
async fn launch_row(row: usize) -> Vec<Value> {
    use korri_surface_treaty::SurfaceRunnerChoice;
    let outcomes = Arc::new(std::sync::Mutex::new(answers()));
    let (hub, requests, _directory) = recording_hub(outcomes);
    let id = window_ids(&settled(&hub, "pico").await).2[0].clone();
    hub.request(
        "pico",
        SurfaceRequest::RunGameAction {
            game_id: id,
            action_id: "runners".into(),
        },
    )
    .unwrap();
    let model = model_when(&hub, "the chooser opens", |model| {
        matches!(model.runner_choice, Some(SurfaceRunnerChoice::Ready(_)))
    })
    .await;
    let Some(SurfaceRunnerChoice::Ready(chooser)) = &model.runner_choice else {
        unreachable!()
    };
    let launch_once = chooser.routes[row]
        .actions
        .iter()
        .find(|action| action.label == "Launch once")
        .expect("Launch once")
        .id
        .clone();
    hub.request(
        "pico",
        SurfaceRequest::RunAction {
            action_id: launch_once,
        },
    )
    .unwrap();
    let asked = |tag: &str| {
        requests
            .lock()
            .unwrap()
            .iter()
            .any(|call| call["_tag"] == tag)
    };
    for _ in 0..400 {
        if asked("app.session.start") || asked("app.saves.check") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Let a save check that would follow have its chance.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let calls = requests.lock().unwrap().clone();
    calls
}

fn tags(calls: &[Value]) -> Vec<&str> {
    calls
        .iter()
        .filter_map(|call| call["_tag"].as_str())
        .collect()
}

#[tokio::test]
async fn a_later_release_program_starts_without_the_save_check() {
    let calls = launch_row(1).await;
    let tags = tags(&calls);
    assert!(!tags.contains(&"app.saves.check"), "{tags:?}");
    let start = calls
        .iter()
        .find(|call| call["_tag"] == "app.session.start")
        .unwrap_or_else(|| panic!("the split held the launch: {tags:?}"));
    assert_eq!(start["payload"]["runnerId"], json!(PROGRAM));
    assert_eq!(start["payload"]["releaseId"], json!(RENDER96));
}

#[tokio::test]
async fn the_first_release_program_still_checks_its_saves() {
    let calls = launch_row(0).await;
    let tags = tags(&calls);
    assert!(tags.contains(&"app.saves.check"), "{tags:?}");
    // The split is asked about before anything starts.
    assert!(!tags.contains(&"app.session.start"), "{tags:?}");
}
