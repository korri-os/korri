// korri#670: restart reattach, orphaned units and the local end.
use super::*;

/// korri#670: a journaled game korrid could not reattach to (here, the
/// input receiver lost its reservations) is ended by `korri end`
/// without an id. It never stays running without an owner.
#[test]
fn local_end_stops_a_blocked_live_session_by_its_journal() {
    use super::super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
    let root = tempfile::tempdir().unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    persist_test_record(root.path(), id);
    let backend = Arc::new(DeterministicBackend::default());
    backend.insert(id, LaunchUnitState::Running);
    let lost = Arc::new(AtomicBool::new(true));
    let receiver_lost = lost.clone();
    let (coordinator, receiver) = test_support::coordinator(move |request| {
        let mut reply = test_support::reply();
        reply.recovery_required = receiver_lost.load(Ordering::SeqCst);
        if let korri_input_contract::SeatRequest::ApplyCount { count } = request {
            reply.count = count;
        }
        reply
    });
    let manager = Arc::new(UnixInputSeatManager::new(
        "must-not-open".into(),
        Ok(coordinator.clone()),
    ));
    let control =
        HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
    assert!(control.initialize_input(6).is_err());
    assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
    lost.store(false, Ordering::SeqCst);
    let ended = control.end_local_session().unwrap();
    assert!(
        matches!(&ended, HostSessionStop::Completed { launch_id } if launch_id == id),
        "{ended:?}"
    );
    assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Completed);
    assert_eq!(control.status(), HostSessionStatus::NoActive);
    drop(control);
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

#[test]
fn korrid_restart_reattaches_the_running_game_and_a_local_end_captures_its_saves() {
    // korri#670: a deploy restarted korrid under a running game four
    // times on the Thor. The game keeps running, the next korrid
    // reattaches to the same launch, and `korri end` ends it normally.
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
    let compositor = Arc::new(RecordingCompositor::default());
    let clock = TestClock::at(1_700_000_000);
    let control = control_with_clock(root.path(), backend.clone(), clock.clone())
        .with_boot_id(super::super::super::hooks::TEST_BOOT_ID)
        .with_compositor(compositor.clone());
    let started = control
        .prepare("gba/wario", Some(PERSON), Ok(&command), &BTreeMap::new())
        .unwrap();
    let id = started.launch_id;
    backend.set_pids(&id, &[9100]);
    *compositor.tree.lock().unwrap() = compositor_tree_with_focus(9100, 3);
    fs::write(folder.join("game.srm"), b"progress").unwrap();

    control.shutdown().unwrap();
    drop(control);
    assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Running);
    assert!(backend.state.lock().unwrap().stopped.is_empty());
    let store = NativeSaveStore::new(root.path());
    assert!(store.records(PERSON, "gba/wario").unwrap().is_empty());

    clock.advance(30);
    let restarted = control_with_clock(root.path(), backend.clone(), clock.clone())
        .with_boot_id(super::super::super::hooks::TEST_BOOT_ID)
        .with_compositor(compositor);
    let answered = Instant::now();
    assert_eq!(
        restarted.status(),
        HostSessionStatus::Running {
            launch_id: id.clone(),
            game_id: Some("gba/wario".into()),
        }
    );
    assert!(answered.elapsed() < Duration::from_millis(SLOW_RECOVERY_MS as u64));
    assert!(restarted
        .save_in_use(PERSON, "gba/wario")
        .unwrap()
        .is_some());
    assert_eq!(
        restarted.end_local_session().unwrap(),
        HostSessionStop::Completed {
            launch_id: id.clone()
        }
    );
    assert_eq!(backend.state(&id).unwrap(), LaunchUnitState::Completed);
    let records = store.records(PERSON, "gba/wario").unwrap();
    assert_eq!(records.len(), 1);
    assert!(!records[0].interrupted);
    assert_eq!(records[0].duration_seconds, 30);
    assert_eq!(
        restarted.end_local_session().unwrap(),
        HostSessionStop::NoActive
    );
}

#[test]
fn restart_ends_a_game_unit_without_a_journal_and_keeps_the_journaled_one() {
    let root = tempfile::tempdir().unwrap();
    let backend = Arc::new(DeterministicBackend::default());
    let first = control(root.path(), backend.clone());
    let owned = prepare(&first, "one").launch_id;
    drop(first);
    let orphan = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    backend.insert(orphan, LaunchUnitState::Running);

    let restarted = control(root.path(), backend.clone());
    assert!(matches!(
        restarted.status(),
        HostSessionStatus::FocusFailed { launch_id, .. } if launch_id == owned
    ));
    assert_eq!(backend.state(orphan).unwrap(), LaunchUnitState::Completed);
    assert_eq!(backend.state(&owned).unwrap(), LaunchUnitState::Running);
    assert_eq!(
        backend.state.lock().unwrap().stopped,
        vec![orphan.to_owned()]
    );
}


/// korri#670: the status says `reattaching` for the launch korrid
/// reattached to until it is back in front of the restarted shell; then
/// the fact goes and the surface hears of the change.
#[test]
fn status_says_reattaching_until_the_game_is_back_in_front() {
    let root = tempfile::tempdir().unwrap();
    let backend = Arc::new(DeterministicBackend::default());
    let control = HostSessionControl::new(root.path(), backend);
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let described = |control: &HostSessionControl, launch_id: &str| {
        let mut active: crate::ActiveSession =
            serde_json::from_value(serde_json::json!({ "launchId": launch_id })).unwrap();
        control.describe_reattaching(&mut active);
        active.reattaching
    };
    *control.reattached_unplaced.lock().unwrap() = Some(id.into());
    assert_eq!(described(&control, id), Some(true));
    assert_eq!(described(&control, "another-launch"), None);
    let mut changes = control.session_changes();
    changes.borrow_and_update();
    // No compositor: nothing can cover the game, so it is in front already.
    control.present_reattached_game(&ActiveState::Running {
        launch_id: id.into(),
        game_id: Some("gba/wario".into()),
    });
    assert!(changes.has_changed().unwrap());
    assert_eq!(described(&control, id), None);
}
