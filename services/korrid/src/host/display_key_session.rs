//! The display key's effects on the session: the tap's swap of display roles
//! (ADR 0086, amended 2026-12-05) and the hold's companion display power.
//!
//! ADR 0086 (amended 2026-12-10): the companion display's power during play.
//! A game starts with the companion display lit only when the game uses it.
//! A hold on the device's display key turns it dark or lit, with its touch,
//! and korrid keeps that choice for the launch, so the overlay's close gives
//! the companion display back exactly as it was before the open.
use super::*;

/// The person's choice for one launch: lit (true) or dark (false).
pub(super) type CompanionChoice = Arc<Mutex<Option<(String, bool)>>>;

/// The outputs a game lights: the placement's own, with the companion
/// display lit or dark when the person chose so for this launch.
pub(super) fn lit_outputs(outputs: &mut Vec<String>, companion: Option<&str>, lit: Option<bool>) {
    let (Some(companion), Some(lit)) = (companion, lit) else {
        return;
    };
    outputs.retain(|output| output != companion);
    if lit {
        outputs.push(companion.into());
    }
}

/// Sway's own answer to "is this output lit now" (`get_outputs` `power`).
pub(super) fn output_lit(outputs: &str, name: &str) -> Option<bool> {
    #[derive(serde::Deserialize)]
    struct Output {
        name: String,
        #[serde(default)]
        active: bool,
        #[serde(default)]
        power: bool,
    }
    let outputs: Vec<Output> = serde_json::from_str(outputs).ok()?;
    let output = outputs.into_iter().find(|o| o.name == name)?;
    Some(output.active && output.power)
}

impl HostSessionControl {
    /// The outputs this game lights (`Placement::outputs`): the game's own
    /// placement, with the person's hold overriding the companion display's
    /// part for this launch only.
    pub(super) fn launch_placement(
        &self,
        launch_id: &str,
        displays: &[super::super::display_placement::Display],
    ) -> Result<super::super::display_placement::Placement, String> {
        let mut plan = self.game_placement(launch_id, displays)?;
        let companion = super::super::display_placement::companion_display(displays);
        let lit = self.companion_lit(launch_id);
        lit_outputs(&mut plan.outputs, companion.map(|d| d.name.as_str()), lit);
        Ok(plan)
    }

