//! The placed catalog: its receipt for the window it placed, and (ADR 0086)
//! its lower pane windows taking their output back after a window event.
use super::*;

impl HostSessionControl {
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

    /// ADR 0086: after a window event, give the catalog's lower pane windows
    /// their output back when another window gave it up (it closed, or left
    /// fullscreen) or when Sway dropped the pane's fullscreen. Only the
    /// placed catalog's panes, only while no launch holds the displays.
    pub(super) fn reclaim_lower_panes(&self, state: &ActiveState, event: &str) {
        #[derive(serde::Deserialize)]
        struct Event {
            change: String,
        }
        // A new window has no title yet, and focus changes no placement.
        let Ok(Event { change }) = serde_json::from_str::<Event>(event) else {
            return;
        };
        if matches!(change.as_str(), "new" | "focus" | "mark" | "urgent") {
            return;
        }
        if !matches!(
            state,
            ActiveState::NoActive | ActiveState::Completed { .. } | ActiveState::Failed { .. }
        ) || self.peer_selection.active()
        {
            return;
        }
        let panes = match self
            .placement_applied
            .lock()
            .expect("placement mutex poisoned")
            .as_ref()
        {
            Some(AppliedDisplayPlacement::Catalog {
                panes: Some(panes), ..
            }) => panes.clone(),
            _ => return,
        };
        let Some(control) = self.compositor.as_ref() else {
            return;
        };
        let result = (|| {
            let displays = self.placement_displays()?;
            let Some(lower) =
                super::super::display_placement::lower_output(&displays, &control.outputs()?)
            else {
                return Ok(None);
            };
            let commands = super::super::display_placement::lower_pane_reclaim_commands(
                &control.tree()?,
                &self.shell_pids()?,
                &panes,
                &lower,
            )?;
            if commands.is_empty() {
                return Ok(None);
            }
            control.command(&commands.join("; "))?;
            Ok::<_, String>(Some(lower))
        })();
        match result {
            Ok(Some(output)) => {
                eprintln!("<6>korrid: PaneReclaimed {{ output: {output}, after: {change} }}")
            }
            Ok(None) => (),
            Err(reason) => eprintln!("korrid: PaneReclaimFailed {{ reason: {reason} }}"),
        }
    }
}
