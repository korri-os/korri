//! A game with two release programs: one row per program, each with its own
//! identity, and Launch once starts exactly the chosen one.
use super::*;

const PROGRAM: &str = "@korri:native/program";
const GHOSTSHIP: &str = "usa-ghostship-74828c5";
const RENDER96: &str = "usa-render96ex-f6e9e1b";

fn two_programs() -> Value {
    json!({ "_tag": "Ok", "payload": {
        "gameId": "super-mario-64",
        "routes": [
            { "runnerId": "@korri:mupen64plus/mupen64plus", "systemId": "n64",
              "runnerBuild": "/nix/store/x-mupen", "program": "mupen64plus", "warnings": [] },
            { "runnerId": PROGRAM, "systemId": "n64", "runnerBuild": "/nix/store/x-native",
              "program": "/nix/store/x-ghostship/bin/Ghostship", "releaseId": GHOSTSHIP, "warnings": [] },
            { "runnerId": PROGRAM, "systemId": "n64", "runnerBuild": "/nix/store/x-native",
              "program": "/nix/store/x-render96ex/bin/Render96ex", "releaseId": RENDER96, "warnings": [] }
        ],
        "selection": { "_tag": "Selected", "runnerId": PROGRAM },
        "gameRunner": PROGRAM,
        "systemRunners": {},
        "revisions": { "device": "d1", "games": "g1" }
    } })
}

async fn opened(host: Option<String>) -> (Arc<RunnerChooser>, Started) {
    let (korrid, script) = scripted();
    push(&script, "app.local-games.routes", two_programs());
    let (chooser, started) = chooser(korrid, None);
    chooser.open(
        "super-mario-64".into(),
        "Super Mario 64".into(),
        host,
        Intent::Inspect,
    );
    settle().await;
    (chooser, started)
}

#[tokio::test]
async fn each_release_program_is_its_own_row() {
    let (chooser, _) = opened(None).await;
    let state = chooser.snapshot();
    assert!(matches!(state, SurfaceRunnerChoice::Ready(_)));
    let rows: Vec<_> = content(&state)
        .routes
        .iter()
        .map(|route| {
            (
                route.choice_id.as_str(),
                route.label.as_str(),
                route.runner_id.as_str(),
                route
                    .actions
                    .iter()
                    .map(|action| action.label.as_str())
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    let remember = vec![
        "Launch once",
        "Remember for this game",
        "Remember for system n64",
    ];
    assert_eq!(
        rows,
        vec![
            (
                "@korri:mupen64plus/mupen64plus",
                "@korri:mupen64plus/mupen64plus",
                "@korri:mupen64plus/mupen64plus",
                remember.clone(),
            ),
            // The game's first release program keeps the runner's identity;
            // each release program is named by its program's file.
            (PROGRAM, "Ghostship", PROGRAM, remember),
            // A remembered choice names a runner, which starts the first
            // release program: a later one only launches once.
            (
                "@korri:native/program#usa-render96ex-f6e9e1b",
                "Render96ex",
                PROGRAM,
                vec!["Launch once"],
            ),
        ]
    );
    let saved = &content(&state).saved;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].choice_id, PROGRAM);
}

#[tokio::test]
async fn launch_once_starts_exactly_the_chosen_release() {
    let (chooser, started) = opened(None).await;
    press(&chooser, "launch:2");
    settle().await;
    assert_eq!(
        *started.0.lock().unwrap(),
        vec![("super-mario-64".to_owned(), PROGRAM.to_owned())]
    );
    assert_eq!(*started.3.lock().unwrap(), vec![Some(RENDER96.to_owned())]);
}

#[tokio::test]
async fn the_first_release_program_launches_by_its_runner() {
    let (chooser, started) = opened(None).await;
    press(&chooser, "launch:1");
    settle().await;
    assert_eq!(
        *started.0.lock().unwrap(),
        vec![("super-mario-64".to_owned(), PROGRAM.to_owned())]
    );
    assert_eq!(*started.3.lock().unwrap(), vec![None]);
}

#[tokio::test]
async fn a_later_release_program_cannot_be_remembered() {
    let (chooser, started) = opened(None).await;
    // Not published, so not authority.
    press(&chooser, "game:2");
    settle().await;
    assert!(matches!(chooser.snapshot(), SurfaceRunnerChoice::Ready(_)));
    assert!(started.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cancel_starts_nothing() {
    let (chooser, started) = opened(None).await;
    chooser.act("cancel".into());
    settle().await;
    assert!(chooser.is_closed());
    assert!(started.0.lock().unwrap().is_empty());
}

/// A streamed game's holder starts its runner's first release program, so a
/// later one is not offered there.
#[tokio::test]
async fn a_streamed_game_offers_no_later_release_program() {
    let (chooser, _) = opened(Some("aka".into())).await;
    let state = chooser.snapshot();
    let rows: Vec<_> = content(&state)
        .routes
        .iter()
        .map(|route| (route.choice_id.as_str(), route.label.as_str()))
        .collect();
    // One release program left: it keeps the runner's name.
    assert_eq!(
        rows,
        vec![
            (
                "@korri:mupen64plus/mupen64plus",
                "@korri:mupen64plus/mupen64plus"
            ),
            (PROGRAM, PROGRAM),
        ]
    );
}

/// The row identity is the release, not the name: two programs with one
/// file name stay two rows, and a program with no file name shows its
/// release id.
#[tokio::test]
async fn a_rows_identity_does_not_depend_on_its_name() {
    let (korrid, script) = scripted();
    let mut answer = two_programs();
    answer["payload"]["routes"][1]["program"] = json!("/a/game");
    answer["payload"]["routes"][2]["program"] = json!("/b/game");
    push(&script, "app.local-games.routes", answer.clone());
    let (chooser, started) = chooser(korrid, None);
    chooser.open("super-mario-64".into(), "Super Mario 64".into(), None, Intent::Inspect);
    settle().await;
    let state = chooser.snapshot();
    let rows: Vec<_> = content(&state).routes[1..]
        .iter()
        .map(|route| (route.choice_id.clone(), route.label.clone()))
        .collect();
    assert_eq!(
        rows,
        vec![
            (PROGRAM.to_owned(), "game".to_owned()),
            (format!("{PROGRAM}#{RENDER96}"), "game".to_owned()),
        ]
    );
    press(&chooser, "launch:2");
    settle().await;
    assert_eq!(*started.3.lock().unwrap(), vec![Some(RENDER96.to_owned())]);

    let (korrid, script) = scripted();
    answer["payload"]["routes"][2]["program"] = json!("");
    push(&script, "app.local-games.routes", answer);
    let (chooser, _) = chooser_for(korrid);
    chooser.open("super-mario-64".into(), "Super Mario 64".into(), None, Intent::Inspect);
    settle().await;
    let state = chooser.snapshot();
    assert_eq!(content(&state).routes[2].label, RENDER96);
}

fn chooser_for(korrid: Korrid) -> (Arc<RunnerChooser>, Started) {
    chooser(korrid, None)
}
