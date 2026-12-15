// A game with two release programs: one row per program, keyed by its
// catalog release, and Launch once starts exactly the chosen one.
use super::*;

const PROGRAM: &str = "@korri:native/program";
const GHOSTSHIP: &str = "usa-ghostship-74828c5";
const RENDER96: &str = "usa-render96ex-f6e9e1b";

fn ghostship_row() -> String {
    format!("{PROGRAM}#{GHOSTSHIP}")
}

fn render96_row() -> String {
    format!("{PROGRAM}#{RENDER96}")
}

/// korrid's routes: a plugin runner, then each release program. `later`
/// names the release whose saves stay on this device.
fn routes_with(later: &str) -> Value {
    let native = |release: &str, program: &str| {
        json!({ "runnerId": PROGRAM, "systemId": "n64", "runnerBuild": "/nix/store/x-native",
            "program": program, "releaseId": release, "localSaves": release == later,
            "warnings": [] })
    };
    json!({ "_tag": "Ok", "payload": {
        "gameId": "super-mario-64",
        "routes": [
            { "runnerId": "@korri:mupen64plus/mupen64plus", "systemId": "n64",
              "runnerBuild": "/nix/store/x-mupen", "program": "mupen64plus", "warnings": [] },
            native(GHOSTSHIP, "/nix/store/x-ghostship/bin/Ghostship"),
            native(RENDER96, "/nix/store/x-render96ex/bin/Render96ex"),
        ],
        "selection": { "_tag": "Selected", "runnerId": PROGRAM },
        "gameRunner": PROGRAM,
        "systemRunners": {},
        "revisions": { "device": "d1", "games": "g1" }
    } })
}

fn two_programs() -> Value {
    routes_with(RENDER96)
}

async fn opened_with(answer: Value, host: Option<String>) -> (Arc<RunnerChooser>, Started) {
    let (korrid, script) = scripted();
    push(&script, "app.local-games.routes", answer);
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

async fn opened(host: Option<String>) -> (Arc<RunnerChooser>, Started) {
    opened_with(two_programs(), host).await
}

fn rows(chooser: &Arc<RunnerChooser>) -> Vec<(String, String, Vec<(String, bool)>)> {
    let state = chooser.snapshot();
    content(&state)
        .routes
        .iter()
        .map(|route| {
            (
                route.choice_id.clone(),
                route.label.clone(),
                route
                    .actions
                    .iter()
                    .map(|action| (action.label.clone(), action.enabled))
                    .collect(),
            )
        })
        .collect()
}

fn remember() -> Vec<(String, bool)> {
    ["Launch once", "Remember for this game", "Remember for system n64"]
        .map(|label| (label.to_owned(), true))
        .to_vec()
}

#[tokio::test]
async fn each_release_program_is_its_own_row() {
    let (chooser, _) = opened(None).await;
    assert!(matches!(chooser.snapshot(), SurfaceRunnerChoice::Ready(_)));
    let mupen = "@korri:mupen64plus/mupen64plus".to_owned();
    assert_eq!(
        rows(&chooser),
        vec![
            (mupen.clone(), mupen, remember()),
            // Each release program is keyed by its release and named by its
            // program's file.
            (ghostship_row(), "Ghostship".into(), remember()),
            // A remembered choice names a runner, which starts the first
            // release program: a later one only launches once.
            (
                render96_row(),
                "Render96ex".into(),
                vec![("Launch once".into(), true)]
            ),
        ]
    );
    let state = chooser.snapshot();
    let saved = &content(&state).saved;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].runner_id, PROGRAM);
    assert_eq!(saved[0].choice_id, ghostship_row(), "the saved runner's row");
}

