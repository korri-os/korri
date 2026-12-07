//! Output events re-place the catalog's lower pane (ADR 0086). Each test
//! runs in a child process: the display facts are korrid's environment.
use super::super::super::compositor_focus::{CompositorEvent, CompositorEvents, FocusCandidate};
use super::super::super::systemd_unit::{InMemoryLaunchUnitBackend, RecordingShellUnit};
use super::*;
use std::{collections::VecDeque, sync::atomic::Ordering};

const CHILD: &str = "KORRI_PANE_RECLAIM_TEST_CHILD";
/// The Thor: DSI-2 on top is the main display, DSI-1 under it.
const THOR: &str = r#"[{"name":"DSI-2","main":true,"unwatched":false,"mode":"1080x1240@60Hz","x":0,"y":0,"width":1080,"height":1240,"touch":null,"transform":"normal"},{"name":"DSI-1","main":false,"unwatched":false,"mode":"1080x1240@60Hz","x":0,"y":1240,"width":1080,"height":1240,"touch":null,"transform":"normal"}]"#;
const DSI1_BACK: &str = r#"[{"name":"DSI-2","active":true},{"name":"DSI-1","active":true}]"#;
const DSI1_GONE: &str = r#"[{"name":"DSI-2","active":true},{"name":"DSI-1","active":false}]"#;
/// The floor pane (node 11) fullscreen and tiled on DSI-1, as placed.
const PLACED: &str = "[con_id=11] move container to workspace current; [con_id=11] fullscreen disable; [con_id=11] move container to output DSI-1; [con_id=11] floating disable; [con_id=11] fullscreen enable";

/// True in the child, which runs the test body. The parent runs the child
/// with the Thor's display facts and requires that it passed.
fn in_child(test: &str) -> bool {
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("host::session_state::pane_reclaim::tests::{test}"),
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("KORRID_DISPLAYS", THOR)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("running 1 test"), "{stdout}");
    false
}

/// Sway after DSI-1 went: its workspace moved to DSI-2, and the floor pane
/// with it, no longer fullscreen. Velvet (the shell, PID 4100) stays.
fn floor_moved_off() -> String {
    serde_json::json!({"id": 1, "type": "root", "name": "root", "nodes": [
        {"id": 4, "type": "output", "name": "DSI-2", "nodes": [
            {"id": 5, "type": "workspace", "name": "korri:game:active", "nodes": [
                {"id": 10, "type": "con", "pid": 4100, "name": "Velvet", "fullscreen_mode": 1, "floating": "auto_off"}]},
            {"id": 7, "type": "workspace", "name": "1", "nodes": [
                {"id": 11, "type": "con", "pid": 4100, "name": "korri-pane:floor", "fullscreen_mode": 0, "floating": "auto_off"}]}]}]})
    .to_string()
}

/// Output events the test sends while the watch runs.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<VecDeque<CompositorEvent>>>);

impl CompositorEvents for Events {
    fn next(&mut self, wait: Duration) -> Result<Option<CompositorEvent>, String> {
        if let Some(event) = self.0.lock().unwrap().pop_front() {
            return Ok(Some(event));
        }
        std::thread::sleep(wait);
        Ok(None)
    }
}

#[derive(Debug, Default)]
struct Sway {
    outputs: Mutex<&'static str>,
    commands: Mutex<Vec<String>>,
    #[allow(clippy::type_complexity)]
    events: Mutex<Option<Arc<Mutex<VecDeque<CompositorEvent>>>>>,
}

impl CompositorControl for Sway {
    fn tree(&self) -> Result<String, String> {
        Ok(floor_moved_off())
    }
    fn outputs(&self) -> Result<String, String> {
        Ok((*self.outputs.lock().unwrap()).to_owned())
    }
    fn subscribe_events(&self) -> Result<Box<dyn CompositorEvents>, String> {
        let events = Events::default();
        *self.events.lock().unwrap() = Some(events.0.clone());
        Ok(Box::new(events))
    }
    fn focus(&self, _node_id: i64) -> Result<(), String> {
        Ok(())
    }
    fn command(&self, command: &str) -> Result<(), String> {
        self.commands.lock().unwrap().push(command.to_owned());
        Ok(())
    }
}

