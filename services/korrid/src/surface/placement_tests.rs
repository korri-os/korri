//! The surface window counts as placed only after korrid placed it.
use super::acquisition_gate::{push, scripted};
use super::*;
use crate::surface::{placement::backoff, root::Root};

const DISPLAYS: &str = "app.surface.displays";

fn placed(id: &str) -> Value {
    json!({ "_tag": "Ok", "payload": { "windows": [{ "panes": [id] }], "overGame": false } })
}
fn no_window() -> Value {
    json!({ "_tag": "Err", "payload": { "code": "SurfacePlacementFailed", "message": "no unique shell window" } })
}
fn shown(root: &Root) -> Option<Vec<String>> {
    root.windows().map(|windows| {
        windows
            .into_iter()
            .flat_map(|window| window.panes)
            .collect()
    })
}
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
}

#[tokio::test]
async fn a_failed_placement_is_retried_after_its_backoff() {
    let (korrid, script) = scripted();
    push(&script, DISPLAYS, no_window());
    push(&script, DISPLAYS, placed("DSI-1"));
    let root = Root::new(korrid, Arc::new(|| {}), Arc::default());
    root.show_package(Some(super::stage_and_floor()));
    settle().await;
    assert_eq!(shown(&root), None);
    // The next presentation change or window event comes inside the
    // backoff: korrid asks again once it has passed, not at once.
    root.place();
    settle().await;
    assert_eq!(
        script
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|(tag, _)| tag == DISPLAYS)
            .count(),
        1
    );
    tokio::time::sleep(backoff(1)).await;
    settle().await;
    assert_eq!(
        script
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|(tag, _)| tag == DISPLAYS)
            .count(),
        2
    );
    assert_eq!(shown(&root), Some(vec!["DSI-1".to_owned()]));
    // Placed: later events place nothing more.
    root.place();
    settle().await;
    assert_eq!(
        script
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|(tag, _)| tag == DISPLAYS)
            .count(),
        2
    );
}

#[tokio::test]
async fn a_redeclaration_after_a_failed_switch_applies_its_displays() {
    let (korrid, script) = scripted();
    // The switch's placement fails: the new window is not mapped yet.
    push(&script, DISPLAYS, no_window());
    push(&script, DISPLAYS, placed("DSI-2"));
    let root = Root::new(korrid, Arc::new(|| {}), Arc::default());
    root.show_package(Some(super::stage_and_floor()));
    settle().await;
    assert_eq!(shown(&root), None);
    // The shell declares again once its window has mapped: placed at
    // once, inside the failure's backoff.
    root.show_package(Some(super::stage_and_floor()));
    settle().await;
    let calls: Vec<Value> = script
        .lock()
        .unwrap()
        .calls
        .iter()
        .filter(|(tag, _)| tag == DISPLAYS)
        .map(|(_, payload)| payload.clone())
        .collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["panes"]["panes"], json!(["stage", "floor"]));
    assert_eq!(shown(&root), Some(vec!["DSI-2".to_owned()]));
}

/// ADR 0086: a display that appears under the main one, or goes, gives
/// the panes other windows. korrid notices it with an effect-free check
/// each second and places the surface again; the checks place nothing.
#[tokio::test(start_paused = true)]
async fn a_display_under_the_main_one_places_the_panes_again() {
    let (korrid, script) = scripted();
    let one = json!({ "_tag": "Ok", "payload": { "windows": [{ "panes": ["stage", "floor"] }], "overGame": false } });
    let two = json!({ "_tag": "Ok", "payload": { "windows": [{ "panes": ["stage"] }, { "panes": ["floor"] }], "overGame": false } });
    push(&script, DISPLAYS, one.clone());
    push(&script, DISPLAYS, one.clone());
    push(&script, DISPLAYS, two.clone());
    let root = Root::new(korrid, Arc::new(|| {}), Arc::default());
    root.show_package(Some(super::stage_and_floor()));
    settle().await;
    let count = |root: &Root| root.windows().map(|windows| windows.len());
    assert_eq!(count(&root), Some(1));
    // The first check finds the same windows: nothing more.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    settle().await;
    assert_eq!(count(&root), Some(1));
    // The next finds a display under the main one: placed again.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    settle().await;
    assert_eq!(count(&root), Some(2));
    let calls: Vec<Value> = script
        .lock()
        .unwrap()
        .calls
        .iter()
        .filter(|(tag, _)| tag == DISPLAYS)
        .map(|(_, payload)| payload.clone())
        .collect();
    let checks: Vec<bool> = calls
        .iter()
        .map(|call| call["check"] == json!(true))
        .collect();
    assert_eq!(&checks[..4], &[false, true, true, false], "{calls:?}");
    // A package without panes stops the watch.
    root.show_package(None);
    settle().await;
    let before = script.lock().unwrap().calls.len();
    tokio::time::sleep(Duration::from_secs(3)).await;
    settle().await;
    let checks_after = script.lock().unwrap().calls[before..]
        .iter()
        .filter(|(tag, payload)| tag == DISPLAYS && payload["check"] == json!(true))
        .count();
    assert!(checks_after <= 1, "{checks_after}");
    assert_eq!(root.windows(), None);
}

#[tokio::test]
async fn a_placement_answered_after_a_redeclaration_counts_for_nothing() {
    let (korrid, script) = scripted();
    script
        .lock()
        .unwrap()
        .delays
        .insert(DISPLAYS.into(), Duration::from_millis(30));
    push(&script, DISPLAYS, placed("old-window"));
    push(&script, DISPLAYS, placed("new-window"));
    let root = Root::new(korrid, Arc::new(|| {}), Arc::default());
    root.show_package(Some(super::stage_and_floor()));
    tokio::task::yield_now().await;
    root.show_package(Some(super::stage_and_floor()));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(shown(&root), Some(vec!["new-window".to_owned()]));
}
