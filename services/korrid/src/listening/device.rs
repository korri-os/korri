//! The device's one session (ADR 0106), wired to the production source,
//! player host and mixer. The first caller starts it; later callers share
//! it, so several surface hubs see one listening.

use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};

use super::{
    pipewire::PipewireMixer,
    plugin_source::{PluginSource, Registry},
    report::MonotonicClock,
    session::{Deps, Session},
    systemd_player::SystemdPlayer,
};

static DEVICE: OnceLock<Session> = OnceLock::new();

/// The device's session for korrid's state: plugins as acquisition reads
/// them, and the device name as stream play reads it.
pub(crate) fn for_state(state: &crate::AppState) -> Session {
    let (plugins, named) = (state.clone(), state.clone());
    session(
        state.private_state_root().to_path_buf(),
        Arc::new(move || {
            plugins
                .acquisition_context()
                .ok()
                .map(|(_, registry)| registry)
        }),
        Arc::new(move || {
            crate::stream_play::registration::caller_label(&named).unwrap_or_default()
        }),
    )
}

/// How often the session's clock is read for a periodic report.
const TICK: Duration = Duration::from_secs(5);

/// The device's session. `state_dir` holds the Kept record; `device_name`
/// names this device in reports.
pub fn session(
    state_dir: PathBuf,
    registry: Registry,
    device_name: Arc<dyn Fn() -> String + Send + Sync>,
) -> Session {
    DEVICE
        .get_or_init(|| {
            // korrid's runtime directory (systemd's RuntimeDirectory), else
            // its state directory: a folder only korrid can enter.
            let socket_dir = std::env::var_os("RUNTIME_DIRECTORY")
                .map(PathBuf::from)
                .unwrap_or_else(|| state_dir.clone())
                .join("listening");
            let session = Session::spawn(Deps {
                source: Arc::new(PluginSource::new(
                    registry.clone(),
                    crate::plugin_secrets::PluginSecrets::new(&state_dir),
                )),
                player: Arc::new(SystemdPlayer::for_current_process(registry, socket_dir)),
                mixer: Arc::new(PipewireMixer::for_current_process()),
                clock: Arc::new(MonotonicClock::default()),
                device_name,
                state_dir,
            });
            let ticking = session.clone();
            tokio::spawn(async move {
                let mut every = tokio::time::interval(TICK);
                loop {
                    every.tick().await;
                    ticking.tick();
                }
            });
            session
        })
        .clone()
}
