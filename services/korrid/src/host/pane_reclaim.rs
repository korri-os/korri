//! ADR 0086: the catalog's lower pane windows take their output back after
//! the compositor moved them: after a window event, and after an output
//! event (a display woke, appeared late, or changed power or mode).
use super::*;

/// Sway sends several output events for one change: a wake, a late display
/// at boot, a power or mode change. The panes are placed once, when the
/// outputs have been quiet this long.
pub(super) const OUTPUT_QUIET: Duration = Duration::from_millis(400);

/// The trailing debounce of output events. Every event moves the due time;
/// the panes are placed once it passes.
#[derive(Debug, Default)]
pub(super) struct OutputSettle(Option<Instant>);

impl OutputSettle {
    pub(super) fn changed(&mut self, now: Instant) {
        self.0 = Some(now + OUTPUT_QUIET);
    }

    /// True once per burst, when the outputs have been quiet.
    pub(super) fn take_due(&mut self, now: Instant) -> bool {
        let due = self.0.is_some_and(|due| now >= due);
        if due {
            self.0 = None;
        }
        due
    }
}

impl HostSessionControl {
    /// After a window event, give the catalog's lower pane windows their
    /// output back when another window gave it up (it closed, or left
    /// fullscreen) or when Sway dropped the pane's fullscreen.
    pub(super) fn reclaim_after_window(&self, state: &ActiveState, event: &str) {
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
        self.reclaim_lower_panes(state, &change);
    }

    /// After a burst of output events: when the lower output is active
    /// again, its pane windows are placed on it fullscreen. Sway moved them
    /// off while the output was gone.
    pub(super) fn reclaim_after_outputs(&self) {
        let state = self.lock_state_named("pane_reclaim");
        self.reclaim_lower_panes(&state, "output");
    }

    /// Only the placed catalog's panes, only while no launch holds the
    /// displays, and only while the lower output is active.
    fn reclaim_lower_panes(&self, state: &ActiveState, after: &str) {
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
                eprintln!("<6>korrid: PaneReclaimed {{ output: {output}, after: {after} }}")
            }
            Ok(None) => (),
            Err(reason) => eprintln!("korrid: PaneReclaimFailed {{ reason: {reason} }}"),
        }
    }
}

#[cfg(test)]
#[path = "pane_reclaim_tests.rs"]
mod tests;
