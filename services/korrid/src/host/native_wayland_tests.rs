use super::*;
use serde_json::json;

const ID: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn native_wayland_selection_uses_the_runner_and_the_bubblewrap_switch() {
    let command = |runner: &str, modifier: Option<&str>| {
        let modifiers = modifier.map_or_else(Vec::new, |id: &str| {
            vec![json!({
                "modifierId":id,"manifest":"/test/manifest.json","entry":"plugin.ts",
                "settings":{},"config":{}
            })]
        });
        vec![
            "/korrid".into(),
            "plugin-prepare".into(),
            "/plugin.ts".into(),
            json!({
                "runnerId":runner,"program":"/bin/true","accountRoot":"/account",
                "saveRoot":"/saves","cacheRoot":"/cache","files":{},"artifacts":{}
            })
            .to_string(),
            json!({"modifiers":modifiers}).to_string(),
        ]
    };
    let native = crate::config::library::PROGRAM_RUNNER;
    assert!(eligible(&command(native, None)));
    assert!(eligible(&command(
        native,
        Some(crate::launcher::bubblewrap::SANDBOX)
    )));
    assert!(!eligible(&command(
        native,
        Some("@korri:gamescope/default")
    )));
    assert!(!eligible(&command("@korri:other/program", None)));
}

#[test]
fn native_wayland_failed_connection_leaves_no_socket() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    assert!(Listener::open(root.path(), ID, Some(&root.path().join("missing"))).is_err());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn native_wayland_startup_unlinks_old_launch_socket_only() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let path = root.path().join(format!("{PREFIX}{ID}"));
    let _socket = UnixListener::bind(&path).unwrap();
    let journal = root.path().join(ID);
    fs::create_dir(&journal).unwrap();
    clean_leftovers(root.path());
    assert!(!path.exists());
    assert!(journal.is_dir());
}

/// Run with the published socket of a disposable Korri-patched Sway and
/// wayland-info and grim on PATH. This does not use an existing desktop.
#[test]
#[ignore = "needs a running disposable patched Sway, wayland-info and grim"]
fn native_wayland_compositor_hides_privileged_protocols() {
    use std::process::Command;
    let parent = PathBuf::from(std::env::var_os("TEST_KORRI_SWAY_SOCKET").unwrap());
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let listener = Listener::open(root.path(), ID, Some(&parent)).unwrap();
    let run = |command, display: &Path, args: &[&str]| {
        Command::new(command)
            .args(args)
            .env_remove("WAYLAND_SOCKET")
            .env("WAYLAND_DISPLAY", display)
            .env("XDG_RUNTIME_DIR", root.path())
            .output()
            .unwrap()
    };
    let globals = |path: &Path| {
        let result = run("wayland-info", path, &[]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    let raw = globals(&parent);
    let restricted = globals(&listener.file.0);
    assert!(restricted.contains("xdg_wm_base"));
    for privilege in [
        "zwlr_screencopy_manager_v1",
        "zwp_virtual_keyboard_manager_v1",
        "zwlr_layer_shell_v1",
        "ext_image_copy_capture_manager_v1",
        "zwlr_virtual_pointer_manager_v1",
        "zwlr_data_control_manager_v1",
        "ext_data_control_manager_v1",
        "wp_security_context_manager_v1",
    ] {
        assert!(raw.contains(privilege), "raw socket lacks {privilege}");
        assert!(
            !restricted.contains(privilege),
            "restricted socket offers {privilege}"
        );
    }
    let rejected = run("grim", &listener.file.0, &["-"]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr)
        .contains("doesn't support the screen capture protocol"));
    let path = listener.file.0.clone();
    drop(listener);
    assert!(!path.exists());
}

#[test]
fn native_wayland_names_the_unit_runtime_folder_for_bubblewrap() {
    let [runtime, display] = environment(ID);
    let runtime = runtime.strip_prefix("--setenv=XDG_RUNTIME_DIR=").unwrap();
    let display = display.strip_prefix("--setenv=WAYLAND_DISPLAY=").unwrap();
    assert_eq!(runtime, format!("/run/korri-game-{ID}"));
    assert_eq!(Path::new(display).parent(), Some(Path::new(runtime)));
}
