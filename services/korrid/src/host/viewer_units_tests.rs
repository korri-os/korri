use super::*;
#[test]
fn linux_viewer_host_pin_is_a_credential_not_a_keydir_file() {
    let backend = SystemdLaunchUnitBackend::new(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        1001,
        1002,
    )
    .unwrap();
    let launch = "0123456789abcdef0123456789abcdef";
    let command = vec!["/nix/store/viewer/bin/korri-viewer".into()];
    let env = BTreeMap::new();
    let sandbox = LaunchSandbox::new(&command, &env);
    let cert = "-----BEGIN CERTIFICATE-----\nY2VydA==\n-----END CERTIFICATE-----\n";
    assert!(backend
        .viewer_arguments(launch, &command, &env, &sandbox, Some(cert), None)
        .is_err());
    let viewer = backend.for_stream_viewer();
    assert!(viewer
        .viewer_arguments(
            launch,
            &command,
            &env,
            &sandbox,
            Some("not a certificate"),
            None
        )
        .is_err());
    let args = viewer
        .viewer_arguments(launch, &command, &env, &sandbox, Some(cert), None)
        .unwrap();
    assert!(args.iter().any(
        |arg| arg == "--setenv=KORRI_MOONLIGHT_SERVER_CERTIFICATE=/run/credentials/korri-game-0123456789abcdef0123456789abcdef.service/moonlight-server.pem"
    ));
    assert!(args.iter().any(|arg| arg
        == &format!(
            "--property=SetCredential=moonlight-server.pem:{}",
            cert.replace('\n', "\\n")
        )));
    assert!(!args
        .iter()
        .any(|arg| arg.contains("server-0123456789abcdef")));
    let bootstrap = viewer
        .viewer_arguments(launch, &command, &env, &sandbox, None, None)
        .unwrap();
    assert!(!bootstrap
        .iter()
        .any(|arg| arg.contains("SetCredential=")
            || arg.contains("KORRI_MOONLIGHT_SERVER_CERTIFICATE=")));
}
#[test]
fn lifecycle_viewer_gets_its_runtime_directory_and_a_search_grant_for_korrid_only() {
    let launch = "0123456789abcdef0123456789abcdef";
    let command = vec!["/nix/store/viewer/bin/korri-viewer".into()];
    let env = BTreeMap::new();
    let sandbox = LaunchSandbox::new(&command, &env);
    let cert = "-----BEGIN CERTIFICATE-----\nY2VydA==\n-----END CERTIFICATE-----\n";
    let backend = SystemdLaunchUnitBackend::new(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        1001,
        1002,
    )
    .unwrap()
    .for_stream_viewer();
    let refused = backend
        .viewer_arguments(launch, &command, &env, &sandbox, Some(cert), Some(976))
        .unwrap_err();
    assert!(refused.message.contains("KORRID_SETFACL"), "{refused:?}");
    let backend = backend.with_acl_editor(Some("/nix/store/acl/bin/setfacl".into()));
    let args = backend
        .viewer_arguments(launch, &command, &env, &sandbox, Some(cert), Some(976))
        .unwrap();
    let separator = args.iter().position(|arg| arg == "--").unwrap();
    let unit = format!("korri-game-{launch}");
    for expected in [
        format!("--property=RuntimeDirectory={unit}"),
        "--property=RuntimeDirectoryMode=0700".into(),
        format!("--property=ExecStartPost=/nix/store/acl/bin/setfacl -m u:976:x /run/{unit}"),
    ] {
        let position = args.iter().position(|arg| *arg == expected);
        assert!(
            position.is_some_and(|position| position < separator),
            "missing unit property {expected}"
        );
    }
    // The certificate reaches the lifecycle viewer as it reaches Moonlight.
    assert!(args
        .iter()
        .any(|arg| arg.starts_with("--property=SetCredential=moonlight-server.pem:")));
    assert_eq!(
        viewer_lifecycle_socket(launch).unwrap(),
        Path::new("/run").join(&unit).join("control/viewer.sock")
    );
    assert!(viewer_lifecycle_socket("../escape").is_err());
    // Moonlight's unit is unchanged: no runtime directory, no grant.
    let moonlight = backend
        .viewer_arguments(launch, &command, &env, &sandbox, Some(cert), None)
        .unwrap();
    assert!(!moonlight
        .iter()
        .any(|arg| arg.contains("RuntimeDirectory") || arg.contains("ExecStartPost")));
}

