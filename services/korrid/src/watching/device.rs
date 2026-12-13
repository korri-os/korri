//! The device's one watching session (ADR 0123), wired to the production
//! source, player unit, mixer, screen and listening. The first caller starts
//! it; later callers share it.

use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};

use futures::future::BoxFuture;

use super::{
    pictures,
    plugin_source::PluginSource,
    screen::{Listening, Screen},
    session::{Deps, Session},
};
use crate::media::{
    pipewire,
    player_unit::{SystemdPlayer, UnitKind},
    report::MonotonicClock,
};

/// Watching's player unit (ADR 0123, point 3): the first video player, with
/// Xwayland's `X0`, the render node and the decoder devices, and the
/// runtime user's PipeWire socket for the media level.
pub const UNIT: UnitKind = UnitKind {
    unit: "korri-watching-player.service",
    runtime: "korri-watching-player",
    player: crate::plugin::PluginRegistry::watching_player,
    reach: |_| {
        [
            "--property=DevicePolicy=closed",
            "--property=DeviceAllow=char-drm rw",
            "--property=DeviceAllow=char-video4linux rw",
            "--property=DeviceAllow=char-dma_heap rw",
            "--property=BindReadOnlyPaths=/tmp/.X11-unix/X0",
            "--setenv=DISPLAY=:0",
        ]
        .map(str::to_owned)
        .to_vec()
    },
};

/// How often the session's clock is read for a periodic report.
const TICK: Duration = Duration::from_secs(5);
/// How long a starting game waits for watching to stop.
const STOP_WITHIN: Duration = Duration::from_secs(5);

static DEVICE: OnceLock<Session> = OnceLock::new();

/// The device's session, when it runs.
pub(crate) fn current() -> Option<Session> {
    DEVICE.get().cloned()
}

/// A game starts: watching stops first and reports its position. Blocking.
pub(crate) fn before_game() {
    if let Some(session) = current() {
        session.game_starting(STOP_WITHIN);
    }
}

/// A plugin was installed, updated or switched: read the sources again.
pub(crate) fn after_rpc(response: &crate::RpcResponse) {
    use crate::{LibraryFoldersSnapshotOutcome, PluginChangeOutcome, RpcResponse::*};
    if matches!(
        response,
        LibraryFoldersRescan(LibraryFoldersSnapshotOutcome::Ok(_))
            | PluginInstall(PluginChangeOutcome::Ok(_))
            | PluginArchiveInstall(PluginChangeOutcome::Ok(_))
            | PluginUpdate(PluginChangeOutcome::Ok(_))
            | PluginSetEnabled(PluginChangeOutcome::Ok(_))
    ) {
        if let Some(session) = current() {
            session.registry_changed();
        }
    }
}

/// `app.watching.leave` (ADR 0123): Home with no game. Its payload is
/// empty, as `app.displays.swap`'s is.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct WatchingLeaveRequest {}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum WatchingLeaveOutcome {
    Ok(WatchingLeft),
    Err(crate::RpcFailure),
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchingLeft {
    /// Watching paused and gave the shell the screen. False when it holds
    /// no screen to give: nothing plays, or the device has a companion
    /// display.
    pub paused: bool,
}

/// Home with no game: on one display, watching pauses and the shell takes
/// focus; otherwise nothing changes.
pub(crate) async fn leave() -> crate::RpcResponse {
    let paused = match current() {
        Some(session) => session.leave().await,
        None => false,
    };
    crate::RpcResponse::WatchingLeave(WatchingLeaveOutcome::Ok(WatchingLeft { paused }))
}

/// Listening as watching meets it.
struct DeviceListening(crate::listening::session::Session);

impl Listening for DeviceListening {
    fn pause(&self) {
        self.0.perform(crate::listening::session::Request::Pause);
    }
    fn media_level(&self) -> f64 {
        self.0.snapshot().levels.media
    }
}

/// A device without a local screen korrid places windows on.
struct NoScreen;

impl Screen for NoScreen {
    fn game_holds(&self) -> BoxFuture<'static, bool> {
        Box::pin(async { false })
    }
    fn show(&self) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
    fn hide(&self) {}
    fn one_display(&self) -> bool {
        false
    }
    fn shell(&self) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
    fn awake(&self, playing: bool) {
        crate::idle_power::hold_for_watching(playing);
    }
}

