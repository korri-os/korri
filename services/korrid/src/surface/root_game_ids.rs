//! The surface's ids for this device's own games, and korrid's.
use super::*;

/// korrid ids of every game this device can launch itself, sorted.
pub(super) fn local_game_ids_of(state: &LaunchablesState) -> Vec<String> {
    let mut ids: Vec<String> = state
        .entries()
        .iter()
        .filter_map(|entry| match catalog_view(entry) {
            Entry::Game { game, .. } if game.source.is_local => Some(game.id.clone()),
            _ => None,
        })
        .collect();
    ids.sort();
    ids
}

/// Surface id -> korrid id for the badges: the local games, plus a running
/// local game whose card wraps its catalog entry. Actions keep using
/// `local_game_ids_by_surface_id`; a running card offers only its session's.
pub(super) fn decorated_game_ids_by_surface_id(
    state: &LaunchablesState,
) -> BTreeMap<String, String> {
    state
        .entries()
        .iter()
        .filter_map(|entry| match catalog_view(entry) {
            Entry::Game { game, .. } if game.source.is_local => {
                Some((entry.key(), game.id.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Surface id -> korrid id, for the games the download side can speak about.
pub(super) fn local_game_ids_by_surface_id(state: &LaunchablesState) -> BTreeMap<String, String> {
    state
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Game { game, .. } if game.source.is_local => {
                Some((entry.key(), game.id.clone()))
            }
            _ => None,
        })
        .collect()
}
