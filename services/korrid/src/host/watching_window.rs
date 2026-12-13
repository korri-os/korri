//! ADR 0123, point 3: a movie takes the screen as a game does. The watching
//! player's window is found by its unit's PIDs, through the same first-frame
//! events a game's is, and made full screen on the main display. With a
//! companion display the shell's window there keeps focus and the shell is
//! never frozen; on one display the movie takes focus, and Home gives it
//! back to the shell.
use super::*;
use std::sync::atomic::AtomicBool;

/// Watching wants its player's window on the screen.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Where systemd puts a transient system service's control group.
const SYSTEM_SLICE: &str = "/sys/fs/cgroup/system.slice";

fn player_pids() -> std::collections::BTreeSet<i32> {
    super::super::super::systemd_unit::read_unit_pids(
        std::path::Path::new(SYSTEM_SLICE),
        crate::watching::device::UNIT.unit,
    )
    .unwrap_or_default()
}

/// The commands that make window `node` full screen on `main`, focused or
/// not.
pub(super) fn placement(node: i64, main: Option<&str>, focus: bool) -> String {
    let mut commands = vec![
        format!("[con_id={node}] move container to workspace current"),
        format!("[con_id={node}] fullscreen disable"),
        format!("[con_id={node}] floating disable"),
    ];
    if let Some(main) = main {
        commands.push(format!("[con_id={node}] move container to output {main}"));
    }
    commands.push(format!("[con_id={node}] fullscreen enable"));
    commands.push(format!("[con_id={node}] opacity 1"));
    if focus {
        commands.push(format!("[con_id={node}] focus"));
    }
    commands.join("; ")
}

impl HostSessionControl {
    /// First-frame hook: a new window of the watching player fills the main
    /// display. True when the event was one.
    pub(crate) fn watching_window(&self, event: &str) -> bool {
        if !SHOWN.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        let pids = player_pids();
        if pids.is_empty() {
            return false;
        }
        let Ok(shell) = self.shell_pids() else {
            return false;
        };
        match super::super::super::compositor_focus::first_frame_window(event, &pids, &shell) {
            Ok(Some(window)) => {
                if let Err(reason) = self.place_watching(window.node_id) {
                    eprintln!("korrid: WatchingPlacementFailed {{ reason: {reason} }}");
                }
                true
            }
            _ => false,
        }
    }

    /// Watching starts or resumes: its window, when it has one, takes the
    /// main display now; a window that maps later is placed as it maps.
    pub(crate) fn show_watching(&self) -> Result<(), String> {
        SHOWN.store(true, std::sync::atomic::Ordering::SeqCst);
        let compositor = self.compositor.as_ref().ok_or("compositor unavailable")?;
        let pids = player_pids();
        let holds = super::super::super::compositor_focus::window_holds(&compositor.tree()?)?;
        if let Some(window) = holds.iter().find(|hold| pids.contains(&hold.pid)) {
            self.place_watching(window.node_id)?;
        }
        Ok(())
    }

    /// Watching ended: no window of the player is placed any more.
    pub(crate) fn hide_watching(&self) {
        SHOWN.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Home on one display: the shell covers the paused movie and takes
    /// focus.
    pub(crate) fn watching_shell(&self) -> Result<(), String> {
        let compositor = self.compositor.as_ref().ok_or("compositor unavailable")?;
        super::super::super::compositor_focus::present_shell_window(
            compositor.as_ref(),
            &self.shell_pids()?,
        )
        .map(|_| ())
    }

    fn place_watching(&self, node: i64) -> Result<(), String> {
        use super::super::super::display_placement::companion_display;
        let compositor = self.compositor.as_ref().ok_or("compositor unavailable")?;
        let displays = self.placement_displays()?;
        let main = displays.iter().find(|d| d.main).map(|d| d.name.as_str());
        let companion = companion_display(&displays).map(|d| d.name.clone());
        compositor.command(&placement(node, main, companion.is_none()))?;
        // The shell's window on the companion display keeps focus.
        if let Some(companion) = companion {
            let shell = self.shell_pids()?;
            let holds = super::super::super::compositor_focus::window_holds(&compositor.tree()?)?;
            if let Some(window) = holds.iter().find(|hold| {
                shell.contains(&hold.pid) && hold.output.as_deref() == Some(&companion)
            }) {
                compositor.focus(window.node_id)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_movie_fills_the_main_display_and_takes_focus_only_on_one_display() {
        let one = super::placement(7, Some("DSI-1"), true);
        assert!(
            one.contains("[con_id=7] move container to output DSI-1"),
            "{one}"
        );
        assert!(one.ends_with("[con_id=7] focus"), "{one}");
        let two = super::placement(7, Some("DSI-1"), false);
        assert!(two.contains("[con_id=7] fullscreen enable"), "{two}");
        assert!(!two.contains("focus"), "{two}");
    }
}
