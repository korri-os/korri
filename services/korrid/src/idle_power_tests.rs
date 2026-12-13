use super::*;

#[test]
fn fifteen_minutes_needs_a_delivered_warning_and_never_repeats_the_effect() {
    let start = Instant::now();
    let policy = IdlePower::new(start);
    assert_eq!(
        policy.check(start + Duration::from_secs(839), true),
        Decision::Wait
    );
    assert_eq!(
        policy.check(start + Duration::from_secs(840), true),
        Decision::Warn
    );
    let token = policy.warning_token().unwrap();
    assert_eq!(
        policy.check(start + Duration::from_secs(1900), true),
        Decision::Wait
    );
    policy.delivered(token, start + Duration::from_secs(1900));
    assert_eq!(
        policy.check(start + Duration::from_secs(1959), true),
        Decision::Wait
    );
    assert_eq!(
        policy.check(start + Duration::from_secs(1960), true),
        Decision::Act
    );
    assert_eq!(
        policy.check(start + Duration::from_secs(3000), true),
        Decision::Wait
    );
}

#[test]
fn activity_and_each_inhibitor_cancel_the_warning_and_start_a_fresh_countdown() {
    let start = Instant::now();
    for input in [false, true] {
        let policy = IdlePower::new(start);
        assert_eq!(
            policy.check(start + Duration::from_secs(840), true),
            Decision::Warn
        );
        let stale = policy.warning_token().unwrap();
        if input {
            policy.activity_at(start + Duration::from_secs(899));
        } else {
            assert_eq!(
                policy.check(start + Duration::from_secs(899), false),
                Decision::Wait
            );
        }
        assert!(policy.warning_token().is_none());
        policy.delivered(stale, start + Duration::from_secs(900));
        assert_eq!(
            policy.check(start + Duration::from_secs(1739), true),
            Decision::Warn
        );
        assert_ne!(policy.warning_token(), Some(stale));
        assert_eq!(
            policy.check(start + Duration::from_secs(1800), true),
            Decision::Wait
        );
    }
}

#[test]
fn games_streams_installs_save_sync_unknown_signals_and_external_power_all_inhibit() {
    let idle = Signals {
        on_battery: true,
        known: true,
        ..Default::default()
    };
    assert!(idle.eligible());
    for busy in [
        Signals {
            on_battery: false,
            ..idle
        },
        Signals {
            known: false,
            ..idle
        },
        Signals { game: true, ..idle },
        Signals {
            stream: true,
            ..idle
        },
        Signals {
            install: true,
            ..idle
        },
        Signals {
            save_sync: true,
            ..idle
        },
        Signals {
            watching: true,
            ..idle
        },
    ] {
        assert!(!busy.eligible(), "{busy:?}");
    }
}

#[test]
fn work_accounting_survives_overlap_error_and_cancellation() {
    let work = Work::default();
    assert!(!work.busy());
    let first = work.begin();
    let second = work.begin();
    assert!(work.busy());
    drop(first);
    assert!(work.busy());
    drop(second);
    assert!(!work.busy());
}

#[test]
fn warning_uses_the_existing_surface_confirmation_and_one_cancel_action() {
    let start = Instant::now();
    let policy = IdlePower::new(start);
    assert!(policy.status().is_none());
    policy.check(start + Duration::from_secs(840), true);
    let SurfaceStatus::Confirm {
        actions,
        decline_action_id,
        ..
    } = policy.status().unwrap()
    else {
        panic!("expected confirmation")
    };
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].id, CANCEL_ACTION);
    assert_eq!(actions[0].label, "Keep on");
    assert!(actions[0].enabled);
    assert_eq!(decline_action_id.as_deref(), Some(CANCEL_ACTION));
}

#[test]
fn observing_the_same_old_input_or_finished_work_does_not_cancel_a_warning() {
    let start = Instant::now();
    let policy = IdlePower::new(start);
    policy.check(start + Duration::from_secs(840), true);
    let token = policy.warning_token().unwrap();
    policy.activity_at(start);
    assert_eq!(policy.warning_token(), Some(token));
    policy.delivered(token, start + Duration::from_secs(840));
    assert_eq!(
        policy.check(start + Duration::from_secs(900), true),
        Decision::Act
    );
}

