// Save capture around a session: after exit only, not while live or
// frozen, interrupted on restart, never for a netplay receiver.
use super::*;

#[test]
fn save_session_captures_after_exit_and_not_while_live_or_frozen() {
    use crate::saves::{store::NativeSaveStore, SaveRepository};
    let root = tempfile::tempdir().unwrap();
    let save_root = root.path().join("game");
    let folder = save_root.join("saves");
    fs::create_dir_all(&folder).unwrap();
    let input = serde_json::json!({"runnerId":"mgba","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{}});
    let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"saves","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"gba-release"});
    let command = vec![
        "korrid".into(),
        "plugin-launch".into(),
        "unused-source".into(),
        input.to_string(),
        "{\"modifiers\":[]}".into(),
        handoff.to_string(),
    ];
    let backend = Arc::new(DeterministicBackend::default());
    let clock = TestClock::at(1_700_000_000);
    let control = control_with_clock(root.path(), backend.clone(), clock.clone());
    let started = control
        .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
        .unwrap();
    fs::write(folder.join("game.srm"), b"progress").unwrap();
    let store = NativeSaveStore::new(root.path());
    assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());
    control.freeze(&started.launch_id);
    assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());
    clock.advance(30);
    backend.insert(&started.launch_id, LaunchUnitState::Completed);
    control.status();
    let records = store.records(PERSON, "gba/wario").unwrap();
    assert_eq!(records.len(), 1);
    assert!(!records[0].interrupted);
    assert_eq!(records[0].duration_seconds, 30);
}