#[test]
fn linux_viewer_sandbox_keeps_render_nodes_and_libva_drivers_visible() {
    let backend = SystemdLaunchUnitBackend::new(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        1001,
        1002,
    )
    .unwrap()
    .for_stream_viewer();
    let command = vec!["/nix/store/viewer/bin/korri-viewer".into()];
    let environment = BTreeMap::new();
    let sandbox = LaunchSandbox::new(&command, &environment);
    let args = backend
        .viewer_arguments(
            "0123456789abcdef0123456789abcdef",
            &command,
            &environment,
            &sandbox,
            None,
            None,
        )
        .unwrap();
    // The runtime user's render group grants device access. Neither a
    // private /dev nor a device allowlist may remove it in this unit.
    for property in [
        "PrivateDevices=",
        "DevicePolicy=",
        "DeviceAllow=",
        "RootDirectory=",
        "RootImage=",
        "TemporaryFileSystem=",
        "SupplementaryGroups=",
    ] {
        assert!(!args
            .iter()
            .any(|arg| arg.starts_with(&format!("--property={property}"))));
    }
    for target in [
        "/dev/dri/renderD128",
        "/run/opengl-driver/lib/dri/iHD_drv_video.so",
        "/nix/store",
    ] {
        for hidden in args
            .iter()
            .filter_map(|arg| arg.strip_prefix("--property=InaccessiblePaths="))
            .flat_map(str::split_whitespace)
        {
            assert!(
                !Path::new(target).starts_with(hidden.trim_start_matches('-')),
                "{hidden} masks {target}"
            );
        }
    }
}

#[test]
fn linux_viewer_uses_shared_pulse_without_a_second_launch_audio_gate() {
    let backend = SystemdLaunchUnitBackend::new(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        1001,
        1002,
    )
    .unwrap()
    .for_stream_viewer();
    let launch = "0123456789abcdef0123456789abcdef";
    let command = vec!["/nix/store/viewer/bin/korri-viewer".into()];
    let environment = BTreeMap::from([(
        "PULSE_SERVER".into(),
        "unix:/run/korri-game-audio/native".into(),
    )]);
    let sandbox = LaunchSandbox::new(&command, &environment);
    let args = backend
        .viewer_arguments(launch, &command, &environment, &sandbox, None, None)
        .unwrap();
    let binds = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--property=BindReadOnlyPaths="))
        .unwrap();
    assert!(
        binds
            .split_whitespace()
            .any(|bind| bind == "/run/user/1001/pulse:/run/korri-game-audio"),
        "{binds}"
    );
    assert!(
        !binds.contains(&format!("/run/korri-game-audio-{launch}/")),
        "{binds}"
    );
}

