use super::*;
use crate::{
    host::control::InMemoryLaunchUnitBackend,
    launch_settings::{helper::Client, session::SessionLimits, LaunchPercentRange},
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    thread,
};

fn limits() -> SessionLimits {
    SessionLimits {
        cpu: LaunchPercentRange { min: 20, max: 60 },
        gpu: LaunchPercentRange { min: 0, max: 80 },
        governor: None,
        runner_id: "@test:runner/main".into(),
        build: "build".into(),
    }
}
fn client(root: &Path, replies: Vec<Value>) -> (Client, thread::JoinHandle<Vec<Value>>) {
    let socket = root.join("limits.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let handle = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut request)
                    .unwrap();
                stream.write_all(format!("{reply}\n").as_bytes()).unwrap();
                serde_json::from_str(&request).unwrap()
            })
            .collect()
    });
    (Client { socket }, handle)
}
#[test]
fn sunshine_restart_precedes_game_and_failure_is_a_launch_warning() {
    for fails in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let backend = Arc::new(InMemoryLaunchUnitBackend::default());
        let service_events = events.clone();
        backend.set_service_probe(Arc::new(move || {
            service_events.lock().unwrap().push("service");
            if fails {
                Err(LaunchUnitError {
                    kind: LaunchUnitErrorKind::Failed,
                    message: "restart failed".into(),
                    cause: None,
                })
            } else {
                Ok(())
            }
        }));
        let launch_events = events.clone();
        backend.set_launch_probe(Arc::new(move || {
            launch_events.lock().unwrap().push("game");
        }));
        let control = HostSessionControl::new(root.path(), backend);
        let input = json!({"runnerId":"@test:runner/main","program":"game","accountRoot":root.path().join("users").join("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),"saveRoot":root.path().join("saves"),"cacheRoot":root.path(),"files":{},"artifacts":{}});
        let handoff =
            json!({"plan":{"command":"game","args":[]},"runnerArgv":["game"],"bubblewrap":false});
        let command = vec![
            "korrid".into(),
            "plugin-launch".into(),
            "unused-source".into(),
            input.to_string(),
            json!({"modifiers":[],"sunshineArgs":["max_bitrate=3000"]}).to_string(),
            handoff.to_string(),
        ];
        let launch = control
            .prepare_with_limits(
                "game",
                Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
                Ok(&command),
                &BTreeMap::new(),
                None,
                Vec::new(),
                None,
                None,
            )
            .unwrap();
        assert_eq!(*events.lock().unwrap(), ["service", "game"]);
        assert_eq!(launch.warnings.len(), usize::from(fails));
        if fails {
            assert_eq!(launch.warnings[0].message, "restart failed");
        }
        assert!(matches!(
            control.status(),
            HostSessionStatus::Running { .. }
        ));
        control
            .prepare_with_limits(
                "game",
                Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
                Ok(&command),
                &BTreeMap::new(),
                None,
                Vec::new(),
                None,
                None,
            )
            .unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            ["service", "game"],
            "resume does not restart Sunshine"
        );
    }
}

#[test]
fn launch_settings_new_unit_applies_once_resume_does_not_reapply_and_stop_restores() {
    let root = tempfile::tempdir().unwrap();
    let (client, server) = client(
        root.path(),
        vec![
            json!({"_tag":"Ok","payload":{}}),
            json!({"_tag":"Ok","payload":{}}),
        ],
    );
    let backend = Arc::new(InMemoryLaunchUnitBackend::default());
    let mut control = HostSessionControl::new(root.path(), backend.clone());
    control.limits_client = client;
    let command = vec!["game".into()];
    let first = control
        .prepare_with_limits(
            "game",
            None,
            Ok(&command),
            &BTreeMap::new(),
            Some(&limits()),
            Vec::new(),
            None,
            None,
        )
        .unwrap();
    assert!(first.warnings.is_empty());
    assert!(matches!(
        control.status(),
        HostSessionStatus::Running { .. }
    ));
    let resumed = control
        .prepare_with_limits(
            "game",
            None,
            Ok(&command),
            &BTreeMap::new(),
            Some(&limits()),
            Vec::new(),
            None,
            None,
        )
        .unwrap();
    assert_eq!(first.session.launch_id, resumed.session.launch_id);
    assert!(resumed.warnings.is_empty());
    assert!(matches!(
        control.stop(&first.session.launch_id),
        HostSessionStop::Completed { .. }
    ));
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["_tag"], "ApplySession");
    assert_eq!(requests[0]["payload"]["cpu"], json!({"min":20,"max":60}));
    assert_eq!(requests[1]["_tag"], "EndSession");
    assert_eq!(
        requests[0]["payload"]["unit"],
        requests[1]["payload"]["unit"]
    );
    assert_eq!(
        requests[0]["payload"]["unit"],
        format!("korri-game-{}.service", first.session.launch_id)
    );
}
#[test]
fn launch_settings_helper_error_or_absence_is_a_warning_not_a_failed_game_start() {
    for refused in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (client, server) = if refused {
            let (client, server) = client(
                root.path(),
                vec![
                    json!({"_tag":"Err","payload":{"message":"not supported"}}),
                    json!({"_tag":"Err","payload":{"message":"already restored"}}),
                ],
            );
            (client, Some(server))
        } else {
            (
                Client {
                    socket: root.path().join("absent.sock"),
                },
                None,
            )
        };
        let mut control =
            HostSessionControl::new(root.path(), Arc::new(InMemoryLaunchUnitBackend::default()));
        control.limits_client = client;
        let launch = control
            .prepare_with_limits(
                "game",
                None,
                Ok(&["game".into()]),
                &BTreeMap::new(),
                Some(&limits()),
                Vec::new(),
                None,
                None,
            )
            .unwrap();
        assert_eq!(launch.warnings.len(), 1);
        assert_eq!(launch.warnings[0].setting, "launch-settings");
        assert!(matches!(
            control.status(),
            HostSessionStatus::Running { .. }
        ));
        assert!(matches!(
            control.stop(&launch.session.launch_id),
            HostSessionStop::Completed { .. }
        ));
        if let Some(server) = server {
            assert_eq!(server.join().unwrap().len(), 2);
        }
    }
}
