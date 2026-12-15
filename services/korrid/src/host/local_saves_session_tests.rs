// A game's later release program (Render96ex beside Ghostship) keeps its
// saves on this device: its launch neither fills them from the game's save
// history nor records them in it, and the first program's history and
// folders do not change.
use super::*;
use crate::saves::{store::NativeSaveStore, SaveRepository};

const GAME: &str = "super-mario-64";

/// A configured launch of `program` with one save location `save` under
/// `save_root`. `local` marks a later release program.
fn command(
    root: &Path,
    program: &str,
    release: &str,
    save_root: &Path,
    local: bool,
) -> Vec<String> {
    let folder = save_root.join("save");
    let input = serde_json::json!({"runnerId":"@korri:native/program","program":program,
        "accountRoot":root.join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root,
        "files":{},"artifacts":{}});
    let handoff = serde_json::json!({"plan":{"command":program,"args":[],
        "saveLocations":[{"key":"save","kind":"save","path":folder}]},
        "runnerArgv":[program],"bubblewrap":false,"releaseId":"sha256:sm64"});
    vec![
        "korrid".into(),
        "plugin-launch".into(),
        "unused-source".into(),
        input.to_string(),
        serde_json::json!({"modifiers":[],"localSaves":local,"catalogReleaseId":release}).to_string(),
        handoff.to_string(),
    ]
}

/// One session: start, the program writes `contents` (when given), exit.
fn session(
    control: &HostSessionControl,
    backend: &DeterministicBackend,
    clock: &TestClock,
    command: &[String],
    folder: &Path,
    contents: Option<&str>,
) {
    let started = control
        .prepare(GAME, Some(PERSON), Ok(command), &BTreeMap::new())
        .unwrap();
    if let Some(contents) = contents {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("progress.sav"), contents).unwrap();
    }
    clock.advance(30);
    backend.insert(&started.launch_id, LaunchUnitState::Completed);
    control.status();
    // The fixture shows no first frame, so the end reads as an early exit;
    // the session still ended and its record is gone.
    assert!(read_active(&control.identity_root).unwrap().is_none());
}

fn read(folder: &Path) -> Option<String> {
    fs::read_to_string(folder.join("progress.sav")).ok()
}

#[test]
fn a_later_release_programs_saves_stay_out_of_the_games_history() {
    let root = tempfile::tempdir().unwrap();
    let account = root.path().join("users").join(PERSON);
    let first_root = account.join("saves").join(GAME);
    let later_root = account
        .join("saves/.releases")
        .join(GAME)
        .join("usa-render96ex-f6e9e1b");
    let (first_folder, later_folder) = (first_root.join("save"), later_root.join("save"));
    let first = command(
        root.path(),
        "/opt/ghostship/Ghostship",
        "usa-ghostship-74828c5",
        &first_root,
        false,
    );
    let later = command(
        root.path(),
        "/opt/render96ex/Render96ex",
        "usa-render96ex-f6e9e1b",
        &later_root,
        true,
    );
    assert!(crate::launcher::plugin_launch::local_saves(&later));
    assert!(!crate::launcher::plugin_launch::local_saves(&first));
    let backend = Arc::new(DeterministicBackend::default());
    let clock = TestClock::at(1_700_000_000);
    let control = control_with_clock(root.path(), backend.clone(), clock.clone());
    let store = NativeSaveStore::new(root.path());
    let (sender, mut ended) = tokio::sync::mpsc::unbounded_channel();
    control.set_session_end_push(sender);
    let mut ended_release = || ended.try_recv().unwrap();

    fs::create_dir_all(&first_folder).unwrap();
    // Ghostship's head.
    session(&control, &backend, &clock, &first, &first_folder, Some("ghostship"));
    let history = store.records(PERSON, GAME).unwrap();
    assert!(!history.is_empty());
    // Save detection hears each release program by its catalog id.
    assert_eq!(
        ended_release(),
        (GAME.to_owned(), Some("usa-ghostship-74828c5".to_owned()))
    );

    // Render96ex: nothing from Ghostship's history arrives, and its own save
    // is not recorded.
    session(&control, &backend, &clock, &later, &later_folder, None);
    assert_eq!(read(&later_folder), None, "no history was materialized");
    assert_eq!(
        ended_release(),
        (GAME.to_owned(), Some("usa-render96ex-f6e9e1b".to_owned()))
    );
    session(&control, &backend, &clock, &later, &later_folder, Some("render96ex"));
    assert_eq!(store.records(PERSON, GAME).unwrap(), history);
    assert_eq!(read(&first_folder).as_deref(), Some("ghostship"));

    // Its save is still there at its next launch.
    session(&control, &backend, &clock, &later, &later_folder, None);
    assert_eq!(read(&later_folder).as_deref(), Some("render96ex"));
    assert_eq!(store.records(PERSON, GAME).unwrap(), history);

    // Ghostship starts from its own head, never Render96ex's save.
    fs::remove_file(first_folder.join("progress.sav")).unwrap();
    session(&control, &backend, &clock, &first, &first_folder, None);
    assert_eq!(read(&first_folder).as_deref(), Some("ghostship"));
    assert_eq!(read(&later_folder).as_deref(), Some("render96ex"));
}
