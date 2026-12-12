// korri#670: restart reattach, orphaned units and the local end.
// korri#723: reattach after the input receiver restarted.
use super::*;

/// A restarted receiver that takes the count, then refuses every session and
/// stays connected. The real receiver answers so while its feedback has
/// failed.
fn session_refusing_receiver(
) -> impl FnMut(korri_input_contract::SeatRequest) -> korri_input_contract::SeatReply + Send + 'static
{
    use korri_input_contract::{SeatFailure, SeatRequest};
    let mut reply = super::super::super::input_coordination::test_support::reply();
    reply.recovery_required = true;
    move |request| {
        reply.failure = None;
        match request {
            SeatRequest::ApplyCount { count } => {
                reply.count = count;
                reply.recovery_required = false;
            }
            SeatRequest::BeginSession { .. } => reply.failure = Some(SeatFailure::NotReady),
            _ => {}
        }
        reply.clone()
    }
}

/// korri#670: a journaled game korrid could not reattach to (here, the
/// restarted input receiver refused the launch's seats again) is ended by
/// `korri end` without an id. It never stays running without an owner.
#[test]
fn local_end_stops_a_blocked_live_session_by_its_journal() {
    use super::super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
    let root = tempfile::tempdir().unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    persist_test_record(root.path(), id);
    let backend = Arc::new(DeterministicBackend::default());
    backend.insert(id, LaunchUnitState::Running);
    let (coordinator, receiver) = test_support::coordinator(session_refusing_receiver());
    let manager = Arc::new(UnixInputSeatManager::new(
        "must-not-open".into(),
        Ok(coordinator.clone()),
    ));
    let control =
        HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
    assert!(control.initialize_input(6).is_err());
    assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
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

/// The restarted receiver refused the launch's seats again, so the pool is
/// held for that launch. When its unit ends, the journal completes and the
/// hold lifts without a korrid restart.
#[test]
fn completed_journal_recovers_after_receiver_lost_reservations_without_restart() {
    use super::super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
    let root = tempfile::tempdir().unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    persist_test_record(root.path(), id);
    let backend = Arc::new(DeterministicBackend::default());
    backend.insert(id, LaunchUnitState::Frozen);
    let (coordinator, receiver) = test_support::coordinator(session_refusing_receiver());
    let manager = Arc::new(UnixInputSeatManager::new(
        "unused".into(),
        Ok(coordinator.clone()),
    ));
    let control =
        HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());
    assert!(control.initialize_input(6).is_err());
    control.fence_input(); // Production startup's reconciliation error path.
    assert!(manager.is_fenced());
    assert!(manager
        .end_session("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        .is_err());
    assert!(
        manager.is_fenced(),
        "another session cannot clear the exact recovery fence"
    );
    assert_eq!(control.status(), HostSessionStatus::RecoveryBlocked);
    backend.insert(id, LaunchUnitState::Completed);
    for _ in 0..3 {
        control.status();
    }
    assert_eq!(control.status(), HostSessionStatus::NoActive);
    assert!(read_active(&root.path().join("host-session"))
        .unwrap()
        .is_none());
    assert_eq!(stats(&control, "recovered").play_count, 1);
    assert!(!manager.is_fenced());
    assert!(manager.ready().is_ok());
    assert_eq!(coordinator.snapshot().unwrap().count, 6);
    drop(control);
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

/// korri#723: aka, 2026-12-12. A deploy restarted the input receiver under
/// a running game. The receiver came back with no session, korrid refused
/// to reattach its input, and the game ran on with no way back to it. Now
/// korrid reserves the journaled launch's seats again and reattaches.
#[test]
fn receiver_restart_under_a_live_game_reserves_its_seats_again() {
    use super::super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
    use korri_input_contract::{SeatOrder, SeatRequest};
    for unit in [LaunchUnitState::Running, LaunchUnitState::Frozen] {
        let root = tempfile::tempdir().unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        persist_test_record(root.path(), id);
        let backend = Arc::new(DeterministicBackend::default());
        backend.insert(id, unit);
        let commands = Arc::new(Mutex::new(Vec::new()));
        let (coordinator, receiver) =
            test_support::coordinator(test_support::restarted_receiver(commands.clone()));
        let manager = Arc::new(UnixInputSeatManager::new(
            "must-not-open".into(),
            Ok(coordinator.clone()),
        ));
        let control =
            HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());

        control.initialize_input(6).unwrap();

        assert!(manager.ready().is_ok());
        assert!(!manager.is_fenced());
        assert_eq!(
            *commands.lock().unwrap(),
            [
                SeatRequest::ApplyCount { count: 6 },
                SeatRequest::BeginSession {
                    launch_id: id.into(),
                    seat_order: SeatOrder::FirstPress,
                },
            ]
        );
        // korrid tracks the launch again; recovery is not blocked.
        assert!(
            matches!(
                control.status(),
                HostSessionStatus::Running { ref launch_id, .. }
                    | HostSessionStatus::Frozen { ref launch_id, .. }
                    | HostSessionStatus::FocusFailed { ref launch_id, .. }
                    if launch_id == id
            ),
            "{unit:?}"
        );
        // The game itself was not stopped, frozen or thawed.
        assert_eq!(backend.state(id).unwrap(), unit);
        assert!(backend.state.lock().unwrap().stopped.is_empty());
        assert!(backend.state.lock().unwrap().thawed.is_empty());
        drop(control);
        drop(manager);
        drop(coordinator);
        receiver.join().unwrap();
    }
}

/// A receiver that holds a different launch's session must not be changed:
/// its seats belong to that launch. korrid refuses, sends that receiver
/// nothing, and does not resume the journaled game or start another.
#[test]
fn receiver_that_holds_a_different_session_still_blocks_the_journaled_launch() {
    use super::super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
    use korri_input_contract::SeatRequest;
    let root = tempfile::tempdir().unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let other = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    persist_test_record(root.path(), id);
    let backend = Arc::new(DeterministicBackend::default());
    backend.insert(id, LaunchUnitState::Frozen);
    let commands = Arc::new(Mutex::new(Vec::new()));
    let seen = commands.clone();
    let (coordinator, receiver) = test_support::coordinator(move |request| {
        if !matches!(request, SeatRequest::Hello | SeatRequest::Poll) {
            seen.lock().unwrap().push(request);
        }
        let mut reply = test_support::reply();
        reply.count = 6;
        reply.session = Some(other.into());
        reply.recovery_required = true;
        reply
    });
    let manager = Arc::new(UnixInputSeatManager::new(
        "must-not-open".into(),
        Ok(coordinator.clone()),
    ));
    let control =
        HostSessionControl::with_input_seats(root.path(), backend.clone(), manager.clone());

    assert_eq!(
        control.initialize_input(6).unwrap_err(),
        "receiver session differs from authoritative host session"
    );
    control.fence_input(); // Production startup's reconciliation error path.

    assert!(manager.is_fenced());
    assert!(manager.ready().is_err());
    assert!(
        commands.lock().unwrap().is_empty(),
        "the other launch's session is untouched"
    );
    assert!(!matches!(
        control.thaw(id),
        HostSessionFreezeChange::Changed { .. } | HostSessionFreezeChange::Unchanged { .. }
    ));
    assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Frozen);
    assert!(backend.state.lock().unwrap().thawed.is_empty());
    assert!(control
        .prepare("new", None, Ok(&["game".into()]), &BTreeMap::new())
        .is_err());
    assert!(commands.lock().unwrap().is_empty());
    drop(control);
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

/// A game that ended while the receiver was restarted is not reserved
/// again: the journal completes, and the idle pool takes the stored count.
#[test]
fn an_ended_game_is_not_reserved_again_on_a_restarted_receiver() {
    use super::super::super::{input_coordination::test_support, input_seat::UnixInputSeatManager};
    use korri_input_contract::SeatRequest;
    let root = tempfile::tempdir().unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    persist_test_record(root.path(), id);
    let backend = Arc::new(DeterministicBackend::default());
    backend.insert(id, LaunchUnitState::Completed);
    let commands = Arc::new(Mutex::new(Vec::new()));
    let (coordinator, receiver) =
        test_support::coordinator(test_support::restarted_receiver(commands.clone()));
    let manager = Arc::new(UnixInputSeatManager::new(
        "unused".into(),
        Ok(coordinator.clone()),
    ));
    let control = HostSessionControl::with_input_seats(root.path(), backend, manager.clone());

    control.initialize_input(6).unwrap();

    // Startup alone; a later status also routes input to the shell.
    assert_eq!(
        *commands.lock().unwrap(),
        [SeatRequest::ApplyCount { count: 6 }]
    );
    assert!(manager.ready().is_ok());
    assert_eq!(control.status(), HostSessionStatus::NoActive);
    assert!(!commands
        .lock()
        .unwrap()
        .iter()
        .any(|request| matches!(request, SeatRequest::BeginSession { .. })));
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
