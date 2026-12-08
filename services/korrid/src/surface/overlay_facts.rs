//! ADR 0110: the facts the gameplay overlay takes from the root, beside its
//! controls: the session's game, whether the overlay's window lies over the
//! game, and the still of the paused frame. A child of `root`, so it reads
//! the root's state without widening it.

use std::sync::Arc;

use korri_surface_treaty::SurfaceGameplayOverlayPresentation;

use super::{OverlayController, Root};
use crate::surface::model::game_from_entry;

/// Which presentation the surface shows: the catalog, or the gameplay
/// overlay of one exact launch (`main.tsx`'s switch).
pub(super) enum Presentation {
    Catalog {
        /// After Open Korri: only this launch's focus-failed phase reopens.
        retained_failure: Option<String>,
    },
    Overlay(Arc<OverlayController>),
}

impl Root {
    /// The seam for placement (ADR 0109, ADR 0110): after an overlay
    /// placement succeeds, `place` reports whether it left the overlay's
    /// window on the display that shows the game. Until one does, the
    /// overlay lies over the game.
    pub fn set_overlay_over_game(&self, over_game: bool) {
        let changed = self
            .displays
            .lock()
            .expect("displays poisoned")
            .placement
            .set_overlay_over_game(over_game);
        if changed {
            (self.notify)();
        }
    }

    /// Fill the overlay's facts for its exact launch. The game is the
    /// catalog's own card for the live session (its Continue card), built by
    /// the catalog's rules, so its media are the catalog's (ADR 0091).
    pub fn overlay_facts(&self, launch_id: &str, overlay: &mut SurfaceGameplayOverlayPresentation) {
        let state = self.launchables.state();
        let entries = state.entries();
        overlay.game = entries
            .iter()
            .find(|entry| entry.session().is_some_and(|s| s.launch_id == launch_id))
            .map(|entry| game_from_entry(entry, entries));
        overlay.over_game = self
            .displays
            .lock()
            .expect("displays poisoned")
            .placement
            .overlay_over_game();
        overlay.paused_frame = crate::paused_frame::frames().media(launch_id);
    }
}