    pub(crate) fn swap_displays(&self) -> Result<(), String> {
        use super::super::display_placement::{
            configured_displays, watched_stack, DisplayOrder, SurfaceDisplaysRequest,
        };
        let mut state = self.lock_state_named("swap_displays");
        // The peer viewer has its own window lifecycle. Do not mistake a
        // locally idle session for permission to take focus from that viewer.
        if self.peer_selection.active() {
            return Ok(());
        }
        self.refresh_native_state_locked(&mut state);
        let displays = configured_displays()?;
        let Some(pair) = watched_stack(&displays) else {
            return Ok(());
        };
        let control = self.compositor.as_ref().ok_or("compositor unavailable")?;
        if !super::super::display_placement::both_active(&displays, pair, &control.outputs()?) {
            return Ok(());
        }
        let previous = self
            .placement_applied
            .lock()
            .expect("placement mutex poisoned")
            .clone();
        let present = |state: &mut SessionStateGuard<'_>| -> Result<(), String> {
            match &**state {
                ActiveState::NoActive
                | ActiveState::Completed { .. }
                | ActiveState::Failed { .. } => {
                    let panes = match &previous {
                        Some(AppliedDisplayPlacement::Catalog { panes, .. }) => panes.clone(),
                        _ => None,
                    };
                    self.surface_displays_locked(
                        state,
                        SurfaceDisplaysRequest {
                            panes,
                            overlay: false,
                            launch_id: None,
                            check: false,
                        },
                    )?;
                }
                ActiveState::Frozen { launch_id, .. } => {
                    self.place_overlay(launch_id, &mut TransitionTrace::default())?;
                }
                ActiveState::Running { launch_id, .. } => {
                    let pids = self.backend.window_pids(launch_id).map_err(|e| e.message)?;
                    self.ensure_display_placement(launch_id, true, &pids, &self.shell_pids()?)?;
                }
                _ => {}
            }
            Ok(())
        };
        if !matches!(
            &*state,
            ActiveState::NoActive
                | ActiveState::Completed { .. }
                | ActiveState::Failed { .. }
                | ActiveState::Frozen { .. }
                | ActiveState::Running { .. }
        ) {
            return Ok(());
        }
        let set_order = |order: DisplayOrder| {
            *self
                .display_order
                .lock()
                .expect("display order mutex poisoned") = order;
            *self
                .placement_applied
                .lock()
                .expect("placement mutex poisoned") = None;
        };
        let order = *self
            .display_order
            .lock()
            .expect("display order mutex poisoned");
        set_order(order.toggled());
        if let Err(error) = present(&mut state) {
            set_order(order);
            if let Err(rollback) = present(&mut state) {
                return Err(format!(
                    "{error}; restoring display order failed: {rollback}"
                ));
            }
            return Err(error);
        }
        Ok(())
    }

    /// The person's choice for this launch's companion display, if any.
    pub(super) fn companion_lit(&self, launch_id: &str) -> Option<bool> {
        self.companion_choice
            .lock()
            .expect("companion choice mutex poisoned")
            .as_ref()
            .filter(|(id, _)| id == launch_id)
            .map(|(_, lit)| *lit)
    }

    /// The hold on the display key: turn the companion display and its touch
    /// dark when lit, lit when dark. With no companion display, nothing.
    pub(crate) fn toggle_companion_power(&self) -> Result<(), String> {
        use super::super::display_placement::{apply, companion_display, power_commands};
        let mut state = self.lock_state_named("toggle_companion_power");
        self.refresh_native_state_locked(&mut state);
        let displays = self.placement_displays()?;
        let Some(companion) = companion_display(&displays).cloned() else {
            return Ok(());
        };
        let control = self.compositor.as_ref().ok_or("compositor unavailable")?;
        let lit = !output_lit(&control.outputs()?, &companion.name)
            .ok_or("compositor does not report the companion display")?;
        let commands = power_commands(
            std::slice::from_ref(&companion),
            &if lit {
                vec![companion.name.clone()]
            } else {
                Vec::new()
            },
        );
        apply(control.as_ref(), &commands)?;
        if let ActiveState::Running { launch_id, .. } | ActiveState::Frozen { launch_id, .. } =
            &*state
        {
            *self
                .companion_choice
                .lock()
                .expect("companion choice mutex poisoned") = Some((launch_id.clone(), lit));
        }
        let mut content = self
            .display_content
            .lock()
            .expect("display content mutex poisoned");
        lit_outputs(&mut content, Some(&companion.name), Some(lit));
        eprintln!(
            "korrid: CompanionPower {{ output: {}, lit: {lit} }}",
            companion.name
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_without_a_choice_lights_what_the_game_uses() {
        let mut single = vec!["DSI-2".to_string()];
        lit_outputs(&mut single, Some("DSI-1"), None);
        assert_eq!(single, ["DSI-2"]);
        let mut both = vec!["DSI-2".to_string(), "DSI-1".to_string()];
        lit_outputs(&mut both, Some("DSI-1"), None);
        assert_eq!(both, ["DSI-2", "DSI-1"]);
    }

    #[test]
    fn the_choice_lights_or_darkens_only_the_companion() {
        let mut single = vec!["DSI-2".to_string()];
        lit_outputs(&mut single, Some("DSI-1"), Some(true));
        assert_eq!(single, ["DSI-2", "DSI-1"]);
        let mut both = vec!["DSI-2".to_string(), "DSI-1".to_string()];
        lit_outputs(&mut both, Some("DSI-1"), Some(false));
        assert_eq!(both, ["DSI-2"]);
        // Lit twice stays one entry; no companion display changes nothing.
        lit_outputs(&mut both, Some("DSI-1"), Some(true));
        lit_outputs(&mut both, Some("DSI-1"), Some(true));
        assert_eq!(both, ["DSI-2", "DSI-1"]);
        lit_outputs(&mut both, None, Some(false));
        assert_eq!(both, ["DSI-2", "DSI-1"]);
    }

    #[test]
    fn sway_reports_power_per_output() {
        let outputs = r#"[{"name":"DSI-2","active":true,"power":true},
            {"name":"DSI-1","active":true,"power":false}]"#;
        assert_eq!(output_lit(outputs, "DSI-2"), Some(true));
        assert_eq!(output_lit(outputs, "DSI-1"), Some(false));
        assert_eq!(output_lit(outputs, "HDMI-A-1"), None);
    }
}
