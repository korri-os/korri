/// No fallback read: a sandbox record must say whether its game unit
/// reaches a Steam engine host.
#[test]
fn nested_exec_fences_games_and_hooks_without_changing_ip_networking() {
    let wrapper = PathBuf::from(
        "/nix/store/00000000000000000000000000000000-inputd/bin/korri-nested-sandbox",
    );
    let backend = SystemdLaunchUnitBackend::with_timeout(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        1001,
        1001,
        Duration::from_secs(10),
    )
    .unwrap()
    .with_nested_sandbox(Some(wrapper.clone()));
    assert_eq!(
        backend.steam_engine_units().nested_sandbox.as_deref(),
        Some(wrapper.as_path())
    );
    let command = vec!["/bin/true".into()];
    let env = BTreeMap::from([("DISPLAY".into(), ":7".into())]);
    let args = backend
        .launch_arguments("0123456789abcdef0123456789abcdef", &command, &env)
        .unwrap();
    let separator = args.iter().position(|s| s == "--").unwrap();
    assert_eq!(
        &args[separator + 1..],
        &[wrapper.to_string_lossy().into_owned(), "/bin/true".into()]
    );
    let hook = backend
        .hook_arguments(
            "0123456789abcdef0123456789abcdef",
            0,
            &command,
            "true",
            Duration::from_secs(5),
            &env,
        )
        .unwrap();
    let separator = hook.iter().position(|s| s == "--").unwrap();
    assert_eq!(hook[separator + 1], wrapper.to_string_lossy());
    assert_eq!(hook[separator + 2], "/bin/sh");
    for args in [args, hook] {
        assert!(!args
            .iter()
            .any(|s| s.contains("PrivateNetwork") || s.contains("NetworkNamespacePath")));
        assert!(!args.iter().any(|s| s.contains("korri-parent-wayland")));
        assert!(args.iter().any(|s| s.contains("/tmp/.X11-unix/X7")));
    }
}

#[test]
fn a_sandbox_without_steam_engine_is_refused() {
    let old = serde_json::json!({
        "netplayConfigSource": null,
        "modifiers": false,
        "plugin": true,
        "pulseAudio": false,
    });
    assert!(serde_json::from_value::<LaunchSandbox>(old.clone()).is_err());
    let mut current = old;
    current["steamEngine"] = serde_json::json!(false);
    current["leftToSandbox"] = serde_json::json!([]);
    assert!(serde_json::from_value::<LaunchSandbox>(current).is_ok());
}

use super::*;

const LAUNCH_ID: &str = "0123456789abcdef0123456789abcdef";

fn backend(runtime_uid: u32) -> SystemdLaunchUnitBackend {
    SystemdLaunchUnitBackend::new(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        runtime_uid,
        2002,
    )
    .unwrap()
}

#[test]
fn a_cached_main_pid_without_kernel_membership_is_not_shell_identity() {
    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("properties");
    std::fs::write(
        &helper,
        "#!/bin/sh\nprintf 'ControlGroup=\\nMainPID=1234\\n'\n",
    )
    .unwrap();
    seal_test_executable(&helper);
    let backend = SystemdLaunchUnitBackend::new(helper.clone(), helper, 1000, 2002).unwrap();
    let shell = SystemdShellUnit::new(backend, "korri-shell.service", false).unwrap();
    assert!(shell.window_pids().unwrap().is_empty());
}

/// Issue #719: the save folders open to korrid through a bounded unit of
/// the runtime user, with no network and no capabilities, that runs
/// korrid's own `save-access` step on exactly the launch's folders.
#[test]
fn save_access_runs_as_the_runtime_user_on_the_save_folders() {
    let backend = backend(1000);
    let paths = [
        PathBuf::from("/var/lib/korri/users/a/saves/g/country-box"),
        PathBuf::from("/var/lib/korri/users/a/saves/g/with space"),
    ];
    let arguments = backend
        .save_access_arguments(LAUNCH_ID, Path::new("/nix/store/k/bin/korrid"), &paths)
        .unwrap();
    for expected in [
        format!("--unit=korri-save-access-{LAUNCH_ID}.service"),
        "--uid=1000".into(),
        "--gid=2002".into(),
        "--wait".into(),
        "--collect".into(),
        "--property=RuntimeMaxSec=60000000us".into(),
        "--property=NoNewPrivileges=yes".into(),
        "--property=CapabilityBoundingSet=".into(),
        "--property=PrivateNetwork=yes".into(),
    ] {
        assert!(arguments.contains(&expected), "{expected}: {arguments:?}");
    }
    let tail = arguments.iter().position(|a| a == "--").unwrap();
    assert_eq!(
        arguments[tail + 1..],
        [
            "/nix/store/k/bin/korrid",
            "save-access",
            "/var/lib/korri/users/a/saves/g/country-box",
            "/var/lib/korri/users/a/saves/g/with space",
        ]
    );
    assert!(backend
        .save_access_arguments("not-a-launch", Path::new("/k"), &paths)
        .is_err());
}