/// A row keeps its identity when the game's first release program changes:
/// only what it may do, and the saved runner's row, follow the change.
#[tokio::test]
async fn a_rows_identity_survives_a_change_of_first_release_program() {
    let (chooser, _) = opened(None).await;
    let before: Vec<_> = rows(&chooser).into_iter().map(|row| row.0).collect();
    let (chooser, _) = opened_with(routes_with(GHOSTSHIP), None).await;
    let after = rows(&chooser);
    assert_eq!(
        after.iter().map(|row| row.0.clone()).collect::<Vec<_>>(),
        before
    );
    assert_eq!(after[1].2, vec![("Launch once".to_owned(), true)]);
    assert_eq!(after[2].2, remember());
    let state = chooser.snapshot();
    assert_eq!(content(&state).saved[0].choice_id, render96_row());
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

/// The first release program's row names its release too, so an action
/// read before the catalog changed never starts another program.
#[tokio::test]
async fn the_first_release_programs_row_names_its_release() {
    let (chooser, started) = opened(None).await;
    press(&chooser, "launch:1");
    settle().await;
    assert_eq!(*started.3.lock().unwrap(), vec![Some(GHOSTSHIP.to_owned())]);
    let (chooser, started) = opened(None).await;
    press(&chooser, "launch:0");
    settle().await;
    assert_eq!(*started.3.lock().unwrap(), vec![None], "a runner row");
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

/// A release program that cannot run here keeps its row, says why, and
/// cannot launch; the other rows are unaffected.
#[tokio::test]
async fn an_unavailable_release_program_keeps_its_row() {
    let mut answer = two_programs();
    answer["payload"]["routes"][2]["unavailable"] =
        json!("program /nix/store/x-render96ex/bin/Render96ex is unavailable");
    let (chooser, started) = opened_with(answer, None).await;
    let rows = rows(&chooser);
    assert_eq!(rows[2].0, render96_row());
    assert_eq!(rows[2].2, vec![("Launch once".to_owned(), false)]);
    assert_eq!(rows[1].2, remember());
    let state = chooser.snapshot();
    assert!(content(&state).routes[2].warnings[0].contains("unavailable"));
    press(&chooser, "launch:2");
    settle().await;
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

/// A streamed game's holder starts its runner's first release program, so
/// a later one is not offered there, and a launch names no release.
#[tokio::test]
async fn a_streamed_game_offers_no_later_release_program() {
    let (chooser, started) = opened(Some("aka".into())).await;
    let shown: Vec<_> = rows(&chooser)
        .into_iter()
        .map(|row| (row.0, row.1))
        .collect();
    let mupen = "@korri:mupen64plus/mupen64plus".to_owned();
    assert_eq!(
        shown,
        vec![(mupen.clone(), mupen), (ghostship_row(), PROGRAM.to_owned())]
    );
    press(&chooser, "launch:1");
    settle().await;
    assert_eq!(*started.3.lock().unwrap(), vec![None]);
}

/// The row identity is the release, not the name: two programs with one
/// file name stay two rows, and a program with no file name shows its
/// release id.
#[tokio::test]
async fn a_rows_identity_does_not_depend_on_its_name() {
    let mut answer = two_programs();
    answer["payload"]["routes"][1]["program"] = json!("/a/game");
    answer["payload"]["routes"][2]["program"] = json!("/b/game");
    let (chooser, started) = opened_with(answer.clone(), None).await;
    let shown: Vec<_> = rows(&chooser)[1..]
        .iter()
        .map(|row| (row.0.clone(), row.1.clone()))
        .collect();
    assert_eq!(
        shown,
        vec![
            (ghostship_row(), "game".to_owned()),
            (render96_row(), "game".to_owned()),
        ]
    );
    press(&chooser, "launch:2");
    settle().await;
    assert_eq!(*started.3.lock().unwrap(), vec![Some(RENDER96.to_owned())]);

    answer["payload"]["routes"][2]["program"] = json!("");
    let (chooser, _) = opened_with(answer, None).await;
    assert_eq!(rows(&chooser)[2].1, RENDER96);
}