/// Issue #719: DKC Returns HD and Tropical Freeze make
/// `profile/savestates` private in every session. The runtime user opens
/// the save folders before the capture, so the session completes and its
/// snapshot keeps the folder's files.
#[test]
fn a_folder_the_game_made_private_is_opened_before_capture_and_kept() {
    use crate::saves::{store::NativeSaveStore, SaveRepository};
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let save_root = root.path().join("game");
    let folder = save_root.join("country-box");
    fs::create_dir_all(&folder).unwrap();
    let input = serde_json::json!({"runnerId":"@korri:native/program","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{}});
    let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"save","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"dkc-release"});
    let command = vec![
        "korrid".into(),
        "plugin-launch".into(),
        "unused-source".into(),
        input.to_string(),
        "{\"modifiers\":[]}".into(),
        handoff.to_string(),
    ];
    let backend = Arc::new(DeterministicBackend::default());
    let clock = TestClock::at(1_700_000_000);
    let control = control_with_clock(root.path(), backend.clone(), clock.clone());
    let started = control
        .prepare("dkc", Some(PERSON), Ok(&command), &BTreeMap::new())
        .unwrap();
    let states = folder.join("profile/savestates");
    fs::create_dir_all(&states).unwrap();
    fs::write(states.join("slot0"), b"state").unwrap();
    fs::write(folder.join("profile/save.dat"), b"progress").unwrap();
    fs::set_permissions(&states, fs::Permissions::from_mode(0)).unwrap();
    clock.advance(30);
    backend.insert(&started.launch_id, LaunchUnitState::Completed);
    control.status();
    let opened = backend.state.lock().unwrap().opened_saves.clone();
    assert_eq!(opened, [(started.launch_id.clone(), vec![folder.clone()])]);
    let records = NativeSaveStore::new(root.path())
        .records(PERSON, "dkc")
        .unwrap();
    assert_eq!(records.len(), 1, "the session did not complete");
    let files: Vec<_> = records[0].locations[0]
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(files, ["profile/save.dat", "profile/savestates/slot0"]);
}

#[test]
fn requested_stop_kill_completes_normally_and_captures_once_only_after_exit() {
    use crate::saves::{store::NativeSaveStore, SaveRepository};
    let root = tempfile::tempdir().unwrap();
    let save_root = root.path().join("game");
    let folder = save_root.join("saves");
    fs::create_dir_all(&folder).unwrap();
    let input = serde_json::json!({"runnerId":"mgba","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{}});
    let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"saves","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"gba-release"});
    let command = vec![
        "korrid".into(),
        "plugin-launch".into(),
        "unused-source".into(),
        input.to_string(),
        "{\"modifiers\":[]}".into(),
        handoff.to_string(),
    ];
    let backend = Arc::new(DeterministicBackend::default());
    let clock = TestClock::at(1_700_000_000);
    let control = control_with_clock(root.path(), backend.clone(), clock.clone());
    let id = control
        .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
        .unwrap()
        .launch_id;
    fs::write(folder.join("game.srm"), b"progress").unwrap();
    let store = NativeSaveStore::new(root.path());
    backend.state.lock().unwrap().stop_times_out = true;
    assert_eq!(
        control.stop(&id),
        HostSessionStop::AlreadyStopping {
            launch_id: id.clone()
        }
    );
    assert!(matches!(
        control.status(),
        HostSessionStatus::Stopping { .. }
    ));
    assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());
    clock.advance(30);
    {
        let mut state = backend.state.lock().unwrap();
        state.stop_times_out = false;
        state
            .failed_units
            .insert(id.clone(), "game unit failed with signal 9".into());
    }
    assert_eq!(
        control.status(),
        HostSessionStatus::Completed {
            launch_id: id.clone()
        }
    );
    assert_eq!(
        control.status(),
        HostSessionStatus::Completed {
            launch_id: id.clone()
        }
    );
    assert_eq!(
        control.stop(&id),
        HostSessionStop::Completed { launch_id: id }
    );
    let records = store.records(PERSON, "gba/wario").unwrap();
    assert_eq!(records.len(), 1);
    // The surface treats the requested stop as normal, but a killed
    // process may not have flushed its latest save. Keep that fact.
    assert!(records[0].interrupted);
    assert_eq!(records[0].duration_seconds, 30);
    assert_eq!(stats(&control, "gba/wario").play_count, 1);
    assert!(read_active(&control.identity_root).unwrap().is_none());
}

#[test]
fn netplay_receiver_never_reads_or_captures_save_history() {
    use crate::saves::{store::NativeSaveStore, SaveRepository};
    let root = tempfile::tempdir().unwrap();
    let save_root = root.path().join("game");
    let folder = save_root.join("saves");
    fs::create_dir_all(&folder).unwrap();
    let input = serde_json::json!({"runnerId":"mgba","program":"game","accountRoot":root.path().join("users").join(PERSON),"saveRoot":save_root,"cacheRoot":root.path(),"files":{},"artifacts":{},"netplay":{"role":"client","address":"127.0.0.1","port":12345,"player":2,"passwordConfig":"/tmp/korri-netplay.cfg"}});
    let handoff = serde_json::json!({"plan":{"command":"game","args":[],"saveLocations":[{"key":"saves","kind":"save","path":folder}]},"runnerArgv":["game"],"bubblewrap":false,"releaseId":"gba-release"});
    let command = vec![
        "korrid".into(),
        "plugin-launch".into(),
        "unused-source".into(),
        input.to_string(),
        "{\"modifiers\":[]}".into(),
        handoff.to_string(),
    ];
    let backend = Arc::new(DeterministicBackend::default());
    let clock = TestClock::at(1_700_000_000);
    let control = control_with_clock(root.path(), backend.clone(), clock.clone());
    // Two independent heads disagree about the same file. Normal launch
    // must refuse this history; a receiving copy must not read it at all.
    use crate::saves::types::{SaveFile, SaveKind, SnapshotLocation, SnapshotRecord};
    let store = NativeSaveStore::new(root.path());
    for (device, content) in [("11".repeat(32), b"a"), ("22".repeat(32), b"b")] {
        let hash = crate::saves::record::hash(content);
        store
            .put_record(
                PERSON,
                &SnapshotRecord {
                    parents: vec![],
                    game_id: "gba/wario".into(),
                    release_id: Some("gba-release".into()),
                    runner_id: "mgba".into(),
                    device,
                    ended_at: "2026-10-21T00:00:00.000Z".into(),
                    duration_seconds: 1,
                    interrupted: false,
                    locations: vec![SnapshotLocation {
                        key: "saves".into(),
                        kind: SaveKind::Save,
                        files: vec![SaveFile {
                            path: "game.srm".into(),
                            sha256: hash.clone(),
                            bytes: 1,
                        }],
                    }],
                },
            )
            .unwrap();
        store
            .put_object(PERSON, &hash, &mut content.as_slice())
            .unwrap();
    }
    assert_eq!(
        store.reconciliation_status(PERSON, "gba/wario").unwrap(),
        crate::saves::types::SaveMark::Split
    );
    let before = store.records(PERSON, "gba/wario").unwrap();
    let started = control
        .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
        .unwrap();
    fs::write(folder.join("game.srm"), b"progress").unwrap();
    assert_eq!(store.records(PERSON, "gba/wario").unwrap(), before);
    control.freeze(&started.launch_id);
    assert_eq!(store.records(PERSON, "gba/wario").unwrap(), before);
    clock.advance(30);
    backend.insert(&started.launch_id, LaunchUnitState::Completed);
    control.status();
    let records = store.records(PERSON, "gba/wario").unwrap();
    assert_eq!(records, before, "a receiver must never publish a snapshot");
}

#[test]
fn restart_captures_interrupted_saves_on_the_recorded_base_once() {
    use crate::saves::{store::NativeSaveStore, SaveRepository};
    let root = tempfile::tempdir().unwrap();
    let saves = root.path().join("game-saves");
    fs::create_dir(&saves).unwrap();
    fs::write(saves.join("game.srm"), b"interrupted progress").unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let base = format!("sha256:{}", "1".repeat(64));
    let record: ActiveSession = serde_json::from_value(serde_json::json!({
        "phase":"running","launchId":id,"gameId":"gba/wario","personPublicKey":PERSON,
        "startedAt":1700000000,"saveBase":base,"runnerId":"mgba","releaseId":"gba-release",
        "saveLocations":[{"key":"saves","kind":"save","path":saves}]
    }))
    .unwrap();
    persist_active(&root.path().join("host-session"), &record).unwrap();
    let backend = Arc::new(DeterministicBackend::default());
    backend.insert(id, LaunchUnitState::Completed);
    let recovered = control_with_clock(root.path(), backend, TestClock::at(1_700_000_120));
    assert_eq!(recovered.status(), HostSessionStatus::NoActive);
    let history = NativeSaveStore::new(root.path())
        .records(PERSON, "gba/wario")
        .unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].parents, vec![base]);
    assert!(history[0].interrupted);
    assert_eq!(history[0].release_id.as_deref(), Some("gba-release"));
    assert_eq!(history[0].locations[0].files[0].bytes, 20);
    assert_eq!(recovered.status(), HostSessionStatus::NoActive);
    assert_eq!(
        NativeSaveStore::new(root.path())
            .records(PERSON, "gba/wario")
            .unwrap()
            .len(),
        1
    );
}

/// Device run 2026-11-20 (VVVVVV on the RP Mini V2): the launch export
/// was not imported, so neither side of the Steam Cloud split held files
/// here, and the next reconcile joined the two sides into one head
/// (`df859621`). The split keeps its two heads after the conflicted
/// session completes and after every reconcile, and the person can pick.
#[test]
fn a_steam_cloud_split_keeps_two_heads_after_its_session_completes_and_a_pick_works() {
    use crate::saves::{
        record::snapshot_id,
        store::{head_ids, NativeSaveStore},
        types::{SaveMark, SnapshotRecord},
        SaveError, SaveRepository,
    };
    use crate::steam_engine::{protocol::Side, saves as steam_saves};
    let root = tempfile::tempdir().unwrap();
    // The conflicts book is one per process: this launch and game are
    // this test's own.
    let id = "5c11750c11750c11750c11750c117500";
    let game = "vvvvvv-split-after-completion";
    // The export was not imported: korrid has no files of either side.
    let folder = root.path().join("game-saves").join(steam_saves::LOCATION);
    fs::create_dir_all(&folder).unwrap();
    let store = NativeSaveStore::new(root.path());
    let device = "a".repeat(64);
    let local = steam_saves::capture(
        &store,
        PERSON,
        &folder,
        SnapshotRecord {
            parents: vec![],
            game_id: game.into(),
            release_id: Some("@korri:steam/70300".into()),
            runner_id: "@korri:steam/engine".into(),
            device: device.clone(),
            ended_at: "2026-11-20T17:09:17.814Z".into(),
            duration_seconds: 0,
            interrupted: false,
            locations: vec![],
        },
    )
    .unwrap();
    assert!(local.locations.iter().all(|l| l.files.is_empty()));
    let conflict = steam_saves::split(&store, PERSON, 70300, local, 1_734_585_251).unwrap();
    let conflicts = crate::steam_engine::conflicts(root.path());
    conflicts.open(PERSON, game, Some(id), conflict.clone());
    let record: ActiveSession = serde_json::from_value(serde_json::json!({
        "phase":"running","launchId":id,"gameId":game,"personPublicKey":PERSON,
        "startedAt":1700000000,"runnerId":"@korri:steam/engine",
        "releaseId":"@korri:steam/70300",
        "saveLocations":[{"key":steam_saves::LOCATION,"kind":"save","path":folder}]
    }))
    .unwrap();
    persist_active(&root.path().join("host-session"), &record).unwrap();
    let backend = Arc::new(DeterministicBackend::default());
    backend.insert(id, LaunchUnitState::Completed);
    let recovered = control_with_clock(root.path(), backend, TestClock::at(1_700_000_010));
    assert_eq!(recovered.status(), HostSessionStatus::NoActive);
    let heads = |store: &NativeSaveStore| {
        let mut heads = head_ids(&store.records(PERSON, game).unwrap()).unwrap();
        heads.sort();
        heads
    };
    let mut sides = vec![conflict.local.clone(), conflict.cloud.clone()];
    sides.sort();
    assert_eq!(
        store.records(PERSON, game).unwrap().len(),
        2,
        "no third snapshot"
    );
    assert_eq!(heads(&store), sides);
    // `korri saves status` and the launch check reconcile: no join.
    assert_eq!(store.reconcile(PERSON, game).unwrap(), SaveMark::Split);
    assert_eq!(store.reconcile(PERSON, game).unwrap(), SaveMark::Split);
    assert_eq!(heads(&store), sides);
    assert!(matches!(
        store.launch_base(PERSON, game, &device),
        Err(SaveError::Split)
    ));
    // `korri saves choose <cloud>` works and names the cloud side.
    let chosen = store
        .choose(
            PERSON,
            game,
            &conflict.cloud,
            &device,
            "2026-11-20T18:00:00.000Z",
        )
        .unwrap();
    assert_eq!(heads(&store), vec![chosen.clone()]);
    let records = store.records(PERSON, game).unwrap();
    let pick = records
        .iter()
        .find(|r| snapshot_id(r).unwrap() == chosen)
        .unwrap();
    let mut parents = pick.parents.clone();
    parents.sort();
    assert_eq!(parents, sides);
    assert_eq!(
        conflicts.pick(PERSON, game, &conflict.cloud),
        Some(Side::Cloud)
    );
    assert_eq!(
        conflicts.take_resolve(PERSON, game),
        Some((70300, Side::Cloud))
    );
}