/// The device's session for korrid's state: plugins and their settings as
/// listening reads them, the host's screen, and listening itself.
pub(crate) fn for_state(
    state: &crate::AppState,
    screen: Option<Arc<dyn Screen>>,
    listening: crate::listening::session::Session,
) -> Session {
    DEVICE
        .get_or_init(|| {
            let (plugins, named) = (state.clone(), state.clone());
            let registry: crate::media::turns::Registry = Arc::new(move || {
                plugins
                    .acquisition_context()
                    .ok()
                    .map(|(_, registry)| registry)
            });
            let socket_dir = std::env::var_os("RUNTIME_DIRECTORY")
                .map(PathBuf::from)
                .unwrap_or_else(|| state.private_state_root().to_path_buf())
                .join("watching");
            let levels = listening.changes();
            let session = Session::spawn(Deps {
                source: Arc::new(PluginSource::new(
                    registry.clone(),
                    crate::plugin_secrets::AdminCredentials::from_env(),
                    crate::listening::device::plugin_settings(state),
                )),
                player: Arc::new(SystemdPlayer::for_current_process(
                    UNIT,
                    registry.clone(),
                    socket_dir,
                    crate::host::configured_runtime_identity(),
                )),
                mixer: Arc::new(pipewire::device(crate::host::configured_runtime_identity)),
                clock: Arc::new(MonotonicClock::default()),
                device_name: Arc::new(move || {
                    crate::stream_play::registration::caller_label(&named).unwrap_or_default()
                }),
                screen: screen.unwrap_or_else(|| Arc::new(NoScreen)),
                listening: Arc::new(DeviceListening(listening)),
                pictures: pictures::store(),
                fetch: pictures::fetch(registry),
            });
            follow(session.clone(), levels);
            session
        })
        .clone()
}

/// The clock ticks, and listening's media level reaches the player.
fn follow(
    session: Session,
    mut levels: tokio::sync::watch::Receiver<crate::listening::snapshot::Snapshot>,
) {
    let ticking = session.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(TICK);
        loop {
            every.tick().await;
            ticking.tick();
        }
    });
    tokio::spawn(async move {
        let mut level = levels.borrow().levels.media;
        while levels.changed().await.is_ok() {
            let media = levels.borrow().levels.media;
            if media != level {
                level = media;
                session.level(media);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// inputd's request and the answer it reads (services/inputd,
    /// `leave_watching`).
    #[tokio::test]
    async fn app_watching_leave_is_inputds_wire() {
        let request: crate::RpcRequest =
            serde_json::from_str(r#"{"_tag":"app.watching.leave","payload":{}}"#).unwrap();
        assert!(matches!(request, crate::RpcRequest::WatchingLeave(_)));
        assert!(serde_json::from_str::<crate::RpcRequest>(
            r#"{"_tag":"app.watching.leave","payload":{"x":1}}"#
        )
        .is_err());
        if current().is_none() {
            assert_eq!(
                serde_json::to_value(leave().await).unwrap(),
                serde_json::json!({"_tag": "app.watching.leave",
                    "outcome": {"_tag": "Ok", "payload": {"paused": false}}})
            );
        }
    }

    #[test]
    fn the_player_unit_reaches_the_display_the_decoders_and_pipewire() {
        let player = SystemdPlayer::for_test(UNIT, "/run/korrid/watching");
        let arguments = player.arguments(
            Path::new("/nix/store/abc-video/bin/korri-video-player"),
            Path::new("/run/korrid/watching/player.sock"),
        );
        for expected in [
            "--unit=korri-watching-player.service",
            "--property=User=1000",
            "--property=BindReadOnlyPaths=/run/korrid/watching/player.sock:/run/korri-watching-player/player.sock",
            "--property=BindPaths=/run/user/1000/pipewire-0",
            "--setenv=PIPEWIRE_PROPS={ state.restore-props = false }",
            "--property=BindReadOnlyPaths=/tmp/.X11-unix/X0",
            "--setenv=DISPLAY=:0",
            "--property=DeviceAllow=char-drm rw",
            "--property=DeviceAllow=char-video4linux rw",
        ] {
            assert!(arguments.iter().any(|a| a == expected), "{expected}: {arguments:?}");
        }
        assert!(!arguments
            .iter()
            .any(|a| a == "--property=PrivateDevices=yes"));
        assert_eq!(
            arguments.last().unwrap(),
            "/run/korri-watching-player/player.sock"
        );
    }
}
