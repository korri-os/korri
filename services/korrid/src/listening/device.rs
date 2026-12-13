//! The device's one session (ADR 0106), wired to the production source,
//! player host and mixer. The first caller starts it; later callers share
//! it, so several surface hubs see one listening.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::media::pipewire::PipewireMixer;

use super::{
    plugin_source::{PluginSource, Registry},
    report::MonotonicClock,
    session::{Deps, Session},
    systemd_player::SystemdPlayer,
};

/// Shared by the local CLI, LAN and surface routers for this device.
#[derive(Default)]
pub(crate) struct Device(Mutex<Option<Session>>);
impl Device {
    pub(super) fn get_or_start(&self, start: impl FnOnce() -> Session) -> Session {
        self.0
            .lock()
            .expect("listening device poisoned")
            .get_or_insert_with(start)
            .clone()
    }
    pub(crate) fn after_rpc(&self, response: &crate::RpcResponse) {
        use crate::{LibraryFoldersSnapshotOutcome, PluginChangeOutcome, RpcResponse::*};
        if matches!(
            response,
            LibraryFoldersRescan(LibraryFoldersSnapshotOutcome::Ok(_))
                | PluginInstall(PluginChangeOutcome::Ok(_))
                | PluginArchiveInstall(PluginChangeOutcome::Ok(_))
                | PluginUpdate(PluginChangeOutcome::Ok(_))
                | PluginSetEnabled(PluginChangeOutcome::Ok(_))
        ) {
            if let Some(session) = self.0.lock().expect("listening device poisoned").as_ref() {
                session.registry_changed();
            }
        }
    }
}

/// The device's session for korrid's state: plugins as acquisition reads
/// them, and the device name as stream play reads it.
pub(crate) fn for_state(state: &crate::AppState) -> Session {
    let (plugins, named) = (state.clone(), state.clone());
    state.listening.get_or_start(|| {
        start(
            state.private_state_root().to_path_buf(),
            Arc::new(move || {
                plugins
                    .acquisition_context()
                    .ok()
                    .map(|(_, registry)| registry)
            }),
            plugin_settings(state),
            Arc::new(move || {
                crate::stream_play::registration::caller_label(&named).unwrap_or_default()
            }),
        )
    })
}

/// A plugin's device-place settings (ADR 0123), read from korrid's config
/// root when a handler runs.
pub(crate) fn plugin_settings(state: &crate::AppState) -> crate::media::turns::PluginSettings {
    let state = state.clone();
    Arc::new(move |plugin_id| {
        let root = match &state.mode {
            crate::ServerMode::Host(host) => host.route_root().ok(),
            crate::ServerMode::Brain(brain) => Some(brain.local_storage_root.as_path()),
        };
        root.map_or_else(
            || serde_json::json!({}),
            |root| crate::launch_settings::sources::device_values(root, plugin_id),
        )
    })
}

/// How often the session's clock is read for a periodic report.
const TICK: Duration = Duration::from_secs(5);

/// The device's session. `state_dir` holds the Kept record; `device_name`
/// names this device in reports.
fn start(
    state_dir: PathBuf,
    registry: Registry,
    settings: crate::media::turns::PluginSettings,
    device_name: Arc<dyn Fn() -> String + Send + Sync>,
) -> Session {
    // korrid's runtime directory (systemd's RuntimeDirectory), else
    // its state directory: a folder only korrid can enter.
    let socket_dir = std::env::var_os("RUNTIME_DIRECTORY")
        .map(PathBuf::from)
        .unwrap_or_else(|| state_dir.clone())
        .join("listening");
    let session = Session::spawn(Deps {
        source: Arc::new(PluginSource::new(
            registry.clone(),
            crate::plugin_secrets::AdminCredentials::from_env(),
            settings,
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
}
