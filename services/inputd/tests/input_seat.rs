use korri_inputd::input_seat::*;
use korri_inputd::seat_rumble::RumbleEffect;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct RecordingSeatBackend(Arc<Mutex<Record>>);
#[derive(Default)]
struct Record {
    created: Vec<u8>,
    destroyed: Vec<u8>,
    states: Vec<(u8, GamepadState)>,
    fail_create: Option<u8>,
    fail_write: bool,
    /// Requests a game makes on the seat devices, as the kernel delivers them.
    force_feedback: Vec<ForceFeedback>,
}
impl RecordingSeatBackend {
    fn game(&self, requests: impl IntoIterator<Item = ForceFeedback>) {
        self.0.lock().unwrap().force_feedback.extend(requests);
    }
    fn state(&self, slot: u8) -> GamepadState {
        self.0
            .lock()
            .unwrap()
            .states
            .iter()
            .rev()
            .find(|(id, _)| *id == slot)
            .unwrap()
            .1
    }
}
impl SeatBackend for RecordingSeatBackend {
    fn event_device(&self, slot: u8) -> Result<std::path::PathBuf, String> {
        Ok(format!("/dev/input/event{slot}").into())
    }
    fn create(&mut self, spec: &SeatSpec) -> Result<(), String> {
        let mut record = self.0.lock().unwrap();
        if record.fail_create == Some(spec.slot) {
            return Err("create failed".into());
        }
        record.created.push(spec.slot);
        Ok(())
    }
    fn write_state(&mut self, slot: u8, state: GamepadState) -> Result<(), String> {
        let mut record = self.0.lock().unwrap();
        if record.fail_write {
            return Err("partial write failed".into());
        }
        record.states.push((slot, state));
        Ok(())
    }
    fn destroy(&mut self, slot: u8) -> Result<(), String> {
        self.0.lock().unwrap().destroyed.push(slot);
        Ok(())
    }
    fn take_force_feedback(&mut self, requests: &mut Vec<ForceFeedback>) -> Result<(), String> {
        requests.append(&mut self.0.lock().unwrap().force_feedback);
        Ok(())
    }
}
const LAUNCH: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";
const TOKEN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HELD: GamepadState = GamepadState {
    buttons: 0x1000,
    left_trigger: 255,
    right_trigger: 128,
    left_stick_x: i16::MIN,
    left_stick_y: i16::MAX,
    right_stick_x: -100,
    right_stick_y: 100,
};
type Runtime = SeatRuntime<RecordingSeatBackend>;
fn runtime(count: u8) -> (Runtime, RecordingSeatBackend) {
    let backend = RecordingSeatBackend::default();
    let mut runtime = SeatRuntime::boot(backend.clone()).unwrap();
    ok(&mut runtime, SeatRequest::ApplyCount { count });
    (runtime, backend)
}
fn ok(runtime: &mut Runtime, request: SeatRequest) -> SeatReply {
    let reply = runtime.coordinate(request, 10);
    assert_eq!(reply.failure, None);
    reply
}
fn begin(runtime: &mut Runtime) {
    ok(
        runtime,
        SeatRequest::BeginSession {
            launch_id: LAUNCH.into(),
            seat_order: SeatOrder::Attached,
        },
    );
    ok(
        runtime,
        SeatRequest::Route {
            launch_id: Some(LAUNCH.into()),
        },
    );
    runtime.bind(LAUNCH, TOKEN).unwrap();
}
fn connect(runtime: &mut Runtime, id: &str) -> Option<u8> {
    ok(
        runtime,
        SeatRequest::PhysicalConnected {
            device_id: id.into(),
            name: "Existing native name".into(),
            state: HELD,
        },
    )
    .slot
}
fn update(runtime: &mut Runtime, id: &str, state: GamepadState) {
    ok(
        runtime,
        SeatRequest::PhysicalState {
            device_id: id.into(),
            state,
        },
    );
}
fn envelope(frame: &str, token: &str) -> Vec<u8> {
    (format!(r#"{{"mirrorToken":"{token}","frame":{frame}}}"#) + "\n").into_bytes()
}
fn connected(controller: u8) -> String {
    format!(
        r#"{{"kind":"source-connected","launchId":"{LAUNCH}","clientId":"paired-client-a","controllerNumber":{controller}}}"#
    )
}
fn disconnected(controller: u8) -> String {
    format!(
        r#"{{"kind":"source-disconnected","launchId":"{LAUNCH}","clientId":"paired-client-a","controllerNumber":{controller},"reason":"gone"}}"#
    )
}
fn frame_state(controller: u8, state: GamepadState) -> String {
    format!(
        r#"{{"kind":"source-state","launchId":"{LAUNCH}","clientId":"paired-client-a","controllerNumber":{controller},"buttons":{},"leftTrigger":{},"rightTrigger":{},"leftStickX":{},"leftStickY":{},"rightStickX":{},"rightStickY":{}}}"#,
        state.buttons,
        state.left_trigger,
        state.right_trigger,
        state.left_stick_x,
        state.left_stick_y,
        state.right_stick_x,
        state.right_stick_y
    )
}
fn remote(runtime: &mut Runtime, controller: u8, state: GamepadState) -> MirrorOutcome {
    runtime.accept(&envelope(&frame_state(controller, state), TOKEN), 10)
}

#[test]
fn disconnect_without_optional_reason_uses_its_kind_and_neutralizes_the_seat() {
    let (mut runtime, backend) = runtime(4);
    begin(&mut runtime);
    assert_eq!(
        remote(&mut runtime, 0, GamepadState::neutral()),
        MirrorOutcome::Accepted { slot: 1 }
    );
    assert_eq!(
        remote(&mut runtime, 0, HELD),
        MirrorOutcome::Accepted { slot: 1 }
    );
    assert_ne!(backend.state(1), GamepadState::neutral());
    let disconnected = format!(
        r#"{{"kind":"source-disconnected","launchId":"{LAUNCH}","clientId":"paired-client-a","controllerNumber":0}}"#
    );
    assert_eq!(
        runtime.accept(&envelope(&disconnected, TOKEN), 20),
        MirrorOutcome::Accepted { slot: 1 }
    );
    assert_eq!(backend.state(1), GamepadState::neutral());
    assert!(ok(&mut runtime, SeatRequest::Poll)
        .remote_sources
        .is_empty());
}

#[test]
fn startup_requires_count_reconciliation_and_authoritative_session() {
    let mut runtime = SeatRuntime::boot(RecordingSeatBackend::default()).unwrap();
    assert!(runtime.bind(LAUNCH, TOKEN).is_err());
    assert!(ok(&mut runtime, SeatRequest::Hello).recovery_required);
    assert_eq!(
        runtime
            .coordinate(
                SeatRequest::BeginSession {
                    launch_id: LAUNCH.into(),
                    seat_order: SeatOrder::Attached,
                },
                0
            )
            .failure,
        Some(SeatFailure::NotReady)
    );
    assert!(!ok(&mut runtime, SeatRequest::ApplyCount { count: 6 }).recovery_required);
    assert!(runtime.bind(LAUNCH, TOKEN).is_err());
    begin(&mut runtime);
}
#[test]
fn rearm_uses_existing_kernel_flat_for_every_stick_and_requires_button_trigger_release() {
    assert_eq!(GAMEPAD_STICK_FLAT, 4096);
    assert_eq!(GAMEPAD_TRIGGER_FLAT, 32);
    for value in [0, 1, 12, 32, 33, 128, 255] {
        let left = GamepadState {
            left_trigger: value,
            ..GamepadState::neutral()
        };
        let right = GamepadState {
            right_trigger: value,
            ..GamepadState::neutral()
        };
        assert_eq!(left.is_neutral_for_rearm(), value <= 32);
        assert_eq!(right.is_neutral_for_rearm(), value <= 32);
    }
    for axis in 0..4 {
        for value in [-4096, -97, 0, 121, 4096, -4097, 4097, i16::MIN, i16::MAX] {
            let mut state = GamepadState::neutral();
            match axis {
                0 => state.left_stick_x = value,
                1 => state.left_stick_y = value,
                2 => state.right_stick_x = value,
                _ => state.right_stick_y = value,
            }
            assert_eq!(
                state.is_neutral_for_rearm(),
                (-4096..=4096).contains(&value)
            );
        }
    }
    for state in [
        GamepadState {
            buttons: 1,
            ..GamepadState::neutral()
        },
        GamepadState {
            buttons: 0x1000,
            ..GamepadState::neutral()
        },
        GamepadState {
            left_trigger: 33,
            ..GamepadState::neutral()
        },
        GamepadState {
            right_trigger: 33,
            ..GamepadState::neutral()
        },
    ] {
        assert!(!state.is_neutral_for_rearm());
    }
}

// AYN Thor, 2026-11-19: after a release the left trigger rests at 12/255 on
// InputPlumber's xb360 target. The overlay's Route barriers must not leave
// that controller disarmed for the rest of the session.
#[test]
fn trigger_resting_inside_flat_rearms_after_route_barrier_but_a_held_trigger_does_not() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    let resting = GamepadState {
        left_trigger: 12,
        ..GamepadState::neutral()
    };
    ok(
        &mut runtime,
        SeatRequest::PhysicalConnected {
            device_id: "thor-pad".into(),
            name: "Native controller".into(),
            state: resting,
        },
    );
    // Overlay opened, then returned: two Route barriers.
    for launch_id in [None, Some(LAUNCH.into())] {
        ok(&mut runtime, SeatRequest::Route { launch_id });
    }
    let held = GamepadState {
        left_trigger: 33,
        ..GamepadState::neutral()
    };
    update(&mut runtime, "thor-pad", held);
    update(&mut runtime, "thor-pad", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral()); // 33 is not a release
    update(&mut runtime, "thor-pad", resting);
    assert_eq!(probe.state(1), GamepadState::neutral()); // rearm frame only arms
    let gameplay = GamepadState {
        buttons: 0x1000,
        ..resting
    };
    update(&mut runtime, "thor-pad", gameplay);
    assert_eq!(probe.state(1), gameplay); // the resting value reaches the game unchanged
}

#[test]
fn physical_drift_baseline_arms_but_above_flat_stick_keeps_route_barrier_closed() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    let drift = GamepadState {
        left_stick_x: 93,
        left_stick_y: -141,
        right_stick_x: -37,
        right_stick_y: 86,
        ..GamepadState::neutral()
    };
    ok(
        &mut runtime,
        SeatRequest::PhysicalConnected {
            device_id: "drifting-pad".into(),
            name: "Native controller".into(),
            state: drift,
        },
    );
    assert_eq!(probe.state(1), GamepadState::neutral()); // baseline never writes
    update(&mut runtime, "drifting-pad", HELD);
    assert_eq!(probe.state(1), HELD);

    ok(
        &mut runtime,
        SeatRequest::Route {
            launch_id: Some(LAUNCH.into()),
        },
    );
    update(
        &mut runtime,
        "drifting-pad",
        GamepadState {
            right_stick_y: 4097,
            ..drift
        },
    );
    update(&mut runtime, "drifting-pad", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
    update(&mut runtime, "drifting-pad", drift);
    assert_eq!(probe.state(1), GamepadState::neutral()); // rearm frame only arms
    let gameplay = GamepadState {
        buttons: 0x1000,
        ..drift
    };
    update(&mut runtime, "drifting-pad", gameplay);
    assert_eq!(probe.state(1), gameplay); // do not clamp even in-flat game values
}

#[test]
fn remote_rearm_accepts_drift_after_reset_without_changing_gameplay_axes() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    let drift = GamepadState {
        left_stick_x: -123,
        left_stick_y: 64,
        right_stick_x: 94,
        right_stick_y: -81,
        ..GamepadState::neutral()
    };
    remote(&mut runtime, 0, drift);
    remote(&mut runtime, 0, HELD);
    assert_ne!(probe.state(1), GamepadState::neutral());
    assert_eq!(runtime.reset(LAUNCH), SeatResetOutcome::Accepted);
    remote(
        &mut runtime,
        0,
        GamepadState {
            left_stick_x: -4097,
            ..drift
        },
    );
    remote(&mut runtime, 0, HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
    remote(&mut runtime, 0, drift);
    assert_eq!(probe.state(1), GamepadState::neutral());
    remote(
        &mut runtime,
        0,
        GamepadState {
            buttons: 0x1000,
            ..drift
        },
    );
    assert_eq!(
        probe.state(1),
        GamepadState {
            buttons: 0x1000,
            left_stick_y: -drift.left_stick_y,
            right_stick_y: -drift.right_stick_y,
            ..drift
        }
    );
}

#[test]
fn strict_envelope_launch_and_token_are_required() {
    let (mut runtime, _) = runtime(4);
    begin(&mut runtime);
    assert_eq!(
        runtime.accept(&envelope(&connected(0), "bad"), 0),
        MirrorOutcome::Unauthorized
    );
    let extra = format!(
        r#"{{"mirrorToken":"{TOKEN}","frame":{},"extra":1}}"#,
        connected(0)
    ) + "\n";
    assert_eq!(runtime.accept(extra.as_bytes(), 0), MirrorOutcome::Invalid);
    let mut packet = envelope(&connected(0), TOKEN);
    packet.pop();
    assert_eq!(runtime.accept(&packet, 0), MirrorOutcome::Invalid);
    assert_eq!(
        runtime.accept(&envelope(&connected(0).replace(LAUNCH, OTHER), TOKEN), 0),
        MirrorOutcome::StaleLaunch
    );
    assert_eq!(
        runtime.accept(&envelope(&connected(16), TOKEN), 0),
        MirrorOutcome::Invalid
    );
    assert_eq!(
        runtime.accept(&vec![b' '; MAX_MIRROR_FRAME_BYTES + 1], 0),
        MirrorOutcome::Invalid
    );
    assert_eq!(runtime.accept(b"\n", 0), MirrorOutcome::Invalid);
}
#[test]
fn six_seats_mix_physical_and_remote_first_free_without_losing_overflow() {
    let (mut runtime, probe) = runtime(6);
    begin(&mut runtime);
    assert_eq!(connect(&mut runtime, "native-a"), Some(1));
    assert_eq!(
        runtime.accept(&envelope(&connected(9), TOKEN), 10),
        MirrorOutcome::Accepted { slot: 2 }
    );
    remote(&mut runtime, 9, GamepadState::neutral());
    assert_eq!(connect(&mut runtime, "native-b"), Some(3));
    for (controller, slot) in [(2, 4), (3, 5), (4, 6)] {
        assert_eq!(
            runtime.accept(&envelope(&connected(controller), TOKEN), 10),
            MirrorOutcome::Accepted { slot }
        );
        remote(&mut runtime, controller, GamepadState::neutral());
    }
    assert_eq!(connect(&mut runtime, "overflow-native"), None);
    assert_eq!(remote(&mut runtime, 5, HELD), MirrorOutcome::NoSeat);
    let reply = ok(&mut runtime, SeatRequest::Poll);
    assert_eq!(reply.remote_sources.len(), 5);
    assert_eq!(
        reply
            .remote_sources
            .iter()
            .find(|source| source.controller_number == 5)
            .unwrap()
            .slot,
        None
    );
    update(&mut runtime, "overflow-native", HELD);
    assert_eq!(probe.0.lock().unwrap().created, [1, 2, 3, 4, 5, 6]);
}
#[test]
fn baseline_routes_and_reconnect_require_neutral_before_gameplay() {
    let (mut runtime, probe) = runtime(4);
    connect(&mut runtime, "physical");
    update(&mut runtime, "physical", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
    begin(&mut runtime);
    update(&mut runtime, "physical", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
    update(&mut runtime, "physical", GamepadState::neutral());
    update(&mut runtime, "physical", HELD);
    assert_eq!(probe.state(1), HELD);
    ok(&mut runtime, SeatRequest::Route { launch_id: None });
    update(&mut runtime, "physical", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
    ok(
        &mut runtime,
        SeatRequest::Route {
            launch_id: Some(LAUNCH.into()),
        },
    );
    update(&mut runtime, "physical", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
    ok(
        &mut runtime,
        SeatRequest::PhysicalDisconnected {
            device_id: "physical".into(),
        },
    );
    assert_eq!(connect(&mut runtime, "physical"), Some(1));
    update(&mut runtime, "physical", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
}
#[test]
fn mirror_stop_and_reset_do_not_end_game_reservations_or_release_physical_input() {
    let (mut runtime, probe) = runtime(2);
    begin(&mut runtime);
    connect(&mut runtime, "physical");
    update(&mut runtime, "physical", GamepadState::neutral());
    update(&mut runtime, "physical", HELD);
    remote(&mut runtime, 0, GamepadState::neutral());
    remote(&mut runtime, 0, HELD);
    assert_ne!(probe.state(2), GamepadState::neutral());
    assert_eq!(runtime.reset(OTHER), SeatResetOutcome::StaleLaunch);
    assert_eq!(runtime.reset(LAUNCH), SeatResetOutcome::Accepted);
    assert_eq!(probe.state(1), HELD);
    assert_eq!(probe.state(2), GamepadState::neutral());
    remote(&mut runtime, 0, HELD);
    assert_eq!(probe.state(2), GamepadState::neutral());
    runtime.unbind().unwrap();
    assert_eq!(
        ok(&mut runtime, SeatRequest::Poll).session.as_deref(),
        Some(LAUNCH)
    );
    assert_eq!(connect(&mut runtime, "replacement"), None);
    assert_eq!(remote(&mut runtime, 0, HELD), MirrorOutcome::StaleLaunch);
    ok(
        &mut runtime,
        SeatRequest::EndSession {
            launch_id: LAUNCH.into(),
        },
    );
    assert_eq!(connect(&mut runtime, "replacement"), Some(2));
    assert_eq!(probe.state(1), GamepadState::neutral());
    assert_eq!(probe.0.lock().unwrap().created, [1, 2, 3, 4]);
}
#[test]
fn disconnected_reservations_survive_pause_and_connected_assignments_survive_end() {
    let (mut runtime, _) = runtime(2);
    begin(&mut runtime);
    assert_eq!(connect(&mut runtime, "a"), Some(1));
    assert_eq!(connect(&mut runtime, "b"), Some(2));
    ok(
        &mut runtime,
        SeatRequest::PhysicalDisconnected {
            device_id: "a".into(),
        },
    );
    ok(&mut runtime, SeatRequest::Route { launch_id: None });
    assert_eq!(connect(&mut runtime, "c"), None);
    assert_eq!(connect(&mut runtime, "a"), Some(1));
    ok(
        &mut runtime,
        SeatRequest::PhysicalDisconnected {
            device_id: "a".into(),
        },
    );
    ok(
        &mut runtime,
        SeatRequest::EndSession {
            launch_id: LAUNCH.into(),
        },
    );
    assert_eq!(connect(&mut runtime, "b"), Some(2));
    assert_eq!(connect(&mut runtime, "c"), Some(1));
}
#[test]
fn full_remote_state_uses_linux_axis_orientation_and_masks_unsupported_buttons() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    remote(&mut runtime, 0, GamepadState::neutral());
    remote(
        &mut runtime,
        0,
        GamepadState {
            buttons: u32::MAX,
            left_stick_y: i16::MIN,
            right_stick_y: 123,
            ..HELD
        },
    );
    let state = probe.state(1);
    assert_eq!(state.buttons, 0xf7ff);
    assert_eq!(state.left_stick_y, i16::MAX);
    assert_eq!(state.right_stick_y, -123);
    assert_eq!(state.left_trigger, 255);
    assert_eq!(state.right_trigger, 128);
    assert_eq!(invert_sunshine_axis(i16::MIN), i16::MAX);
}
#[test]
fn source_expiry_including_timestamp_zero_neutralizes_and_reports_loss() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    runtime.accept(
        &envelope(&frame_state(0, GamepadState::neutral()), TOKEN),
        0,
    );
    runtime.accept(&envelope(&frame_state(0, HELD), TOKEN), 0);
    assert_ne!(probe.state(1), GamepadState::neutral());
    assert_eq!(runtime.expire_stale(STALE_SOURCE_TIMEOUT_MS).unwrap(), 1);
    assert_eq!(probe.state(1), GamepadState::neutral());
    let reply = ok(&mut runtime, SeatRequest::Poll);
    assert!(reply.remote_sources.is_empty());
    assert!(reply.remote_events.iter().any(|event| matches!(
        event,
        RemoteEvent::Disconnected {
            controller_number: 0,
            ..
        }
    )));
    remote(&mut runtime, 0, HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
}
#[test]
fn coordinator_loss_neutralizes_all_and_preserves_authoritative_session_until_recovered() {
    let (mut runtime, probe) = runtime(2);
    begin(&mut runtime);
    connect(&mut runtime, "physical");
    update(&mut runtime, "physical", GamepadState::neutral());
    update(&mut runtime, "physical", HELD);
    remote(&mut runtime, 0, GamepadState::neutral());
    remote(&mut runtime, 0, HELD);
    runtime.coordinator_lost().unwrap();
    assert_eq!(probe.state(1), GamepadState::neutral());
    assert_eq!(probe.state(2), GamepadState::neutral());
    let reply = ok(&mut runtime, SeatRequest::Hello);
    assert!(reply.recovery_required);
    assert_eq!(reply.session.as_deref(), Some(LAUNCH));
    assert!(runtime.bind(LAUNCH, TOKEN).is_err());
    assert_eq!(
        runtime
            .coordinate(SeatRequest::ApplyCount { count: 6 }, 20)
            .failure,
        Some(SeatFailure::Active)
    );
    ok(
        &mut runtime,
        SeatRequest::BeginSession {
            launch_id: LAUNCH.into(),
            seat_order: SeatOrder::Attached,
        },
    );
    assert_eq!(connect(&mut runtime, "replacement"), None);
    assert_eq!(connect(&mut runtime, "physical"), Some(1));
    update(&mut runtime, "physical", HELD);
    assert_eq!(probe.state(1), GamepadState::neutral());
}
#[test]
fn high_rate_physical_preserves_every_state_and_edge_without_retiring_quiet_source() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    assert_eq!(connect(&mut runtime, "busy"), Some(1));
    assert_eq!(connect(&mut runtime, "quiet"), Some(2));
    update(&mut runtime, "busy", GamepadState::neutral());
    update(&mut runtime, "quiet", GamepadState::neutral());
    let start = probe.0.lock().unwrap().states.len();
    let mut expected = Vec::new();
    // Several translated axes/SYN frames per sample, exceeding the remote
    // budget within one second. Button edges straddle that old 240-frame cap.
    for index in 0..600u64 {
        let now = 11 + index;
        let state = GamepadState {
            buttons: if index % 2 == 0 { 0x1000 } else { 0 },
            left_stick_x: 10_000 + index as i16,
            left_stick_y: -12_000 - index as i16,
            right_stick_x: 8_000 + index as i16,
            right_stick_y: -9_000 - index as i16,
            ..GamepadState::neutral()
        };
        let reply = runtime.coordinate(
            SeatRequest::PhysicalState {
                device_id: "busy".into(),
                state,
            },
            now,
        );
        assert_eq!(reply.failure, None, "physical frame {index} was refused");
        assert_eq!(reply.slot, Some(1));
        assert!(!reply.recovery_required);
        expected.push((1, state));
        if index % 100 == 0 {
            let reply = runtime.coordinate(
                SeatRequest::PhysicalState {
                    device_id: "quiet".into(),
                    state: GamepadState::neutral(),
                },
                now,
            );
            assert_eq!(reply.failure, None);
            assert_eq!(reply.slot, Some(2));
        }
        assert_eq!(runtime.expire_stale(now).unwrap(), 0);
        assert_eq!(probe.state(2), GamepadState::neutral());
    }
    assert_eq!(
        &probe.0.lock().unwrap().states[start..],
        expected.as_slice()
    );
    // The quiet controller is still assigned and armed: its next press must
    // reach its original seat, not become a reconnect baseline or be lost.
    let reply = runtime.coordinate(
        SeatRequest::PhysicalState {
            device_id: "quiet".into(),
            state: HELD,
        },
        611,
    );
    assert_eq!(reply.failure, None);
    assert_eq!(reply.slot, Some(2));
    assert_eq!(probe.state(2), HELD);
    assert!(!runtime.faulted());
}

#[test]
fn remote_rate_limit_has_no_implicit_controller_number_seat_mapping() {
    assert_eq!(MAX_EVENTS_PER_SECOND, 240);
    let (mut runtime, _) = runtime(4);
    begin(&mut runtime);
    for _ in 0..MAX_EVENTS_PER_SECOND {
        assert_eq!(
            remote(&mut runtime, 15, GamepadState::neutral()),
            MirrorOutcome::Accepted { slot: 1 }
        );
    }
    assert_eq!(remote(&mut runtime, 15, HELD), MirrorOutcome::RateLimited);
    assert_eq!(
        runtime.accept(&envelope(&frame_state(15, HELD), TOKEN), 1010),
        MirrorOutcome::Accepted { slot: 1 }
    );
}
#[test]
fn remote_feedback_preserves_taps_and_fails_bounded_instead_of_losing_edges() {
    let (mut runtime, _) = runtime(4);
    begin(&mut runtime);
    remote(&mut runtime, 0, HELD);
    remote(&mut runtime, 0, GamepadState::neutral());
    let reply = ok(&mut runtime, SeatRequest::Poll);
    assert_eq!(reply.remote_events.len(), 2);
    assert!(
        matches!(&reply.remote_events[0], RemoteEvent::Connected { source } if source.state.buttons == HELD.buttons)
    );
    assert_eq!(reply.remote_sources[0].state, GamepadState::neutral());
    for index in 0..=MAX_REMOTE_EVENTS {
        remote(
            &mut runtime,
            1,
            if index % 2 == 0 {
                HELD
            } else {
                GamepadState::neutral()
            },
        );
    }
    assert!(runtime.feedback_failed());
    runtime.coordinator_lost().unwrap();
    assert!(!runtime.feedback_failed());
    assert!(ok(&mut runtime, SeatRequest::Hello).recovery_required);
}
#[test]
fn idle_count_apply_preserves_assignments_and_failure_never_permits_launch() {
    let (mut runtime, probe) = runtime(4);
    connect(&mut runtime, "physical");
    let reply = ok(&mut runtime, SeatRequest::ApplyCount { count: 6 });
    assert_eq!(reply.count, 6);
    assert_eq!(connect(&mut runtime, "physical"), Some(1));
    probe.0.lock().unwrap().fail_create = Some(7);
    let reply = runtime.coordinate(SeatRequest::ApplyCount { count: 8 }, 10);
    assert_eq!(reply.failure, Some(SeatFailure::Backend));
    assert!(reply.recovery_required);
    assert!(runtime.faulted());
    assert!(runtime.bind(LAUNCH, TOKEN).is_err());
    assert_eq!(
        runtime
            .coordinate(
                SeatRequest::BeginSession {
                    launch_id: LAUNCH.into(),
                    seat_order: SeatOrder::Attached,
                },
                10
            )
            .failure,
        Some(SeatFailure::Backend)
    );
}
#[test]
fn active_and_invalid_counts_do_not_recreate_devices() {
    let (mut runtime, probe) = runtime(4);
    assert_eq!(
        runtime
            .coordinate(SeatRequest::ApplyCount { count: 0 }, 10)
            .failure,
        Some(SeatFailure::Invalid)
    );
    begin(&mut runtime);
    assert_eq!(
        runtime
            .coordinate(SeatRequest::ApplyCount { count: 4 }, 10)
            .failure,
        Some(SeatFailure::Active)
    );
    ok(&mut runtime, SeatRequest::Route { launch_id: None });
    assert_eq!(
        runtime
            .coordinate(SeatRequest::ApplyCount { count: 6 }, 10)
            .failure,
        Some(SeatFailure::Active)
    );
    assert_eq!(probe.0.lock().unwrap().created, [1, 2, 3, 4]);
}
#[test]
fn failed_backend_write_poisoning_and_shutdown_release_devices() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    connect(&mut runtime, "physical");
    update(&mut runtime, "physical", GamepadState::neutral());
    probe.0.lock().unwrap().fail_write = true;
    assert_eq!(
        runtime
            .coordinate(
                SeatRequest::PhysicalState {
                    device_id: "physical".into(),
                    state: HELD
                },
                10
            )
            .failure,
        Some(SeatFailure::Backend)
    );
    assert!(runtime.faulted());
    probe.0.lock().unwrap().fail_write = false;
    runtime.stop().unwrap();
    assert_eq!(probe.0.lock().unwrap().destroyed, [4, 3, 2, 1]);
    for slot in 1..=4 {
        assert_eq!(probe.state(slot), GamepadState::neutral());
    }
}
#[test]
fn explicit_remote_disconnect_is_launch_scoped_and_same_controller_reclaims() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    remote(&mut runtime, 7, GamepadState::neutral());
    remote(&mut runtime, 7, HELD);
    assert_eq!(
        runtime.accept(&envelope(&disconnected(7), TOKEN), 10),
        MirrorOutcome::Accepted { slot: 1 }
    );
    assert_eq!(probe.state(1), GamepadState::neutral());
    assert_eq!(
        remote(&mut runtime, 7, HELD),
        MirrorOutcome::Accepted { slot: 1 }
    );
    assert_eq!(probe.state(1), GamepadState::neutral());
    ok(
        &mut runtime,
        SeatRequest::EndSession {
            launch_id: LAUNCH.into(),
        },
    );
    ok(
        &mut runtime,
        SeatRequest::BeginSession {
            launch_id: OTHER.into(),
            seat_order: SeatOrder::Attached,
        },
    );
    runtime.bind(OTHER, TOKEN).unwrap();
    assert_eq!(remote(&mut runtime, 7, HELD), MirrorOutcome::StaleLaunch);
}

#[test]
fn two_clients_controller_zero_have_distinct_reservations_and_reclaim_their_own_seats() {
    let (mut runtime, _) = runtime(3);
    assert_eq!(connect(&mut runtime, "local"), Some(1));
    begin(&mut runtime);
    let frame =
        |frame: String, client: &str| envelope(&frame.replace("paired-client-a", client), TOKEN);
    assert_eq!(
        runtime.accept(&frame(connected(0), "a"), 20),
        MirrorOutcome::Accepted { slot: 2 }
    );
    assert_eq!(
        runtime.accept(&frame(connected(0), "b"), 20),
        MirrorOutcome::Accepted { slot: 3 }
    );
    assert_eq!(
        runtime.accept(&frame(disconnected(0), "a"), 21),
        MirrorOutcome::Accepted { slot: 2 }
    );
    assert_eq!(
        runtime.accept(&frame(disconnected(0), "b"), 21),
        MirrorOutcome::Accepted { slot: 3 }
    );
    assert_eq!(
        runtime.accept(&frame(connected(0), "b"), 22),
        MirrorOutcome::Accepted { slot: 3 }
    );
    assert_eq!(
        runtime.accept(&frame(connected(0), "a"), 22),
        MirrorOutcome::Accepted { slot: 2 }
    );
    let reply = ok(&mut runtime, SeatRequest::Poll);
    assert_eq!(
        reply.occupied_local_seats,
        vec![std::path::PathBuf::from("/dev/input/event1")]
    );
}

#[test]
fn missing_or_empty_client_identity_is_malformed_on_every_frame_kind() {
    let (mut runtime, _) = runtime(4);
    begin(&mut runtime);
    for frame in [
        connected(0),
        disconnected(0),
        frame_state(0, GamepadState::neutral()),
    ] {
        let missing = frame.replace("\"clientId\":\"paired-client-a\",", "");
        let empty = frame.replace("paired-client-a", "");
        assert_eq!(
            runtime.accept(&envelope(&missing, TOKEN), 20),
            MirrorOutcome::Invalid
        );
        assert_eq!(
            runtime.accept(&envelope(&empty, TOKEN), 20),
            MirrorOutcome::Invalid
        );
    }
}

#[test]
fn occupied_local_read_excludes_unbound_remote_and_disconnected_reserved_seats() {
    let (mut runtime, _) = runtime(4);
    assert!(ok(&mut runtime, SeatRequest::Poll)
        .occupied_local_seats
        .is_empty());
    connect(&mut runtime, "local");
    begin(&mut runtime);
    assert_eq!(
        ok(&mut runtime, SeatRequest::Poll).occupied_local_seats,
        vec![std::path::PathBuf::from("/dev/input/event1")]
    );
    runtime.accept(&envelope(&connected(0), TOKEN), 20);
    ok(
        &mut runtime,
        SeatRequest::PhysicalDisconnected {
            device_id: "local".into(),
        },
    );
    assert!(ok(&mut runtime, SeatRequest::Poll)
        .occupied_local_seats
        .is_empty());
}

#[test]
fn netplay_reserves_without_input_and_releases_only_at_exact_session_end() {
    let mut runtime = SeatRuntime::boot(RecordingSeatBackend::default()).unwrap();
    let launch = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_owned();
    assert!(runtime
        .coordinate(SeatRequest::ApplyCount { count: 4 }, 0)
        .failure
        .is_none());
    assert!(runtime
        .coordinate(
            SeatRequest::BeginSession {
                launch_id: launch.clone(),
                seat_order: SeatOrder::Attached,
            },
            0
        )
        .failure
        .is_none());
    let reserve = || SeatRequest::ReserveNetplay {
        launch_id: launch.clone(),
        device_public_key: "33".repeat(32),
    };
    assert_eq!(runtime.coordinate(reserve(), 0).slot, Some(1));
    assert_eq!(runtime.coordinate(reserve(), 1).slot, Some(1));
    assert_eq!(
        runtime
            .coordinate(
                SeatRequest::ReserveNetplay {
                    launch_id: launch.clone(),
                    device_public_key: "44".repeat(32)
                },
                1
            )
            .failure,
        Some(SeatFailure::Active)
    );
    assert_eq!(
        runtime
            .coordinate(
                SeatRequest::ReserveNetplay {
                    launch_id: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
                    device_public_key: "33".repeat(32)
                },
                2
            )
            .failure,
        Some(SeatFailure::Stale)
    );
    let local = || SeatRequest::PhysicalConnected {
        device_id: "local".into(),
        name: "Pad".into(),
        state: GamepadState::neutral(),
    };
    assert_eq!(runtime.coordinate(local(), 2).slot, Some(2));
    let reply = runtime.coordinate(SeatRequest::Poll, 10000);
    assert!(reply.remote_sources.is_empty());
    assert!(reply.remote_events.is_empty());
    assert_eq!(runtime.coordinate(reserve(), 10001).slot, Some(1));
    assert!(runtime
        .coordinate(SeatRequest::EndSession { launch_id: launch }, 10002)
        .failure
        .is_none());
    assert_eq!(
        runtime
            .coordinate(
                SeatRequest::PhysicalConnected {
                    device_id: "next".into(),
                    name: "Pad".into(),
                    state: GamepadState::neutral()
                },
                10003
            )
            .slot,
        Some(1)
    );
}

const PRESS: GamepadState = GamepadState {
    buttons: 0x1000,
    ..GamepadState::neutral()
};
fn begin_holder(runtime: &mut Runtime) {
    ok(
        runtime,
        SeatRequest::BeginSession {
            launch_id: LAUNCH.into(),
            seat_order: SeatOrder::FirstPress,
        },
    );
    ok(
        runtime,
        SeatRequest::Route {
            launch_id: Some(LAUNCH.into()),
        },
    );
    runtime.bind(LAUNCH, TOKEN).unwrap();
}

#[test]
fn holder_session_gives_p1_to_the_first_controller_that_presses() {
    let (mut runtime, backend) = runtime(4);
    // Haku's own controller attached at boot and took P1 by attach order.
    assert_eq!(connect(&mut runtime, "local-pad"), Some(1));
    update(&mut runtime, "local-pad", GamepadState::neutral());
    begin_holder(&mut runtime);
    assert_eq!(runtime.coordinate(SeatRequest::Poll, 10).slot, None);
    // The game's seats start free; nothing pressed yet.
    update(&mut runtime, "local-pad", GamepadState::neutral());
    assert_eq!(
        remote(&mut runtime, 0, GamepadState::neutral()),
        MirrorOutcome::NoSeat
    );
    // The phone presses first and becomes P1.
    assert_eq!(
        remote(&mut runtime, 0, PRESS),
        MirrorOutcome::Accepted { slot: 1 }
    );
    assert_eq!(backend.state(1), PRESS);
    // Haku's own controller presses second and becomes P2.
    let reply = ok(
        &mut runtime,
        SeatRequest::PhysicalState {
            device_id: "local-pad".into(),
            state: PRESS,
        },
    );
    assert_eq!(reply.slot, Some(2));
    assert_eq!(backend.state(2), PRESS);
}

#[test]
fn first_press_waits_for_neutral_and_ignores_idle_controllers() {
    let (mut runtime, backend) = runtime(4);
    begin_holder(&mut runtime);
    // A controller that arrives held must release before its press counts.
    assert_eq!(connect(&mut runtime, "held-pad"), None);
    update(&mut runtime, "held-pad", HELD);
    assert_eq!(
        runtime
            .coordinate(SeatRequest::Poll, 10)
            .occupied_local_seats,
        Vec::<std::path::PathBuf>::new()
    );
    // An idle controller never takes a seat.
    assert_eq!(connect(&mut runtime, "idle-pad"), None);
    update(&mut runtime, "idle-pad", GamepadState::neutral());
    update(&mut runtime, "held-pad", GamepadState::neutral());
    let reply = ok(
        &mut runtime,
        SeatRequest::PhysicalState {
            device_id: "held-pad".into(),
            state: PRESS,
        },
    );
    assert_eq!(reply.slot, Some(1));
    assert_eq!(backend.state(1), PRESS);
    let idle = ok(
        &mut runtime,
        SeatRequest::PhysicalState {
            device_id: "idle-pad".into(),
            state: GamepadState::neutral(),
        },
    );
    assert_eq!(idle.slot, None);
}

#[test]
fn first_press_seat_is_reserved_through_disconnect_and_freed_at_end() {
    let (mut runtime, _backend) = runtime(4);
    begin_holder(&mut runtime);
    assert_eq!(
        remote(&mut runtime, 0, GamepadState::neutral()),
        MirrorOutcome::NoSeat
    );
    assert_eq!(
        remote(&mut runtime, 0, PRESS),
        MirrorOutcome::Accepted { slot: 1 }
    );
    assert_eq!(
        runtime.accept(&envelope(&disconnected(0), TOKEN), 20),
        MirrorOutcome::Accepted { slot: 1 }
    );
    // Another controller pressing now must not take the reserved P1.
    connect(&mut runtime, "local-pad");
    update(&mut runtime, "local-pad", GamepadState::neutral());
    let reply = ok(
        &mut runtime,
        SeatRequest::PhysicalState {
            device_id: "local-pad".into(),
            state: PRESS,
        },
    );
    assert_eq!(reply.slot, Some(2));
    // The phone's controller returns to its own seat.
    assert_eq!(
        remote(&mut runtime, 0, GamepadState::neutral()),
        MirrorOutcome::Accepted { slot: 1 }
    );
    ok(
        &mut runtime,
        SeatRequest::EndSession {
            launch_id: LAUNCH.into(),
        },
    );
    // After the game, the connected local controller keeps attach-order seating.
    assert_eq!(
        runtime
            .coordinate(SeatRequest::Poll, 30)
            .occupied_local_seats
            .len(),
        1
    );
}

#[test]
fn viewer_session_keeps_attached_local_seats_for_forwarding() {
    let (mut runtime, _backend) = runtime(4);
    assert_eq!(connect(&mut runtime, "viewer-pad"), Some(1));
    ok(
        &mut runtime,
        SeatRequest::BeginSession {
            launch_id: LAUNCH.into(),
            seat_order: SeatOrder::Attached,
        },
    );
    // The Linux viewer reads these seats before Moonlight starts.
    assert_eq!(
        runtime
            .coordinate(SeatRequest::Poll, 10)
            .occupied_local_seats,
        vec![std::path::PathBuf::from("/dev/input/event1")]
    );
}

#[test]
fn a_receiver_stall_restarts_source_silence_instead_of_expiring_sources() {
    let (mut runtime, probe) = runtime(4);
    begin(&mut runtime);
    runtime.accept(
        &envelope(&frame_state(0, GamepadState::neutral()), TOKEN),
        0,
    );
    runtime.accept(&envelope(&frame_state(0, HELD), TOKEN), 0);
    // Frozen for sleep: the next turn comes long after the source's timeout.
    runtime.restart_source_silence(STALE_SOURCE_TIMEOUT_MS + 1_850);
    assert_eq!(
        runtime
            .expire_stale(STALE_SOURCE_TIMEOUT_MS + 1_850)
            .unwrap(),
        0
    );
    assert_ne!(probe.state(1), GamepadState::neutral());
    // A source that then stays silent still expires.
    assert_eq!(
        runtime
            .expire_stale(2 * STALE_SOURCE_TIMEOUT_MS + 1_850)
            .unwrap(),
        1
    );
}

fn upload(slot: u8, strong: u16, weak: u16, length_ms: u16) -> ForceFeedback {
    ForceFeedback::Upload {
        slot,
        id: 0,
        effect: RumbleEffect {
            strong_magnitude: strong,
            weak_magnitude: weak,
            length_ms,
            delay_ms: 0,
        },
    }
}
fn play(slot: u8, count: i32) -> ForceFeedback {
    ForceFeedback::Play { slot, id: 0, count }
}
fn rumble_at(runtime: &mut Runtime, now_ms: u64) -> Vec<PhysicalRumble> {
    runtime.service_force_feedback(now_ms).unwrap();
    let reply = runtime.coordinate(SeatRequest::Poll, now_ms);
    assert_eq!(reply.failure, None);
    reply.rumble
}
fn physical_rumble(device_id: &str, strong: u16, weak: u16) -> PhysicalRumble {
    PhysicalRumble {
        device_id: device_id.into(),
        strong_magnitude: strong,
        weak_magnitude: weak,
    }
}

#[test]
fn game_rumble_reaches_only_the_physical_source_that_holds_the_seat() {
    let (mut runtime, backend) = runtime(2);
    assert_eq!(connect(&mut runtime, "pad-a"), Some(1));
    assert_eq!(connect(&mut runtime, "pad-b"), Some(2));
    assert!(rumble_at(&mut runtime, 100).is_empty());
    backend.game([upload(1, 0x8000, 0x4000, 0), play(1, 1)]);
    assert_eq!(
        rumble_at(&mut runtime, 110),
        vec![physical_rumble("pad-a", 0x8000, 0x4000)]
    );
    assert_eq!(
        rumble_at(&mut runtime, 60_000),
        vec![physical_rumble("pad-a", 0x8000, 0x4000)],
        "length 0 plays until the game stops it"
    );
    backend.game([play(1, 0)]);
    assert!(rumble_at(&mut runtime, 60_010).is_empty());
}

#[test]
fn a_timed_effect_ends_without_a_stop_from_the_game() {
    let (mut runtime, backend) = runtime(1);
    connect(&mut runtime, "pad-a");
    backend.game([upload(1, 0xffff, 0, 200), play(1, 1)]);
    runtime.service_force_feedback(1_000).unwrap();
    assert_eq!(
        runtime.coordinate(SeatRequest::Poll, 1_199).rumble,
        vec![physical_rumble("pad-a", 0xffff, 0)]
    );
    assert!(runtime
        .coordinate(SeatRequest::Poll, 1_200)
        .rumble
        .is_empty());
}

#[test]
fn a_new_seat_owner_never_receives_the_previous_owners_rumble() {
    let (mut runtime, backend) = runtime(1);
    connect(&mut runtime, "pad-a");
    backend.game([upload(1, 0xffff, 0xffff, 0), play(1, 1)]);
    assert_eq!(rumble_at(&mut runtime, 10).len(), 1);
    ok(
        &mut runtime,
        SeatRequest::PhysicalDisconnected {
            device_id: "pad-a".into(),
        },
    );
    assert_eq!(connect(&mut runtime, "pad-b"), Some(1));
    assert!(
        rumble_at(&mut runtime, 20).is_empty(),
        "the owner change stopped the effect the game left playing"
    );
    backend.game([play(1, 1)]);
    assert_eq!(
        rumble_at(&mut runtime, 30),
        vec![physical_rumble("pad-b", 0xffff, 0xffff)],
        "the upload survives, so the game can play it for the new owner"
    );
}

#[test]
fn session_end_stops_every_effect_and_restores_full_gain() {
    let (mut runtime, backend) = runtime(1);
    begin(&mut runtime);
    connect(&mut runtime, "pad-a");
    backend.game([
        upload(1, 0xffff, 0x8000, 0),
        ForceFeedback::Gain {
            slot: 1,
            gain: 0x8000,
        },
        play(1, 1),
    ]);
    assert_eq!(
        rumble_at(&mut runtime, 10),
        vec![physical_rumble("pad-a", 0x8000, 0x4000)]
    );
    let reply = ok(
        &mut runtime,
        SeatRequest::EndSession {
            launch_id: LAUNCH.into(),
        },
    );
    assert!(reply.rumble.is_empty(), "the ended game rumbles no more");
    backend.game([play(1, 1)]);
    assert_eq!(
        rumble_at(&mut runtime, 20),
        vec![physical_rumble("pad-a", 0xffff, 0x8000)],
        "the next game starts at full gain"
    );
}

#[test]
fn a_seat_held_by_a_streamed_controller_carries_no_rumble() {
    let (mut runtime, backend) = runtime(1);
    begin(&mut runtime);
    assert_eq!(
        remote(&mut runtime, 0, GamepadState::neutral()),
        MirrorOutcome::Accepted { slot: 1 }
    );
    backend.game([upload(1, 0xffff, 0, 0), play(1, 1)]);
    assert!(
        rumble_at(&mut runtime, 10).is_empty(),
        "a streamed controller has no physical motor on this device"
    );
}
