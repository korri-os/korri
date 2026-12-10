//! The placed catalog's receipt for the window it placed, and the main
//! display's name. The lower pane windows take their output back in
//! pane_reclaim.rs.
use super::*;

impl HostSessionControl {
    /// The main display's output name, for the paused frame's capture (ADR 0110).
    pub(super) fn main_display_name(&self) -> Option<String> {
        let displays = self.placement_displays().ok()?;
        displays.into_iter().find(|d| d.main).map(|d| d.name)
    }

    /// ADR 0110: Leave holds the game's last frame for an overlay that lies
    /// over the game. An overlay on the companion display (ADR 0109) does not
    /// show it, so Leave skips the capture there: 0.1 to 0.3 s of every
    /// Leave on the Thor. Never fails Leave; no-op without KORRID_GRIM.
    pub(super) fn hold_paused_frame(&self, launch_id: &str) {
        let over_game = match self.placement_displays() {
            Ok(displays) => {
                let outputs = self.compositor.as_ref().and_then(|c| c.outputs().ok());
                super::super::display_placement::overlay_lies_over_game(
                    &displays,
                    outputs.as_deref(),
                )
            }
            Err(_) => true,
        };
        if over_game {
            crate::paused_frame::capture(launch_id, || self.main_display_name());
        } else {
            crate::paused_frame::frames().forget(launch_id);
        }
    }

    /// A catalog receipt holds only for the exact window it placed. A window
    /// the same process maps in its place is placed again.
    pub(super) fn cached_catalog_rectangles(
        &self,
        pids: &std::collections::BTreeSet<i32>,
    ) -> Option<Vec<super::super::display_placement::SurfaceDisplay>> {
        let placed = match self
            .placement_applied
            .lock()
            .expect("placement mutex poisoned")
            .as_ref()
        {
            Some(AppliedDisplayPlacement::Catalog {
                instance,
                rectangles,
                ..
            }) if pids.contains(&instance.pid) => (instance.clone(), rectangles.clone()),
            _ => return None,
        };
        (self.mapped_surface_window(pids).as_ref() == Some(&placed.0)).then_some(placed.1)
    }

    pub(super) fn invalidate_catalog_placement(&self) {
        let mut applied = self
            .placement_applied
            .lock()
            .expect("placement mutex poisoned");
        if matches!(*applied, Some(AppliedDisplayPlacement::Catalog { .. })) {
            *applied = None;
        }
    }

    pub(super) fn record_catalog_placement(
        &self,
        panes: Option<korri_surface_treaty::SurfacePackagePanes>,
        instance: super::super::compositor_focus::FocusCandidate,
        rectangles: Vec<super::super::display_placement::SurfaceDisplay>,
    ) {
        *self
            .placement_applied
            .lock()
            .expect("placement mutex poisoned") = Some(AppliedDisplayPlacement::Catalog {
            panes,
            instance,
            rectangles,
        });
    }
}