#[cfg(target_os = "linux")]
struct LoginManager(std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>);
#[cfg(target_os = "linux")]
impl LoginManager {
    fn record(&self, method: &'static str, interactive: bool) {
        assert!(
            !interactive,
            "daemon must not open a system authentication prompt"
        );
        self.0.lock().unwrap().push(method);
    }
}
#[cfg(target_os = "linux")]
#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl LoginManager {
    fn power_off(&self, interactive: bool) {
        self.record("PowerOff", interactive);
    }
    fn suspend(&self, interactive: bool) {
        self.record("Suspend", interactive);
    }
    fn suspend_then_hibernate(&self, interactive: bool) {
        self.record("SuspendThenHibernate", interactive);
    }
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn os_action_calls_the_declared_logind_method_noninteractively_on_a_private_bus() {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };
    struct Bus(std::process::Child);
    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    // The dbus package's session policy on one private socket; `--session`
    // reads /etc/dbus-1/session.conf, which a CI runner lacks.
    let config = std::env::var_os("DBUS_TEST_SESSION_CONFIG")
        .expect("DBUS_TEST_SESSION_CONFIG from the korrid dev shell");
    let directory = tempfile::tempdir().unwrap();
    let listen = format!("unix:path={}", directory.path().join("bus").display());
    let mut child = Command::new("dbus-daemon")
        .arg(format!(
            "--config-file={}",
            std::path::Path::new(&config).display()
        ))
        .arg(format!("--address={listen}"))
        .args(["--nofork", "--nopidfile", "--print-address=1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    assert!(address.starts_with(&listen), "no private bus: {address:?}");
    let _bus = Bus(child);
    let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let _server = zbus::connection::Builder::address(address.trim())
        .unwrap()
        .name("org.freedesktop.login1")
        .unwrap()
        .serve_at("/org/freedesktop/login1", LoginManager(calls.clone()))
        .unwrap()
        .build()
        .await
        .unwrap();
    let client = zbus::connection::Builder::address(address.trim())
        .unwrap()
        .build()
        .await
        .unwrap();
    for effect in [
        Effect::PowerOff,
        Effect::Suspend,
        Effect::SuspendThenHibernate,
    ] {
        act_on(&client, effect).await.unwrap();
    }
    assert_eq!(
        *calls.lock().unwrap(),
        ["PowerOff", "Suspend", "SuspendThenHibernate"]
    );
}

#[test]
fn input_after_the_deadline_cancels_an_action_that_has_not_reached_the_os() {
    let start = Instant::now();
    let policy = IdlePower::new(start);
    policy.check(start + Duration::from_secs(840), true);
    policy.delivered(
        policy.warning_token().unwrap(),
        start + Duration::from_secs(840),
    );
    assert_eq!(
        policy.check(start + Duration::from_secs(900), true),
        Decision::Act
    );
    assert!(policy.action_pending());
    policy.activity_at(start + Duration::from_secs(901));
    assert!(!policy.action_pending());
}

#[test]
fn declared_sleep_states_pick_the_idle_effect() {
    let states = |names: &[&str]| {
        names
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(Effect::from_states(&states(&[])), Effect::PowerOff);
    assert_eq!(
        Effect::from_states(&states(&["deep sleep"])),
        Effect::Suspend
    );
    assert_eq!(
        Effect::from_states(&states(&["deep sleep", "hibernation"])),
        Effect::SuspendThenHibernate
    );
    // Hibernation alone is refused by Nix; korrid never hibernates without deep sleep.
    assert_eq!(
        Effect::from_states(&states(&["hibernation"])),
        Effect::PowerOff
    );
}

#[test]
fn a_game_keeps_a_device_awake_only_when_it_powers_off() {
    let game = Signals {
        on_battery: true,
        known: true,
        game: true,
        ..Default::default()
    };
    assert!(!game.eligible());
    assert!(Signals {
        sleeps: true,
        ..game
    }
    .eligible());
    for busy in [
        Signals {
            stream: true,
            ..game
        },
        Signals {
            install: true,
            ..game
        },
        Signals {
            save_sync: true,
            ..game
        },
        Signals {
            on_battery: false,
            ..game
        },
    ] {
        assert!(
            !Signals {
                sleeps: true,
                ..busy
            }
            .eligible(),
            "{busy:?}"
        );
    }
}

#[test]
fn a_sleeping_device_warns_of_sleep_not_power_off() {
    let start = Instant::now();
    let policy = IdlePower::new(start);
    policy.set_sleeps(true);
    policy.check(start + Duration::from_secs(840), true);
    let SurfaceStatus::Confirm { kicker, detail, .. } = policy.status().unwrap() else {
        panic!("expected confirmation")
    };
    assert_eq!(kicker, "Sleep soon");
    assert!(detail.unwrap().contains("sleep in one minute"));
}

#[test]
fn waking_restarts_the_countdown_after_the_action() {
    let start = Instant::now() - Duration::from_secs(2000);
    let policy = IdlePower::new(start);
    assert_eq!(
        policy.check(start + Duration::from_secs(840), true),
        Decision::Warn
    );
    policy.delivered(
        policy.warning_token().unwrap(),
        start + Duration::from_secs(840),
    );
    assert_eq!(
        policy.check(start + Duration::from_secs(900), true),
        Decision::Act
    );
    assert!(policy.action_pending());
    policy.woke();
    assert!(!policy.action_pending());
    assert!(policy.warning_token().is_none());
    // A fresh fifteen minutes from the wake, not from the old input.
    assert_eq!(
        policy.check(Instant::now() + Duration::from_secs(839), true),
        Decision::Wait
    );
    assert_eq!(
        policy.check(Instant::now() + Duration::from_secs(840), true),
        Decision::Warn
    );
}