#[test]
fn games_bound_stop_without_shortening_hooks() {
    let backend = backend(1000);
    let command = vec!["/bin/game".into()];
    let environment = BTreeMap::new();
    let game = backend
        .launch_arguments(LAUNCH_ID, &command, &environment)
        .unwrap();
    assert!(game.contains(&"--property=TimeoutStopSec=30s".into()));
    let hook = backend
        .hook_arguments(
            LAUNCH_ID,
            0,
            &command,
            "true",
            Duration::from_secs(60),
            &environment,
        )
        .unwrap();
    assert!(hook.contains(&"--property=RuntimeMaxSec=60000000us".into()));
    assert!(hook.contains(&"--property=TimeoutStopSec=5s".into()));
    assert!(!hook.contains(&"--property=TimeoutStopSec=30s".into()));
}

#[test]
fn stop_acknowledges_the_job_without_waiting_or_removing_live_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("systemctl");
    // A blocking stop must fail this test, not hold up the test runner.
    std::fs::write(
        &helper,
        concat!(
            "#!/bin/sh\ncase \"$3\" in\n",
            "show) printf 'LoadState=loaded\\nActiveState=deactivating\\n';;\n",
            "stop) case \"$*\" in *--no-block*) exit 0;; *) exit 42;; esac;;\n",
            "esac\n",
        ),
    )
    .unwrap();
    seal_test_executable(&helper);
    let mut backend = SystemdLaunchUnitBackend::new(helper.clone(), helper, 1000, 1000).unwrap();
    backend.diagnostics_root = root.path().join("launches");
    let directory = backend.diagnostics_root.join(LAUNCH_ID);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("stderr"), "still live").unwrap();
    backend.stop(LAUNCH_ID).unwrap();
    assert_eq!(backend.state(LAUNCH_ID).unwrap(), LaunchUnitState::Stopping);
    assert!(directory.join("stderr").exists());
    std::fs::write(
        &backend.systemctl,
        concat!(
            "#!/bin/sh\ncase \"$3\" in\n",
            "show) printf 'LoadState=loaded\\nActiveState=active\\n';;\n",
            "stop) echo 'stop refused' >&2; exit 1;;\nesac\n",
        ),
    )
    .unwrap();
    let error = backend.stop(LAUNCH_ID).unwrap_err();
    assert_eq!(error.kind, LaunchUnitErrorKind::Failed);
    assert!(error.message.contains("stop refused"));
    assert!(directory.join("stderr").exists());
}

#[test]
fn backend_without_a_stream_root_validates() {
    let mut backend = backend(1000);
    let mut expected = backend
        .launch_arguments(LAUNCH_ID, &["/bin/game".into()], &BTreeMap::new())
        .unwrap();
    let hidden = expected
        .iter_mut()
        .find(|argument| argument.starts_with("--property=InaccessiblePaths="))
        .unwrap();
    *hidden = hidden.replace(" -/home/korri/.config/sunshine", "");
    for configured in [None, Some("".into())] {
        backend.stream_private_state_root = optional_path(configured);
        assert_eq!(backend.stream_private_state_root, None);
        backend.validate().unwrap();
        assert_eq!(
            backend
                .launch_arguments(LAUNCH_ID, &["/bin/game".into()], &BTreeMap::new())
                .unwrap(),
            expected
        );
    }
}

