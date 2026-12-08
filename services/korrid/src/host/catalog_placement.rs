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