#[test]
fn linux_viewer_pin_argument_is_an_absolute_native_credential_path() {
    let backend = SystemdLaunchUnitBackend::new(
        "/nix/store/systemd/bin/systemd-run".into(),
        "/nix/store/systemd/bin/systemctl".into(),
        1001,
        1002,
    )
    .unwrap()
    .for_stream_viewer();
    let launch = "0123456789abcdef0123456789abcdef";
    let command = vec!["/nix/store/viewer/bin/korri-viewer".into()];
    let environment = BTreeMap::from([(
        "KORRI_MOONLIGHT_SERVER_CERTIFICATE".into(),
        "/ignored-caller-pin.pem".into(),
    )]);
    let sandbox = LaunchSandbox::new(&command, &environment);
    let certificate = "-----BEGIN CERTIFICATE-----\nY2VydA==\n-----END CERTIFICATE-----\n";
    let args = backend
        .viewer_arguments(
            launch,
            &command,
            &environment,
            &sandbox,
            Some(certificate),
            None,
        )
        .unwrap();
    let unit = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--unit="))
        .unwrap();
    let pin = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--setenv=KORRI_MOONLIGHT_SERVER_CERTIFICATE="))
        .expect("pinned viewer must receive the native credential path");
    assert_eq!(
        Path::new(pin),
        Path::new("/run/credentials").join(unit).join(PIN)
    );
    assert!(
        Path::new(pin).is_absolute(),
        "transient Environment values do not expand unit specifiers: {pin}"
    );
    assert!(!pin.contains('%'), "unexpanded unit specifier in pin path");
    let other_args = backend
        .viewer_arguments(
            &"f".repeat(32),
            &command,
            &environment,
            &sandbox,
            Some(certificate),
            None,
        )
        .unwrap();
    let other_unit = other_args
        .iter()
        .find_map(|arg| arg.strip_prefix("--unit="))
        .unwrap();
    let other_pin = other_args
        .iter()
        .find_map(|arg| arg.strip_prefix("--setenv=KORRI_MOONLIGHT_SERVER_CERTIFICATE="))
        .unwrap();
    assert_eq!(
        Path::new(other_pin),
        Path::new("/run/credentials").join(other_unit).join(PIN)
    );
    assert_ne!(
        pin, other_pin,
        "a viewer must not use another unit's credential"
    );
}

#[test]
fn linux_viewer_bootstrap_timeout_stops_the_exact_named_sandbox_unit() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let run = root.path().join("systemd-run");
    let ctl = root.path().join("systemctl");
    let args_path = root.path().join("args");
    let calls_path = root.path().join("calls");
    std::fs::write(
        &run,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nsleep 2\n",
            args_path.display()
        ),
    )
    .unwrap();
    // The timed-out unit is active until korrid stops it.
    std::fs::write(
        &ctl,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{calls}'\n{STOPPABLE_UNIT}",
            calls = calls_path.display()
        ),
    )
    .unwrap();
    for path in [&run, &ctl] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut backend =
        SystemdLaunchUnitBackend::with_timeout(run, ctl, 1001, 1002, Duration::from_millis(50))
            .unwrap()
            .for_stream_viewer();
    backend.diagnostics_root = root.path().join("diagnostics");
    let id = "0123456789abcdef0123456789abcdef";
    let command = vec!["/nix/store/viewer/bootstrap".into()];
    let env = BTreeMap::new();
    let error = backend
        .bootstrap_viewer(id, &command, &env, &LaunchSandbox::new(&command, &env))
        .unwrap_err();
    assert!(error.message.contains("bootstrap failed"), "{error:?}");
    assert!(error.message.contains("timed out"), "{error:?}");
    let args = std::fs::read_to_string(args_path).unwrap();
    for expected in [
        "--unit=korri-game-0123456789abcdef0123456789abcdef.service",
        "--wait",
        "--pipe",
        "--property=RuntimeMaxSec=15s",
        "--property=UMask=0077",
        "--uid=1001",
    ] {
        assert!(
            args.lines().any(|arg| arg == expected),
            "missing {expected}"
        );
    }
    assert!(!args.contains("-/home/korri/.config/moonlight"));
    assert!(std::fs::read_to_string(calls_path)
        .unwrap()
        .contains("stop korri-game-0123456789abcdef0123456789abcdef.service"));
}

/// systemctl body: the unit is active until `stop`, then systemd forgets it.
const STOPPABLE_UNIT: &str = r#"case " $* " in
*" stop "*) : > "$0.stopped" ;;
*" show "*) if [ -e "$0.stopped" ]; then echo LoadState=not-found
  else printf 'LoadState=loaded\nActiveState=active\n'; fi ;;
esac
"#;