#[test]
fn invalid_configured_stream_roots_are_still_rejected() {
    let mut backend = backend(1000);
    for configured in [
        "relative/sunshine",
        "/",
        "/private/../sunshine",
        "/private/./sunshine",
        "/private//sunshine",
        "/private/space path",
        "/private/line\nbreak",
    ] {
        backend.stream_private_state_root = optional_path(Some(configured.into()));
        assert_eq!(backend.stream_private_state_root, Some(configured.into()));
        for error in [
            backend.validate().unwrap_err(),
            backend.live_launch_ids().unwrap_err(),
            backend
                .launch_arguments(LAUNCH_ID, &["/bin/game".into()], &BTreeMap::new())
                .unwrap_err(),
        ] {
            assert_eq!(error.kind, LaunchUnitErrorKind::InvalidConfiguration);
            assert_eq!(error.message, "stream-host private state root must be a normalized absolute path without whitespace");
        }
    }
}

const SHELL: &str = "korri-shell.service";

#[test]
fn launch_settings_units_use_the_games_slice_with_an_enabled_cpu_controller() {
    let args = backend(1000)
        .launch_arguments(LAUNCH_ID, &["/bin/game".into()], &BTreeMap::new())
        .unwrap();
    assert!(args.contains(&"--slice=korri-games.slice".into()));
    assert!(args.contains(&"--property=CPUWeight=100".into()));
    assert_eq!(
        DEFAULT_UNIT_CGROUP_ROOT,
        "/sys/fs/cgroup/korri.slice/korri-games.slice"
    );
}

#[test]
fn identity_only_shell_never_calls_freezer_helpers() {
    // This backend's helper paths are not executables. Either freezer
    // call would fail if the disabled gate performed an effect.
    let shell = SystemdShellUnit::new(backend(1000), SHELL, false).unwrap();
    assert!(!shell.freezer_enabled());
    shell.freeze().unwrap();
    shell.thaw().unwrap();
}

#[test]
fn shell_native_calls_need_no_unit_reference_or_extra_authority() {
    let shell = SystemdShellUnit::new(backend(1000), SHELL, true).unwrap();
    for method in ["FreezeUnit", "ThawUnit"] {
        assert_eq!(
            shell.verb_arguments(method),
            [
                "--system",
                "--allow-interactive-authorization=no",
                "call",
                "org.freedesktop.systemd1",
                "/org/freedesktop/systemd1",
                "org.freedesktop.systemd1.Manager",
                method,
                "s",
                SHELL,
            ]
        );
    }
    // Real D-Bus authorization and settled replies are exercised by
    // clients/shell/nix/freezer-vm-test.nix, not helper emulation.
}

#[test]
fn shell_unit_must_be_one_exact_non_game_service() {
    for unit in [
        "",
        ".service",
        "korri-shell",
        "korri-shell.socket",
        "-korri-shell.service",
        "../korri-shell.service",
        "korri shell.service",
        "korri-*.service",
        "korri-game-0123456789abcdef0123456789abcdef.service",
    ] {
        assert_eq!(
            SystemdShellUnit::new(backend(1000), unit, true)
                .unwrap_err()
                .kind,
            LaunchUnitErrorKind::InvalidConfiguration,
            "accepted {unit:?}"
        );
    }
    for unit in [SHELL, "cage@tty1.service"] {
        assert!(
            SystemdShellUnit::new(backend(1000), unit, true).is_ok(),
            "{unit}"
        );
    }
}

#[test]
fn runner_identity_decodes_strict_systemd_environment_serialization() {
    for serialized in [
        "Environment=DISPLAY=:0 KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba HOME=/home/korri",
        "Environment=\"DISPLAY=hello world\" \"KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba\" OTHER=a\\\\b",
        "Environment=KORRI_LIVE_RUNNER_ID=@korri:mgba\\x2fmgba",
        "Environment=KORRI_LIVE_RUNNER_ID_SUFFIX=@korri:other/value OTHER=KORRI_LIVE_RUNNER_ID=@korri:also/valid KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba",
    ] {
        assert_eq!(
            SystemdLaunchUnitBackend::parse_runner_id(serialized).unwrap(),
            Some("@korri:mgba/mgba".into())
        );
    }
    assert_eq!(
        SystemdLaunchUnitBackend::parse_runner_id("Environment=DISPLAY=:0").unwrap(),
        None
    );
}

