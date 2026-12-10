// ADR 0086 (amended 2026-12-10): the overlay's open and close never change
// the companion display's power by themselves; the hold does.
use super::*;

const TEST: &str =
    "host::session_state::tests::display_key::the_overlay_gives_the_companion_display_back_as_it_was";

#[test]
fn the_overlay_gives_the_companion_display_back_as_it_was() {
    const CHILD: &str = "KORRI_COMPANION_POWER_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, "1")
            .env("KORRID_DISPLAYS", r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":0,"width":640,"height":480,"touch":null,"transform":"normal"},{"name":"DSI-1","main":false,"companion":true,"unwatched":false,"mode":"640x480@60Hz","x":0,"y":480,"width":640,"height":480,"touch":null,"transform":"normal"}]"#)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("running 1 test"));
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let tree =
        |focused| compositor_tree_with_focus(9100, focused).replace(SHELL_APP_ID, "korri-shell");
    fs::write(root.path().join("tree"), tree(3)).unwrap();
    fs::write(root.path().join("game-tree"), tree(3)).unwrap();
    fs::write(root.path().join("shell-tree"), tree(2)).unwrap();
    fs::write(root.path().join("power"), "false").unwrap();
    let program = root.path().join("swaymsg");
    // Sway's power for DSI-1 follows the commands korrid sends.
    fs::write(
        &program,
        format!(
            r#"#!/bin/sh
cd '{}' || exit 1
for argument do command="$argument"; done
case "$command" in get_tree) cat tree; exit;; esac
case "$command" in get_outputs) printf '[{{"name":"DSI-2","active":true,"power":true}},{{"name":"DSI-1","active":true,"power":%s}}]' "$(cat power)"; exit;; esac
printf '%s\n' "$command" >> commands
case "$command" in *'output DSI-1 power on'*) printf true > power;; esac
case "$command" in *'output DSI-1 power off'*) printf false > power;; esac
case "$command" in
 *'[con_id=2] focus'*) cp shell-tree tree;;
 *'[con_id=3] focus'*) cp game-tree tree;;
esac
printf '[{{"success":true}}]'
"#,
            root.path().display()
        ),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let compositor = Arc::new(
        super::super::super::sway_test_peer::ScriptedSwayControl::new(
            program,
            root.path().join("socket"),
            Duration::from_secs(1),
        )
        .unwrap(),
    );
    let backend = Arc::new(DeterministicBackend::default());
    let control = HostSessionControl::new(root.path(), backend.clone())
        .with_compositor(compositor)
        .with_shell(Arc::new(RecordingShellUnit::default()));
    let prepared = prepare(&control, "one");
    let id = prepared.launch_id;
    backend.set_pids(&id, &[9100]);
    assert!(matches!(control.status(), HostSessionStatus::Running { .. }));
    let power = || fs::read_to_string(root.path().join("power")).unwrap();
    let round_trip = || {
        assert!(matches!(
            control.freeze(&id),
            HostSessionFreezeChange::Changed { .. }
        ));
        assert_eq!(power(), "true", "the overlay lights the companion display");
        assert!(matches!(
            control.thaw(&id),
            HostSessionFreezeChange::Changed { .. }
        ));
        power()
    };
    // Rule 2: a single-screen game starts with the companion display dark,
    // and the overlay's close returns it there.
    assert_eq!(round_trip(), "false");
    // The hold lights it; the overlay's close no longer darkens it.
    control.toggle_companion_power().unwrap();
    assert_eq!(power(), "true");
    assert_eq!(round_trip(), "true");
    // The hold darkens it again, and the close returns it dark.
    control.toggle_companion_power().unwrap();
    assert_eq!(power(), "false");
    assert_eq!(round_trip(), "false");
    // A hold while the overlay is open is the choice the close keeps.
    assert!(matches!(
        control.freeze(&id),
        HostSessionFreezeChange::Changed { .. }
    ));
    control.toggle_companion_power().unwrap();
    assert_eq!(power(), "false");
    assert!(matches!(
        control.thaw(&id),
        HostSessionFreezeChange::Changed { .. }
    ));
    assert_eq!(power(), "false");
}
