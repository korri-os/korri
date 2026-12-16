//! The screen-off fact of a nested host (ADR 0126). korrid's watcher
//! (`crate::screen_lock`) sets it; this module holds it and answers which
//! live launch a screen-off freeze may reach.
use super::*;

/// The parent session's screen is locked or dark. Process-local: a korrid
/// restart reads it again from logind and the displays.
#[derive(Clone, Default)]
pub(crate) struct ScreenOff(Arc<std::sync::atomic::AtomicBool>);

impl HostRuntime {
    pub(crate) fn screen_off(&self) -> bool {
        self.screen_off.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn set_screen_off(&self, off: bool) {
        self.screen_off
            .0
            .store(off, std::sync::atomic::Ordering::SeqCst);
    }

    /// Other people play this exact launch on this device: it is streamed to
    /// a peer or holds netplay. A screen-off freeze never reaches it. An
    /// unreadable journal counts as played by others, so the freeze stays off.
    pub(crate) async fn played_by_others(&self, launch_id: &str) -> bool {
        let runtime = self.clone();
        let launch_id = launch_id.to_owned();
        tokio::task::spawn_blocking(move || {
            runtime
                .control()
                .ok()
                .map(|control| control.played_by_others(&launch_id))
                .unwrap_or(Ok(false))
        })
        .await
        .map_or(true, |read| read.unwrap_or(true))
    }
}

impl HostSessionControl {
    fn played_by_others(&self, launch_id: &str) -> Result<bool, String> {
        Ok(super::identity::read_active(&self.identity_root)?
            .is_some_and(|active| active.launch_id() == launch_id && active.played_by_others()))
    }
}