#[test]
fn runner_identity_rejects_ambiguous_or_malformed_systemd_metadata() {
    for serialized in [
        "Environment=KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba KORRI_LIVE_RUNNER_ID=@korri:mgba/other",
        "Environment=\"KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba",
        "Environment=BROKEN KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba",
        "Environment=9BROKEN=value KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba",
        "Environment=DISPLAY=:0 DISPLAY=:1 KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba",
        "Environment=KORRI_LIVE_RUNNER_ID=",
        "Environment=KORRI_LIVE_RUNNER_ID=mgba",
        "Environment=KORRI_LIVE_RUNNER_ID=@korri:mgba",
        "Environment=KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba\\q",
        "KORRI_LIVE_RUNNER_ID=@korri:mgba/mgba",
    ] {
        assert!(
            SystemdLaunchUnitBackend::parse_runner_id(serialized).is_err(),
            "accepted {serialized:?}"
        );
    }
}

#[test]
fn game_and_modifier_sandboxes_hide_the_cli_socket_and_its_parent() {
    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("person");
    std::fs::create_dir(&parent).unwrap();
    let socket = parent.join("cli.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let mut backend = backend(unsafe { libc::geteuid() });
    backend.cli_socket = socket.clone();
    backend.cli_directory = parent.clone();
    backend.compositor_wayland_socket = Some(root.path().join("wayland"));
    for modifiers in [false, true] {
        let properties = backend
            .sandbox_properties(
                LAUNCH_ID,
                &LaunchSandbox {
                    netplay_config_source: None,
                    modifiers,
                    plugin: false,
                    pulse_audio: false,
                    steam_engine: false,
                    left_to_sandbox: vec![],
                },
                AudioSocket::Required,
                &BTreeMap::new(),
                None,
            )
            .unwrap();
        let hidden = properties
            .iter()
            .find_map(|property| property.strip_prefix("--property=InaccessiblePaths="))
            .unwrap();
        assert!(hidden
            .split_whitespace()
            .any(|path| path == socket.to_str().unwrap()));
        assert!(hidden
            .split_whitespace()
            .any(|path| path == parent.to_str().unwrap()));
        // A phone grants this UID access to its parent's socket. Neither
        // an ordinary game nor a modifier gets that other user's runtime.
        assert!(hidden.split_whitespace().any(|path| path == "/run/user"));
    }
    let helper = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cli-sandbox.py");
    let result = std::process::Command::new(helper)
        .arg(&socket)
        .arg(&parent)
        .output()
        .unwrap();
    if result.status.code() == Some(77) {
        eprintln!("SKIP real namespace negative check: user/mount namespaces or systemd inaccessible inodes unavailable");
    } else {
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[test]
fn games_hide_the_moonlight_keydir_and_only_viewer_units_can_read_it() {
    let backend = backend(2001);
    let command = ["/games/program".into()];
    let game = backend
        .launch_arguments(LAUNCH_ID, &command, &BTreeMap::new())
        .unwrap();
    let viewer = backend
        .for_stream_viewer()
        .launch_arguments(LAUNCH_ID, &command, &BTreeMap::new())
        .unwrap();
    let game_paths = game
        .iter()
        .find(|arg| arg.starts_with("--property=InaccessiblePaths="))
        .unwrap();
    let viewer_paths = viewer
        .iter()
        .find(|arg| arg.starts_with("--property=InaccessiblePaths="))
        .unwrap();
    assert!(game_paths.ends_with(" -/home/korri/.config/moonlight"));
    assert_eq!(
        game_paths
            .strip_suffix(" -/home/korri/.config/moonlight")
            .unwrap(),
        viewer_paths
    );
    let mut permitted = game;
    *permitted
        .iter_mut()
        .find(|arg| arg.starts_with("--property=InaccessiblePaths="))
        .unwrap() = viewer_paths.clone();
    assert_eq!(permitted, viewer);
}

#[test]
fn pulse_opt_in_exposes_only_the_launch_socket_and_hides_helper_state_and_devices() {
    for uid in [2001, 3001] {
        for alsa in [None, Some(PathBuf::from("/nix/store/abc-korri-game-alsa"))] {
            let backend = backend(uid).with_game_alsa_config(alsa.clone());
            let command = ["/games/retroarch".into()];
            let baseline = backend
                .launch_arguments(LAUNCH_ID, &command, &BTreeMap::new())
                .unwrap();
            let launch = backend
                .launch_arguments(
                    LAUNCH_ID,
                    &command,
                    &BTreeMap::from([(
                        "PULSE_SERVER".into(),
                        "unix:/run/korri-game-audio/native".into(),
                    )]),
                )
                .unwrap();
            let mut expected = baseline.clone();
            // The baseline has no bind; the launch's follows PrivatePIDs.
            let pids = expected
                .iter()
                .position(|arg| arg == "--property=PrivatePIDs=yes")
                .unwrap();
            expected.insert(pids + 1, format!(
                "--property=BindReadOnlyPaths=/run/korri-game-audio-{LAUNCH_ID}/native:/run/korri-game-audio/native{}",
                alsa.as_ref()
                    .map(|path| format!(" {}:/etc/alsa/conf.d", path.display()))
                    .unwrap_or_default()
            ));
            let hidden = expected
                .iter_mut()
                .find(|arg| arg.starts_with("--property=InaccessiblePaths="))
                .unwrap();
            *hidden = hidden.replace(
                " -/dev/snd ",
                &format!(" -/dev/snd -/run/korri-game-audio-{LAUNCH_ID} "),
            );
            let separator = expected.iter().position(|arg| arg == "--").unwrap();
            expected.insert(
                separator,
                "--setenv=PULSE_SERVER=unix:/run/korri-game-audio/native".into(),
            );
            assert_eq!(launch, expected);
            // The helper directory is hidden, never bound whole.
            assert!(!launch
                .iter()
                .any(|arg| arg.contains(&format!("/run/korri-game-audio-{LAUNCH_ID}:"))));
            // Devices are denied with and without the Pulse opt-in.
            for arguments in [&baseline, &launch] {
                let paths = arguments
                    .iter()
                    .find_map(|arg| arg.strip_prefix("--property=InaccessiblePaths="))
                    .unwrap();
                assert!(paths.split_whitespace().any(|path| path == "-/dev/snd"));
            }
        }
    }
    let invalid = backend(2001).with_game_alsa_config(Some("relative/alsa".into()));
    assert!(invalid
        .launch_arguments(
            LAUNCH_ID,
            &["/games/retroarch".into()],
            &BTreeMap::from([(
                "PULSE_SERVER".into(),
                "unix:/run/korri-game-audio/native".into(),
            )]),
        )
        .is_err());
}

#[test]
fn stream_viewers_reach_the_device_pulse_server_without_a_launch_audio_unit() {
    let viewer = backend(2001)
        .with_game_alsa_config(Some("/nix/store/abc-korri-game-alsa".into()))
        .for_stream_viewer();
    let launch = viewer
        .launch_arguments(
            LAUNCH_ID,
            &["/games/viewer".into()],
            &BTreeMap::from([
                ("DISPLAY".into(), ":7".into()),
                (
                    "PULSE_SERVER".into(),
                    "unix:/run/korri-game-audio/native".into(),
                ),
            ]),
        )
        .unwrap();
    let binds = launch
        .iter()
        .find_map(|arg| arg.strip_prefix("--property=BindReadOnlyPaths="))
        .unwrap();
    assert_eq!(
        binds,
        "/tmp/.X11-unix/X7 /run/user/2001/pulse:/run/korri-game-audio /nix/store/abc-korri-game-alsa:/etc/alsa/conf.d"
    );
    let paths = launch
        .iter()
        .find_map(|arg| arg.strip_prefix("--property=InaccessiblePaths="))
        .unwrap();
    assert!(paths.split_whitespace().any(|path| path == "-/dev/snd"));
    assert!(!paths.contains("korri-game-audio-"), "{paths}");
}

#[test]
fn hook_units_share_the_audio_device_and_helper_state_policy() {
    let backend = backend(2001);
    let environment = BTreeMap::from([(
        "PULSE_SERVER".into(),
        "unix:/run/korri-game-audio/native".into(),
    )]);
    let sandbox = LaunchSandbox::new(&["/games/retroarch".into()], &environment);
    let hook = backend
        .hook_arguments_in_sandbox(
            LAUNCH_ID,
            0,
            &["/games/retroarch".into()],
            "true",
            Duration::from_secs(5),
            &BTreeMap::new(),
            &sandbox,
        )
        .unwrap();
    let paths = hook
        .iter()
        .find_map(|arg| arg.strip_prefix("--property=InaccessiblePaths="))
        .unwrap();
    for hidden in [
        "-/dev/snd".to_owned(),
        format!("-/run/korri-game-audio-{LAUNCH_ID}"),
    ] {
        assert!(
            paths.split_whitespace().any(|path| path == hidden),
            "{paths}"
        );
    }
    // A hook may run while no audio unit exists, so its socket is optional;
    // the game's stays mandatory.
    let binds = hook
        .iter()
        .find_map(|arg| arg.strip_prefix("--property=BindReadOnlyPaths="))
        .unwrap();
    assert!(binds.split_whitespace().any(|bind| bind
        == format!("-/run/korri-game-audio-{LAUNCH_ID}/native:/run/korri-game-audio/native")));
    let game = backend
        .launch_arguments(LAUNCH_ID, &["/games/retroarch".into()], &environment)
        .unwrap();
    let binds = game
        .iter()
        .find_map(|arg| arg.strip_prefix("--property=BindReadOnlyPaths="))
        .unwrap();
    assert!(binds.split_whitespace().any(|bind| bind
        == format!("/run/korri-game-audio-{LAUNCH_ID}/native:/run/korri-game-audio/native")));
}

/// Real systemd on a device: KORRI_REAL_HOOK_AUDIO_CHECK=1, run as root with
/// korrid's service environment. A before-hook runs before the launch's
/// audio unit exists, a live hook while it runs, an after-hook after it
/// stopped. Each unit must start and exit 0 with sound devices denied.
#[test]
#[ignore = "needs root, systemd and the configured game audio helper"]
fn real_hook_units_start_before_during_and_after_the_launch_audio_unit() {
    if std::env::var_os("KORRI_REAL_HOOK_AUDIO_CHECK").is_none() {
        return;
    }
    let backend = SystemdLaunchUnitBackend::for_current_process();
    let launch = format!("{:032x}", std::process::id() as u128 * 7919 + 0x510);
    let environment = BTreeMap::from([(
        "PULSE_SERVER".into(),
        "unix:/run/korri-game-audio/native".into(),
    )]);
    let command = ["/bin/true".to_owned()];
    let sandbox = LaunchSandbox::new(&command, &environment);
    assert!(sandbox.pulse_audio);
    let hook = |step: usize, script: &str| {
        let arguments = backend
            .hook_arguments_in_sandbox(
                &launch,
                step,
                &command,
                script,
                Duration::from_secs(20),
                &BTreeMap::new(),
                &sandbox,
            )
            .unwrap();
        let output = std::process::Command::new(&backend.systemd_run)
            .args(&arguments)
            .output()
            .unwrap();
        eprintln!(
            "REAL_HOOK step={step} status={:?} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        output.status.success()
    };
    let no_devices = "[ ! -r /dev/snd ] && [ ! -x /dev/snd ]";
    let helper_hidden = format!("[ ! -r /run/korri-game-audio-{launch} ]");
    assert!(
        !Path::new(&format!("/run/korri-game-audio-{launch}")).exists(),
        "before-hook must run without the launch audio unit"
    );
    assert!(
        hook(0, &format!("{no_devices} && {helper_hidden}")),
        "before-hook"
    );
    backend.prepare_audio(&launch).unwrap();
    let live = hook(
        1,
        &format!("{no_devices} && {helper_hidden} && [ -S /run/korri-game-audio/native ]"),
    );
    backend.audio_verb(&launch, "stop").unwrap();
    assert!(live, "hook during the audio lifetime sees only the socket");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while Path::new(&format!("/run/korri-game-audio-{launch}")).exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "audio unit did not stop"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(hook(2, no_devices), "after-hook");
}

#[test]
fn game_and_hook_bind_the_selected_x_display_not_the_parents_display() {
    let backend = backend(2001);
    let command = ["/games/retroarch".into()];
    let environment = BTreeMap::from([("DISPLAY".into(), ":7".into())]);
    let game = backend
        .launch_arguments(LAUNCH_ID, &command, &environment)
        .unwrap();
    let hook = backend
        .hook_arguments_in_sandbox(
            LAUNCH_ID,
            0,
            &command,
            "true",
            Duration::from_secs(1),
            &environment,
            &LaunchSandbox::new(&command, &environment),
        )
        .unwrap();
    for args in [game, hook] {
        assert!(args.contains(&"--setenv=DISPLAY=:7".into()));
        assert!(args.contains(&"--property=BindReadOnlyPaths=/tmp/.X11-unix/X7".into()));
        assert!(!args.iter().any(|arg| arg.contains("/tmp/.X11-unix/X0")));
    }
    for display in [":", ":7/../../other", "localhost:7", ":7 socket"] {
        let environment = BTreeMap::from([("DISPLAY".into(), display.into())]);
        assert!(backend
            .launch_arguments(LAUNCH_ID, &command, &environment)
            .is_err());
    }
}

#[test]
fn absent_or_other_pulse_servers_do_not_add_a_bind() {
    let backend = backend(2001);
    let command = ["/games/retroarch".into()];
    let baseline = backend
        .launch_arguments(LAUNCH_ID, &command, &BTreeMap::new())
        .unwrap();
    // No bind means no property: systemd refuses an empty BindReadOnlyPaths=.
    assert!(!baseline
        .iter()
        .any(|arg| arg.starts_with("--property=BindReadOnlyPaths")));
    for value in [
        "",
        "tcp:localhost:4713",
        "unix:/run/user/2001/pulse/native",
        "/run/korri-game-audio/native",
        "unix:/run/korri-game-audio/native/",
        "unix:/run/korri-game-audio/native ",
        "unix:/run/korri-game-audio/native unix:/run/user/2001/bus",
    ] {
        let launch = backend
            .launch_arguments(
                LAUNCH_ID,
                &command,
                &BTreeMap::from([("PULSE_SERVER".into(), value.into())]),
            )
            .unwrap();
        let mut expected = baseline.clone();
        let separator = expected.iter().position(|arg| arg == "--").unwrap();
        expected.insert(separator, format!("--setenv=PULSE_SERVER={value}"));
        assert_eq!(launch, expected);
    }
}

#[test]
fn configured_runtime_uid_cannot_inject_a_mount_path() {
    // A test-specific variable avoids changing the process's runtime identity.
    const NAME: &str = "KORRID_SYSTEMD_UNIT_TEST_RUNTIME_UID";
    for value in [
        "../control",
        "2001/pulse:/run/escape",
        "2001 /run/escape",
        "-1",
        "4294967296",
        "0",
    ] {
        std::env::set_var(NAME, value);
        let parsed = configured_runtime_id(NAME);
        std::env::remove_var(NAME);
        assert_eq!(parsed, None, "accepted {value:?}");
    }
    let error = SystemdLaunchUnitBackend::new(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        0,
        2002,
    )
    .unwrap_err();
    assert_eq!(error.kind, LaunchUnitErrorKind::InvalidConfiguration);
}

#[test]
fn native_wayland_x11_fallback_does_not_bind_the_raw_socket() {
    let backend =
        backend(1001).with_compositor_wayland_socket(Some("/run/published-wayland".into()));
    let sandbox = LaunchSandbox {
        plugin: true,
        ..Default::default()
    };
    let env = BTreeMap::from([
        ("DISPLAY".into(), ":9".into()),
        ("WAYLAND_DISPLAY".into(), "/run/published-wayland".into()),
        ("SWAYSOCK".into(), "/run/sway-control".into()),
    ]);
    let args = backend
        .game_arguments(LAUNCH_ID, &["/bin/true".into()], &env, &sandbox, None)
        .unwrap();
    assert!(args
        .iter()
        .any(|arg| arg == "--property=BindReadOnlyPaths=/tmp/.X11-unix/X9"));
    assert!(args.iter().any(|arg| arg == "--setenv=DISPLAY=:9"));
    assert!(
        !args
            .iter()
            .any(|arg| arg.contains("/run/published-wayland")
                || arg.starts_with("--setenv=SWAYSOCK="))
    );
}

#[test]
fn native_wayland_invalid_arguments_leave_no_exit_channel() {
    let root = tempfile::tempdir().unwrap();
    let mut backend = backend(1001);
    backend.diagnostics_root = root.path().join("launches");
    let sandbox = LaunchSandbox {
        plugin: true,
        ..Default::default()
    };
    let error = backend
        .launch(LAUNCH_ID, &[], &BTreeMap::new(), &sandbox)
        .unwrap_err();
    assert_eq!(error.kind, LaunchUnitErrorKind::InvalidConfiguration);
    assert!(!backend.diagnostics_root.exists());
}
