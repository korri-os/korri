use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

#[test]
fn modifier_completion_and_stop_do_not_clean_the_games_private_runtime_entries() {
    use crate::launcher::plugin_launch::{LaunchComposition, ResolvedLaunchModifier};
    use std::os::unix::fs::{symlink, MetadataExt};

    let id = "0123456789abcdef0123456789abcdef";
    let uid = unsafe { libc::geteuid() };
    let command = vec![
        "/bin/korrid".into(),
        "plugin-launch".into(),
        "/pkg/plugin.ts".into(),
        "{}".into(),
        serde_json::to_string(&LaunchComposition {
            modifiers: vec![ResolvedLaunchModifier {
                display_change: None,
                modifier_id: "@test:wrapper/main".into(),
                manifest: "/pkg/manifest.json".into(),
                entry: "plugin.ts".into(),
                settings: Default::default(),
                config: Default::default(),
            }],
            display: None,
            ..Default::default()
        })
        .unwrap(),
    ];
    // A collected unit and a retained inactive unit both mean Completed.
    // Leave runtime entries in place: korrid must not depend on their removal.
    // SIGKILL retains a failed unit until stop/reset-failed cleans it up.
    for reply in [
        "LoadState=not-found\n",
        "LoadState=loaded\nActiveState=inactive\n",
        "LoadState=loaded\nActiveState=failed\nExecMainCode=2\nExecMainStatus=9\n",
    ] {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("systemctl");
        fs::write(&helper, format!("#!/bin/sh\nprintf '{reply}'\n")).unwrap();
        seal_test_executable(&helper);
        let mut backend =
            SystemdLaunchUnitBackend::new(helper.clone(), helper, uid, unsafe { libc::getegid() })
                .unwrap()
                .with_compositor_wayland_socket(Some("/run/published-wayland".into()));
        backend.diagnostics_root = root.path().join("launches");
        backend
            .launch(
                id,
                &command,
                &BTreeMap::new(),
                &LaunchSandbox::new(&command, &BTreeMap::new()),
            )
            .unwrap();
        let arguments = backend
            .launch_arguments(id, &command, &BTreeMap::new())
            .unwrap();
        let runtime = arguments
            .iter()
            .find_map(|arg| arg.strip_prefix("--setenv=XDG_RUNTIME_DIR="))
            .unwrap();
        let bind = arguments
            .iter()
            .find_map(|arg| arg.strip_prefix("--property=BindPaths="))
            .unwrap();
        let diagnostics_bind = bind
            .split_whitespace()
            .find(|entry| entry.ends_with("/diagnostics"))
            .unwrap();
        let (source, destination) = diagnostics_bind.split_once(':').unwrap();
        // Model only the directory bind with a symlink, without mount privileges.
        // Derive both paths from the real unit arguments so the old whole-runtime
        // bind puts dconf in the diagnostic source and fails this regression.
        let runtime = root.path().join(runtime.strip_prefix('/').unwrap());
        let destination = root.path().join(destination.strip_prefix('/').unwrap());
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        symlink(source, &destination).unwrap();
        let private = runtime.join("dconf");
        fs::create_dir(&private).unwrap();
        fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(private.join("user"), "private settings").unwrap();
        assert_eq!(fs::metadata(&private).unwrap().uid(), backend.runtime_uid);
        assert_eq!(fs::metadata(&private).unwrap().mode() & 0o777, 0o700);
        // The unprivileged harness uses its own uid for both processes.
        // An unreadable sibling models korrid's lack of traversal rights
        // to another uid's 0700 directory, without requiring chown privileges.
        let unreadable = runtime.join("private-unreadable");
        fs::create_dir(&unreadable).unwrap();
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
        let result = if reply.contains("ActiveState=failed") {
            assert_eq!(
                backend.state(id).unwrap_err().kind,
                LaunchUnitErrorKind::UnitFailed
            );
            backend.stop(id).map(|()| LaunchUnitState::Completed)
        } else {
            backend.state(id)
        };
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(result.unwrap(), LaunchUnitState::Completed);
        assert!(!backend.diagnostics_root.join(id).exists());
        assert!(
            private.exists(),
            "korrid traversed the game runtime directory"
        );
    }
}

#[test]
fn composed_display_recovers_from_exact_live_unit_environment_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("systemctl");
    let display = crate::launcher::plugin_launch::PluginDisplay {
        width: 640,
        height: 480,
    };
    let assignment = format!("{DISPLAY_ENV}={}", serde_json::to_string(&display).unwrap());
    let environment = format!(
        "Environment={}\n",
        serde_json::to_string(&assignment).unwrap()
    );
    fs::write(root.path().join("reply"), environment).unwrap();
    fs::write(
        &helper,
        format!("#!/bin/sh\ncat '{}'\n", root.path().join("reply").display()),
    )
    .unwrap();
    seal_test_executable(&helper);
    let backend =
        SystemdLaunchUnitBackend::new(helper.clone(), helper, unsafe { libc::geteuid() }, unsafe {
            libc::getegid()
        })
        .unwrap();
    assert_eq!(
        backend.display("0123456789abcdef0123456789abcdef").unwrap(),
        Some(display)
    );
}

