use korri_surface_treaty::SurfaceStatus;
use serde_json::json;

use super::{entry, END_RECONNECTING};
use crate::surface::{
    launchables::state::{Content, Entry, LaunchablesState},
    model::status_from,
};

fn ready(entries: Vec<Entry>) -> LaunchablesState {
    LaunchablesState::recover_startup(
        Content {
            entries,
            ..Content::default()
        },
        None,
        &[],
    )
}

fn local_game() -> Entry {
    Entry::LocalGame {
        game: serde_json::from_value(
            json!({ "id": "wl4", "title": "Wario Land 4", "system": "GBA" }),
        )
        .unwrap(),
        alternatives: Vec::new(),
    }
}

/// korri#670: after korrid restarts under a running game, the session
/// korrid has not yet put back in front is "Reconnecting to <game>…",
/// with End, flagged so a surface may wait before it shows it. Once
/// korrid has, the status reads as any live session's.
#[test]
fn a_reattaching_session_reconnects_with_end_reachable() {
    let playing = |reattaching: Option<bool>| Entry::NowPlaying {
        session: serde_json::from_value(json!({ "launchId": "L1", "gameId": "gba/wario",
            "title": "Wario Land 4", "phase": "running", "reattaching": reattaching }))
        .unwrap(),
        local_catalog_game: None,
        catalog_entry: None,
    };
    let reconnecting = ready(vec![playing(Some(true)), local_game()]);
    assert_eq!(
        serde_json::to_value(status_from(&reconnecting)).unwrap(),
        json!({ "_tag": "Busy", "kicker": "Reconnecting to Wario Land 4…",
            "actions": [{ "id": END_RECONNECTING, "label": "End", "enabled": true, "destructive": true }],
            "gameId": "now-playing:L1", "reconnecting": true })
    );
    assert_eq!(
        entry(&reconnecting).map(Entry::key).as_deref(),
        Some("now-playing:L1")
    );
    for back in [None, Some(false)] {
        let placed = ready(vec![playing(back), local_game()]);
        assert_eq!(status_from(&placed), SurfaceStatus::Browsing);
        assert!(entry(&placed).is_none());
    }
    // Ending it leaves the reconnection: the stop is under way.
    let ending = reconnecting.begin_stopping(&playing(Some(true)));
    assert!(matches!(
        status_from(&ending),
        SurfaceStatus::Busy {
            reconnecting: None,
            ..
        }
    ));
    assert!(entry(&ending).is_none());
}
