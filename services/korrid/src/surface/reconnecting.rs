//! korri#670: after korrid restarts under a running game it reattaches to
//! it and puts it back in front of the restarted shell. Until it has, the
//! status's `reattaching` fact makes the surface's status "Reconnecting to
//! <game>…", with End, flagged `reconnecting` so a surface may wait a moment
//! before it shows it.

use std::sync::Arc;

use korri_surface_treaty::{SurfaceAction, SurfaceStatus, SurfaceTrue};

use super::launchables::{
    driver::Launchables,
    state::{entry_label, Entry, LaunchablesState, Loaded, Phase},
};

/// `RunAction` id that ends the session korrid is reattaching to.
pub const END_RECONNECTING: &str = "end-reconnecting";

/// The session korrid reattached to and has not yet put back in front.
pub fn entry(state: &LaunchablesState) -> Option<&Entry> {
    let LaunchablesState::Loaded(Loaded {
        phase: Phase::Ready,
        content,
    }) = state
    else {
        return None;
    };
    reattaching(&content.entries)
}

fn reattaching(entries: &[Entry]) -> Option<&Entry> {
    entries.iter().find(|entry| {
        entry
            .session()
            .is_some_and(|session| session.reattaching == Some(true))
    })
}

/// "Reconnecting to <game>…" while it waits. End stays reachable, as it is
/// for any live session; Back has nothing to back out of.
pub fn status(loaded: &Loaded) -> Option<SurfaceStatus> {
    let entry = reattaching(&loaded.content.entries)?;
    Some(SurfaceStatus::Busy {
        kicker: format!("Reconnecting to {}…", entry_label(entry)),
        detail: None,
        failure: None,
        progress: None,
        steps: None,
        actions: Some(vec![
            SurfaceAction::new(END_RECONNECTING, "End", true).destructive()
        ]),
        decline_action_id: None,
        game_id: Some(entry.key()),
        reconnecting: Some(SurfaceTrue),
    })
}

/// `RunAction`: End ends the session it names, as a live session's End.
pub(super) fn end(launchables: &Arc<Launchables>, action_id: &str) -> bool {
    if action_id != END_RECONNECTING {
        return false;
    }
    if let Some(entry) = entry(&launchables.state()) {
        launchables.end_session(entry.clone());
    }
    true
}

#[cfg(test)]
#[path = "reconnecting_tests.rs"]
mod tests;