#[test]
fn placement_recovers_from_exact_live_unit_environment_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("systemctl");
    let plan = super::super::display_placement::Placement {
        layout: Some("Top/Bottom".into()),
        global: true,
        width: 640,
        height: 960,
        outputs: vec!["DSI-2".into(), "DSI-1".into()],
    };
    let assignment = format!("{PLACEMENT_ENV}={}", serde_json::to_string(&plan).unwrap());
    let environment = format!(
        "Environment={}\n",
        serde_json::to_string(&assignment).unwrap()
    );
    fs::write(root.path().join("reply"), environment).unwrap();
    fs::write(
        &helper,
        format!("#!/bin/sh\ncat '{}'\n", root.path().join("reply").display()),
    )
    .unwrap();
    seal_test_executable(&helper);
    let backend =
        SystemdLaunchUnitBackend::new(helper.clone(), helper, unsafe { libc::geteuid() }, unsafe {
            libc::getegid()
        })
        .unwrap();
    assert_eq!(
        backend
            .placement("0123456789abcdef0123456789abcdef")
            .unwrap(),
        Some(plan)
    );
}

#[test]
fn runner_steps_read_the_live_units_status_text_and_allow_child_notifications() {
    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("systemctl");
    fs::write(&helper, "#!/bin/sh\nprintf 'LoadState=loaded\\nActiveState=active\\nFreezerState=running\\nStatusText=korri-step: game\\n'\n").unwrap();
    seal_test_executable(&helper);
    let backend =
        SystemdLaunchUnitBackend::new(helper.clone(), helper, unsafe { libc::geteuid() }, unsafe {
            libc::getegid()
        })
        .unwrap();
    let (state, status) = backend
        .state_with_status("0123456789abcdef0123456789abcdef")
        .unwrap();
    assert_eq!(state, LaunchUnitState::Running);
    assert_eq!(status.as_deref(), Some("korri-step: game"));
    let args = backend
        .launch_arguments(
            "0123456789abcdef0123456789abcdef",
            &["game".into()],
            &BTreeMap::new(),
        )
        .unwrap();
    assert!(args.iter().any(|arg| arg == "--property=NotifyAccess=all"));
}

#[test]
fn failed_unit_uses_only_its_own_bounded_redacted_stderr_and_cleans_normal_completion() {
    let root = tempfile::tempdir().unwrap();
    let helper = root.path().join("systemctl");
    let reply = root.path().join("reply");
    fs::write(
        &reply,
        "LoadState=loaded\nActiveState=failed\nExecMainCode=1\nExecMainStatus=1\nStatusText=\nEnvironment=KORRI_LAUNCH_DIAGNOSTICS_DIRECTORY=/run/korri-game-0123456789abcdef0123456789abcdef/diagnostics\n",
    )
    .unwrap();
    fs::write(&helper, format!("#!/bin/sh\ncat '{}'\n", reply.display())).unwrap();
    seal_test_executable(&helper);
    let mut backend =
        SystemdLaunchUnitBackend::new(helper.clone(), helper, unsafe { libc::geteuid() }, unsafe {
            libc::getegid()
        })
        .unwrap();
    backend.diagnostics_root = root.path().join("launches");
    let id = "0123456789abcdef0123456789abcdef";
    let directory = backend.diagnostics_root.join(id);
    super::super::launch_diagnostics::create(&directory, unsafe { libc::geteuid() } + 1).unwrap();
    super::super::launch_diagnostics::write_words(
        &directory,
        unsafe { libc::geteuid() } + 1,
        &["--no-such-reviewed-flag".into(), "private-env-value".into()],
    )
    .unwrap();
    fs::write(
        directory.join("stderr"),
        "old message\ncontext\nstartup refused --no-such-reviewed-flag private-env-value\n",
    )
    .unwrap();
    for status in ["", "korri-step: game"] {
        fs::write(&reply, format!("LoadState=loaded\nActiveState=failed\nExecMainCode=1\nExecMainStatus=1\nStatusText={status}\nEnvironment=KORRI_LAUNCH_DIAGNOSTICS_DIRECTORY=/run/korri-game-{id}/diagnostics\n")).unwrap();
        let error = backend.state(id).unwrap_err();
        assert_eq!(error.kind, LaunchUnitErrorKind::UnitFailed);
        assert!(
            error
                .message
                .contains("startup refused [redacted] [redacted]"),
            "status {status:?}: {}",
            error.message
        );
        assert!(!error.message.contains("private-env-value"));
        assert!(!error.message.contains("--no-such-reviewed-flag"));
    }
    fs::write(&reply, format!("LoadState=loaded\nActiveState=failed\nExecMainCode=1\nExecMainStatus=1\nStatusText=plugin-launch: specific compose refusal\nEnvironment=KORRI_LAUNCH_DIAGNOSTICS_DIRECTORY=/run/korri-game-{id}/diagnostics\n")).unwrap();
    let error = backend.state(id).unwrap_err();
    assert!(error
        .message
        .contains("plugin-launch: specific compose refusal"));
    assert!(!error.message.contains("startup refused"));
    assert_eq!(error.cause, None);
    // ADR 0083: the shim's Steam Cloud refusal is typed where korrid reads
    // the unit's status, so no caller reads it from the message.
    fs::write(&reply, format!("LoadState=loaded\nActiveState=failed\nExecMainCode=1\nExecMainStatus=1\nStatusText=plugin-launch: {}\nEnvironment=KORRI_LAUNCH_DIAGNOSTICS_DIRECTORY=/run/korri-game-{id}/diagnostics\n", crate::steam_engine::CONFLICT_REFUSAL)).unwrap();
    let error = backend.state(id).unwrap_err();
    assert_eq!(error.kind, LaunchUnitErrorKind::UnitFailed);
    assert_eq!(error.cause, Some(crate::FailureCause::SteamCloudConflict));
    fs::write(&reply, "LoadState=loaded\nActiveState=inactive\n").unwrap();
    assert_eq!(backend.state(id).unwrap(), LaunchUnitState::Completed);
    assert!(!directory.exists());
}
