use serde_json::json;

use super::{decorated_game_ids_by_surface_id, local_game_ids_by_surface_id};
use crate::{
    surface::launchables::state::LaunchablesState, CatalogSnapshotOutcome, SessionStatusOutcome,
};

#[test]
fn a_running_local_game_keeps_its_badges_but_not_its_catalog_actions() {
    let catalog: CatalogSnapshotOutcome = serde_json::from_value(json!({ "_tag": "Ok", "payload": { "games": [
        { "id": "local", "title": "Local", "source": { "label": "this", "isLocal": true }, "host": "this", "supportsRunnerSelection": false },
    ] } }))
    .unwrap();
    let before = LaunchablesState::from_sources(&catalog, None, None, &[], None);
    let key = before.entries()[0].key();
    let active: SessionStatusOutcome = serde_json::from_value(
        json!({ "_tag": "Ok", "payload": { "active": { "launchId": "l1", "gameId": "local" } } }),
    )
    .unwrap();
    let running = before.with_session_status(&active);
    assert!(running.entries()[0].is_now_playing());
    assert_eq!(
        decorated_game_ids_by_surface_id(&running)
            .get(&key)
            .map(String::as_str),
        Some("local")
    );
    // Catalog actions (launch settings, save history) stay off the running card.
    assert!(!local_game_ids_by_surface_id(&running).contains_key(&key));
}