impl Sway {
    fn send(&self, event: CompositorEvent) {
        let events = self.events.lock().unwrap();
        events.as_ref().unwrap().lock().unwrap().push_back(event);
    }
    fn commands(&self) -> Vec<String> {
        self.commands.lock().unwrap().clone()
    }
}

/// The catalog placed Stage on DSI-2 and the floor pane on DSI-1, and the
/// watch runs. The caller sets `shutting_down` at its end.
fn catalog(root: &Path, outputs: &'static str) -> (HostSessionControl, Arc<Sway>) {
    let sway = Arc::new(Sway {
        outputs: Mutex::new(outputs),
        ..Sway::default()
    });
    let control = HostSessionControl::new(root, Arc::new(InMemoryLaunchUnitBackend::default()))
        .with_compositor(sway.clone())
        .with_shell(Arc::new(RecordingShellUnit::default()));
    control.record_catalog_placement(
        Some(korri_surface_treaty::SurfacePackagePanes {
            panes: vec!["stage".into(), "floor".into()],
            arrangement: "upper-above-lower".into(),
        }),
        FocusCandidate {
            node_id: 10,
            pid: 4100,
        },
        Vec::new(),
    );
    // Startup recovery: no launch was active.
    assert!(matches!(control.status(), HostSessionStatus::NoActive));
    control.spawn_first_frame_watch();
    (control, sway)
}

/// Waits past the quiet time, plus slack for a loaded test machine.
fn settle() {
    std::thread::sleep(OUTPUT_QUIET * 2 + Duration::from_millis(300));
}

#[test]
fn a_lower_pane_is_placed_fullscreen_again_when_its_output_returns() {
    if !in_child("a_lower_pane_is_placed_fullscreen_again_when_its_output_returns") {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (control, sway) = catalog(root.path(), DSI1_GONE);
    // DSI-1 went (sleep): the pane has nowhere to go and waits.
    sway.send(CompositorEvent::Output);
    settle();
    assert_eq!(sway.commands(), Vec::<String>::new());
    // DSI-1 is back (wake, or later than DSI-2 at boot).
    *sway.outputs.lock().unwrap() = DSI1_BACK;
    sway.send(CompositorEvent::Output);
    settle();
    control.shutting_down.store(true, Ordering::SeqCst);
    assert_eq!(sway.commands(), [PLACED]);
}

#[test]
fn a_burst_of_output_events_places_the_pane_once() {
    if !in_child("a_burst_of_output_events_places_the_pane_once") {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (control, sway) = catalog(root.path(), DSI1_BACK);
    // Power, mode and position of one wake arrive as separate events.
    for _ in 0..6 {
        sway.send(CompositorEvent::Output);
        std::thread::sleep(OUTPUT_QUIET / 8);
    }
    assert_eq!(sway.commands(), Vec::<String>::new(), "placed mid-burst");
    settle();
    control.shutting_down.store(true, Ordering::SeqCst);
    // The fake tree never changes, so each placement would show here.
    assert_eq!(sway.commands(), [PLACED]);
}

#[test]
fn output_events_during_a_game_place_nothing() {
    if !in_child("output_events_during_a_game_place_nothing") {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let (control, sway) = catalog(root.path(), DSI1_BACK);
    {
        let mut state = control.lock_state();
        *state = ActiveState::Running {
            launch_id: "launch-1".into(),
            game_id: None,
        };
        state.reconcile = false;
    }
    for _ in 0..3 {
        sway.send(CompositorEvent::Output);
    }
    settle();
    control.shutting_down.store(true, Ordering::SeqCst);
    assert_eq!(sway.commands(), Vec::<String>::new());
}
