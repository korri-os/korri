//! Port of `surface-displays.ts` and SurfaceRoot's catalog restore: the
//! window placement for the package the shell shows, the watch on its
//! panes' windows, and the catalog's placement after a game. A child of
//! `root`, so it reads the root's displays without widening them.

use std::sync::Arc;

use super::super::launchables::state::{Entry, LaunchablesState, Loaded, Phase};
use super::Root;

/// How often korrid checks, without effects, whether a package's panes would
/// get other windows: a display under the main one appeared or went (ADR 0086).
const PANE_WINDOWS_CHECK: std::time::Duration = std::time::Duration::from_secs(1);

impl Root {
    /// The shell shows a package with these panes.
    pub fn show_package(
        self: &Arc<Self>,
        panes: Option<korri_surface_treaty::SurfacePackagePanes>,
    ) {
        let watch = panes.is_some();
        {
            let mut displays = self.displays.lock().expect("displays poisoned");
            if displays.scope.as_ref().and_then(Option::as_ref) != panes.as_ref() {
                displays.windows = None;
            }
            displays.scope = Some(panes);
            // The shell declares once its new window has mapped: a
            // placement from before, failed or in flight, was for the old one.
            displays.placement.redeclare();
        }
        self.place();
        if watch {
            self.watch_pane_windows();
        }
        (self.notify)();
    }

    /// `model.windows`: published only for a package that declared panes.
    pub fn windows(&self) -> Option<Vec<korri_surface_treaty::SurfaceWindow>> {
        self.displays
            .lock()
            .expect("displays poisoned")
            .windows
            .clone()
    }

    /// While a package with panes shows, check each `PANE_WINDOWS_CHECK`
    /// whether its panes would get other windows, and place it again when
    /// they would. The check has no effect; one watch runs at a time.
    pub(super) fn watch_pane_windows(self: &Arc<Self>) {
        {
            let mut displays = self.displays.lock().expect("displays poisoned");
            if displays.watching {
                return;
            }
            displays.watching = true;
        }
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(PANE_WINDOWS_CHECK).await;
                let Some(root) = weak.upgrade() else { return };
                let panes = {
                    let mut displays = root.displays.lock().expect("displays poisoned");
                    match displays.scope.clone().flatten() {
                        Some(panes) => panes,
                        None => {
                            displays.watching = false;
                            return;
                        }
                    }
                };
                // While the gameplay overlay shows, the panes share its window.
                if root.overlay().is_some() {
                    continue;
                }
                let outcome = root
                    .korrid
                    .surface_displays(Some(panes.clone()), false, None, true)
                    .await;
                let crate::host::display_placement::SurfaceDisplaysOutcome::Ok(
                    crate::host::display_placement::SurfaceDisplaysPlaced { windows, .. },
                ) = outcome
                else {
                    continue;
                };
                let changed = {
                    let mut displays = root.displays.lock().expect("displays poisoned");
                    let same_package =
                        displays.scope.as_ref().and_then(Option::as_ref) == Some(&panes);
                    let changed = same_package && displays.windows != windows;
                    if changed {
                        // What was placed was for the windows before.
                        displays.placement.redeclare();
                    }
                    changed
                };
                if changed {
                    root.place();
                }
            }
        });
    }

    /// Place the window for the current package and presentation. It counts
    /// as placed only once the effect succeeded; a failure is tried again on
    /// the next presentation change or window event, after its backoff.
    pub(in crate::surface) fn place(self: &Arc<Self>) {
        let overlay_launch = self.overlay().map(|overlay| overlay.launch_id().to_owned());
        let (key, attempt) = {
            let mut displays = self.displays.lock().expect("displays poisoned");
            let Some(scope) = displays.scope.clone() else {
                return;
            };
            let key = (scope, overlay_launch.is_some(), overlay_launch);
            match displays.placement.want(&key, std::time::Instant::now()) {
                super::super::placement::Next::Nothing => return,
                super::super::placement::Next::RetryAt(at) => {
                    let weak = Arc::downgrade(self);
                    tokio::spawn(async move {
                        tokio::time::sleep_until(at.into()).await;
                        if let Some(root) = weak.upgrade() {
                            root.place();
                        }
                    });
                    return;
                }
                super::super::placement::Next::Attempt(attempt) => (key, attempt),
            }
        };
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = this
                .korrid
                .surface_displays(key.0.clone(), key.1, key.2.clone(), false)
                .await;
            let (windows, over_game) = match outcome {
                // Only a package with panes gets windows published.
                crate::host::display_placement::SurfaceDisplaysOutcome::Ok(placed) => {
                    (placed.windows.filter(|_| key.0.is_some()), placed.over_game)
                }
                crate::host::display_placement::SurfaceDisplaysOutcome::Err(_) => {
                    this.displays
                        .lock()
                        .expect("displays poisoned")
                        .placement
                        .failed(attempt, std::time::Instant::now());
                    return;
                }
            };
            {
                let mut displays = this.displays.lock().expect("displays poisoned");
                if !displays.placement.succeeded(attempt) {
                    return;
                }
                let mut changed = displays.windows != windows;
                displays.windows = windows;
                // ADR 0109, ADR 0110: an overlay placement says if it lies over the game.
                if key.1 {
                    changed |= displays.placement.set_overlay_over_game(over_game);
                }
                drop(displays);
                if changed {
                    (this.notify)();
                }
            }
        });
    }

    /// The catalog stays mounted while a game owns the displays. Restore its
    /// placement only after authoritative absence, never on a failed read.
    pub(super) fn restore_catalog_displays(self: &Arc<Self>, state: &LaunchablesState) {
        let game_using = match state {
            LaunchablesState::Loading => false,
            LaunchablesState::Loaded(loaded) => {
                matches!(
                    loaded.phase,
                    Phase::Preparing { .. }
                        | Phase::Starting { .. }
                        | Phase::Launching { .. }
                        | Phase::Stopping { .. }
                ) || loaded.content.entries.iter().any(Entry::is_now_playing)
            }
        };
        let scope = {
            let mut displays = self.displays.lock().expect("displays poisoned");
            if game_using {
                displays.restore = true;
                return;
            }
            let healthy = matches!(state, LaunchablesState::Loaded(Loaded { phase: Phase::Ready, content }) if content.unavailable_session_status.is_none());
            if !(displays.restore && healthy) {
                return;
            }
            displays.restore = false;
            displays.scope.clone().flatten()
        };
        let korrid = self.korrid.clone();
        tokio::spawn(async move {
            korrid.surface_displays(scope, false, None, false).await;
        });
    }
}