/// A stream-viewer backend whose systemd-run and systemctl are these scripts.
/// Each script records its arguments, one per line, in `<script>.calls`.
fn scripted_backend(root: &Path, systemd_run: &str, systemctl: &str) -> SystemdLaunchUnitBackend {
    use std::os::unix::fs::PermissionsExt;
    let mut paths = Vec::new();
    for (name, body) in [("systemd-run", systemd_run), ("systemctl", systemctl)] {
        let path = root.join(name);
        let record = "printf '%s\\n' \"$@\" >> \"$0.calls\"\n";
        std::fs::write(&path, format!("#!/bin/sh\n{record}{body}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        paths.push(path);
    }
    let [run, ctl] = <[PathBuf; 2]>::try_from(paths).unwrap();
    let mut backend = SystemdLaunchUnitBackend::new(run, ctl, 1001, 1002)
        .unwrap()
        .for_stream_viewer();
    backend.diagnostics_root = root.join("diagnostics");
    backend
}

/// The identity bootstrap's environment (linux_viewer/production.rs): HOME
/// only, so no X display and no Pulse server.
fn bootstrap(backend: &SystemdLaunchUnitBackend) -> Result<String, LaunchUnitError> {
    let command = vec![
        "/nix/store/viewer/bootstrap".into(),
        "/nix/store/viewer/bin/korri-viewer".into(),
        "/home/korri/.config/moonlight".into(),
    ];
    let env = BTreeMap::from([("HOME".into(), "/home/korri".into())]);
    let sandbox = LaunchSandbox::new(&command, &env);
    backend.bootstrap_viewer("0123456789abcdef0123456789abcdef", &command, &env, &sandbox)
}

#[test]
fn bootstrap_without_display_or_pulse_sets_no_empty_bind() {
    // systemd 261 refuses `BindReadOnlyPaths=` with no value:
    // "Source path  is not absolute."
    let root = tempfile::tempdir().unwrap();
    let cert = "-----BEGIN CERTIFICATE-----\nY2VydA==\n-----END CERTIFICATE-----\n";
    let backend = scripted_backend(
        root.path(),
        &format!("printf '%b' '{}'\n", cert.replace('\n', "\\n")),
        "echo LoadState=not-found\n",
    );
    assert_eq!(bootstrap(&backend).unwrap(), cert);
    let args = std::fs::read_to_string(root.path().join("systemd-run.calls")).unwrap();
    assert!(
        args.lines().any(|arg| arg == "--setenv=HOME=/home/korri"),
        "{args}"
    );
    assert!(
        !args
            .lines()
            .any(|arg| arg.starts_with("--property=BindReadOnlyPaths")),
        "{args}"
    );
}

#[test]
fn refused_bootstrap_unit_reports_systemd_run_stderr_not_a_stop_of_an_unloaded_unit() {
    let root = tempfile::tempdir().unwrap();
    let refusal = "Failed to start transient service unit: Source path  is not absolute.";
    // systemd never loaded the unit, so `systemctl stop` exits 5.
    let backend = scripted_backend(
        root.path(),
        &format!("echo '{refusal}' >&2\nexit 1\n"),
        "case \" $* \" in\n*\" stop \"*) echo 'Unit not loaded.' >&2; exit 5 ;;\n\
         *) echo LoadState=not-found ;;\nesac\n",
    );
    let error = bootstrap(&backend).unwrap_err();
    assert_eq!(error.kind, LaunchUnitErrorKind::Failed);
    assert!(
        error
            .message
            .contains("Moonlight identity bootstrap failed"),
        "{error:?}"
    );
    assert!(error.message.contains(refusal), "{error:?}");
    assert!(!error.message.contains("not loaded"), "{error:?}");
    let calls = std::fs::read_to_string(root.path().join("systemctl.calls")).unwrap();
    assert!(!calls.lines().any(|arg| arg == "stop"), "{calls}");
}

#[test]
fn bootstrap_whose_unit_stop_fails_keeps_the_original_cause() {
    let root = tempfile::tempdir().unwrap();
    let backend = scripted_backend(
        root.path(),
        "echo 'helper exploded' >&2\nexit 1\n",
        "case \" $* \" in\n*\" stop \"*) echo 'stop refused' >&2; exit 1 ;;\n\
         *) printf 'LoadState=loaded\\nActiveState=active\\n' ;;\nesac\n",
    );
    let error = bootstrap(&backend).unwrap_err();
    for expected in [
        "helper exploded",
        "unit stop was not confirmed",
        "stop refused",
    ] {
        assert!(error.message.contains(expected), "{expected}: {error:?}");
    }
}
