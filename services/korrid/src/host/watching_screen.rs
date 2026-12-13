//! The host's side of watching (ADR 0123): whether a game holds the main
//! display, the player's window (`session_state`'s `watching_window.rs`),
//! the shell's focus, and the idle hold.
use std::sync::Arc;

use futures::future::BoxFuture;

use super::{HostSessionControl, HostSessionStatus};
use crate::watching::screen::Screen;

struct HostScreen {
    control: HostSessionControl,
}

/// The screen of a device korrid hosts games on; none elsewhere.
pub(crate) fn screen(state: &crate::AppState) -> Option<Arc<dyn Screen>> {
    let crate::ServerMode::Host(host) = &state.mode else {
        return None;
    };
    let control = host.control().ok()?.clone();
    Some(Arc::new(HostScreen { control }))
}

impl Screen for HostScreen {
    fn game_holds(&self) -> BoxFuture<'static, bool> {
        let control = self.control.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                !matches!(
                    control.status(),
                    HostSessionStatus::NoActive
                        | HostSessionStatus::Completed { .. }
                        | HostSessionStatus::Failed { .. }
                )
            })
            .await
            .unwrap_or(true)
        })
    }

    fn show(&self) -> BoxFuture<'static, ()> {
        let control = self.control.clone();
        Box::pin(async move {
            let shown = tokio::task::spawn_blocking(move || control.show_watching()).await;
            if let Ok(Err(reason)) = shown {
                eprintln!("korrid: WatchingPlacementFailed {{ reason: {reason} }}");
            }
        })
    }

    fn hide(&self) {
        self.control.hide_watching();
    }

    fn one_display(&self) -> bool {
        super::display_placement::configured_displays()
            .is_ok_and(|displays| super::display_placement::companion_display(&displays).is_none())
    }

    fn shell(&self) -> BoxFuture<'static, ()> {
        let control = self.control.clone();
        Box::pin(async move {
            let given = tokio::task::spawn_blocking(move || control.watching_shell()).await;
            if let Ok(Err(reason)) = given {
                eprintln!("korrid: WatchingShellFocusFailed {{ reason: {reason} }}");
            }
        })
    }

    fn awake(&self, playing: bool) {
        crate::idle_power::hold_for_watching(playing);
    }
}
