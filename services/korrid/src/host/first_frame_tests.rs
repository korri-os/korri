// The first-frame time limit waits while the launch asks the person.
use super::super::first_frame::tests_asking;
use super::*;

/// ADR 0083: on asama, Dead Cells waited at its Steam Cloud question; 30 s
/// after the unit started, the time limit ended the launch's Busy, so Play
/// anyway and Retry went away and input went to a game with no window.
#[test]
fn the_first_frame_wait_holds_while_the_launch_asks_about_steam_cloud() {
    let root = tempfile::tempdir().unwrap();
    let backend = Arc::new(DeterministicBackend::default());
    let control = HostSessionControl::new(root.path(), backend);
    let id = prepare(&control, "one").launch_id;
    let FirstFrameHandoff::Waiting { since } =
        control.initial_handoff.lock().unwrap().as_ref().unwrap().1
    else {
        panic!("waiting")
    };
    let waiting = |control: &HostSessionControl| {
        control.initial_handoff_for(&control.lock_state()) == Some(InitialHandoff::Waiting)
    };
    // Another launch's question holds nothing.
    tests_asking::set(Some("another"));
    control.observe_first_frame(None, since + Duration::from_secs(5));
    tests_asking::set(Some(&id));
    control.observe_first_frame(None, since + Duration::from_secs(8));
    control.observe_first_frame(None, since + Duration::from_secs(300));
    assert!(waiting(&control), "held for as long as the person thinks");
    // Answered at 300 s: the 30 s start again from the last held moment.
    tests_asking::set(None);
    control.observe_first_frame(None, since + Duration::from_secs(329));
    assert!(waiting(&control), "the 30 s run again after the answer");
    control.observe_first_frame(None, since + Duration::from_secs(330));
    assert!(matches!(
        control.initial_handoff.lock().unwrap().as_ref().unwrap().1,
        FirstFrameHandoff::Observed {
            ended_by: HandoffEnd::TimeLimit
        }
    ));
    assert!(
        matches!(control.status(), HostSessionStatus::Running { launch_id, .. } if launch_id == id)
    );
}
