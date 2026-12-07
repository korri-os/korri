//! Embedded-capable korrid server core: contracts, dispatch, and lifecycle.

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
#[path = "android/network_change.rs"]
mod android_network_change;
/// The Android app with no Korri Java starts korrid here (`clients/android-app`).
#[cfg(target_os = "android")]
pub use android::app as android_app;

pub mod account_sign_in;
pub mod acquisition;
pub mod invites;
pub mod netplay;
pub mod session_events;
pub mod stream_play;
use invites::{InviteDismissOutcome, InviteRequest, InvitesListOutcome, InvitesListRequest};
use stream_play::{
    SessionStreamPlayOutcome, SessionStreamPlayRequest, StreamPlayEnded, StreamPlayer,
};

#[cfg(test)]
mod launch_handoff_tests;
pub mod launch_settings;
pub(crate) mod launch_timeline;
pub mod ludusavi;

use axum::{
    extract::State,
    http::{header, HeaderMap, Method, StatusCode},
    routing::post,
    Json, Router,
};
use federation::coordinator::{
    Discovery, DiscoveryControl, DiscoveryInputs, DiscoveryTiming, FederationResources,
};
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, SocketAddrV4, TcpListener as StdTcpListener},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread::JoinHandle,
};
use tokio::sync::oneshot;
use typeshare::typeshare;

pub mod authorization;
pub mod battery;
pub mod catalog_cli;
pub mod catalog_migrate;
pub mod cli;
pub mod config;
pub mod discovery;
pub mod federation;
mod game_assets;
pub mod game_routes;
pub mod identity;
pub mod identity_cli;
pub mod identity_switch;
mod idle_power;
pub mod join;
pub mod linux_viewer;
pub mod live_display;
pub mod local_signer;
pub mod native_input;
pub mod network;
pub mod onboarding;
pub mod overlay_intent;
pub mod owner_binding;
#[doc(hidden)]
pub mod owner_sign;
mod peer_art;
pub mod peer_listener;
mod peer_rpc;
pub mod play_log;
pub mod plugin_admin;
pub mod plugin_repositories;
pub mod plugin_secrets;
pub mod recovery_words;
pub mod relay;
pub mod remote_signer;
mod rename;
pub mod saves;
pub mod steam_engine;
pub mod surface;
pub mod surface_host_access;
pub mod surface_host_input;

pub use play_log::{PlayEntry, PlayLog};
use plugin_admin::{PluginAdminRequest, PluginAdminResponse};
use surface_host_access::{SurfaceHostAccess, SurfaceHostPermission};

static ANDROID_LOCAL_SESSIONS: std::sync::OnceLock<Arc<android_local::AndroidLocalSessions>> =
    std::sync::OnceLock::new();

/// ADR 0054: set once by the Android edge with its app launcher.
pub fn use_android_local_sessions(launcher: Arc<dyn android_local::AppLauncher>) {
    let _ =
        ANDROID_LOCAL_SESSIONS.set(Arc::new(android_local::AndroidLocalSessions::new(launcher)));
}

pub fn android_local_sessions() -> Option<&'static Arc<android_local::AndroidLocalSessions>> {
    ANDROID_LOCAL_SESSIONS.get()
}

async fn android_selected_launch(
    brain: &BrainRuntime,
    sessions: &'static Arc<android_local::AndroidLocalSessions>,
    request: game_routes::SelectedGameLaunchRequest,
    authorization: &authorization::AuthorizationContext,
) -> Result<game_routes::SelectedGameLaunch, RpcFailure> {
    android_launch(
        brain,
        sessions,
        request.game_id,
        Some(request.runner_id),
        None,
        authorization,
    )
    .await
}

async fn android_launch(
    brain: &BrainRuntime,
    sessions: &'static Arc<android_local::AndroidLocalSessions>,
    game_id: String,
    runner_id: Option<String>,
    launch_id: Option<String>,
    authorization: &authorization::AuthorizationContext,
) -> Result<game_routes::SelectedGameLaunch, RpcFailure> {
    let person = authorization
        .person_public_key(brain.local_owner_public_key())
        .map(str::to_owned)
        .ok_or_else(|| {
            RpcFailure::new(
                "OwnerRequired",
                "Bind this device to its owner before playing",
            )
        })?;
    let registry = brain
        .registry_source
        .registry()
        .map_err(|error| RpcFailure::new("PluginPolicyInvalid", error.to_string()))?;
    let root = brain.local_storage_root.clone();
    tokio::task::spawn_blocking(move || {
        let (snapshot, _) = config::settings::runner_choice_snapshot(&root)
            .map_err(game_routes::settings_failure)?;
        let route = config::resolver::resolve_linux_route(
            &root,
            &snapshot,
            &registry,
            &game_id,
            runner_id.as_deref(),
        )
        .map_err(|error| route_diagnostic_failure(&error))?;
        acquisition::require_ready(&root, &registry, &route)?;
        let session =
            sessions.launch_as(&root, &snapshot, &registry, &route, &person, launch_id)?;
        Ok(game_routes::SelectedGameLaunch {
            session: SessionPrepared {
                game_id: session.game_id,
                launch_id: session.launch_id,
                display: None,
            },
            warnings: Vec::new(),
        })
    })
    .await
    .map_err(|_| RpcFailure::new("HostControlFailed", "Android launch worker failed"))?
}

fn android_session_status(session: android_local::LocalSession) -> SessionStatus {
    SessionStatus {
        netplay: None,
        stream_play_launch_id: None,
        stream_play_ended: None,
        pending_launches: None,
        observation_failure: None,
        active: Some(ActiveSession {
            steps: None,
            netplay: None,
            person_public_key: None,
            stream_players: Vec::new(),
            // Android started the game's app: the game has the screen.
            initial_handoff: Some(InitialHandoff::Observed),
            focus_ownership: None,
            launch_id: session.launch_id,
            host: None,
            game_id: Some(session.game_id),
            title: session.title,
            // The same phase words the Linux host reports, so surfaces treat
            // an Android game like any other live session.
            phase: Some(match session.phase {
                android_local::Phase::Playing => "running".into(),
                android_local::Phase::Left => "frozen".into(),
            }),
        }),
        overlay: None,
    }
}

fn android_end(
    sessions: &android_local::AndroidLocalSessions,
    expected: Option<&str>,
) -> SessionEndOutcome {
    sessions
        .end(expected)
        .map(|_| {
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended,
            })
        })
        .unwrap_or_else(SessionEndOutcome::Err)
}

fn android_transition(
    result: Result<(android_local::LocalSession, bool), RpcFailure>,
) -> SessionTransitionOutcome {
    result
        .map(|(session, changed)| {
            SessionTransitionOutcome::Ok(SessionTransitionResult {
                launch_id: session.launch_id,
                state: match session.phase {
                    android_local::Phase::Left => SessionFreezerState::Frozen,
                    android_local::Phase::Playing => SessionFreezerState::Running,
                },
                changed,
            })
        })
        .unwrap_or_else(SessionTransitionOutcome::Err)
}

fn android_freeze(
    sessions: &android_local::AndroidLocalSessions,
    expected: Option<&str>,
) -> SessionTransitionOutcome {
    android_transition(sessions.leave(expected))
}

fn android_thaw(
    sessions: &android_local::AndroidLocalSessions,
    expected: Option<&str>,
) -> SessionTransitionOutcome {
    android_transition(sessions.resume(expected))
}

fn installed_routes_unsupported() -> RpcFailure {
    RpcFailure::new(
        "OperationUnsupported",
        "installed Linux routes are unavailable on this device",
    )
}

pub const VERSION: &str = "korrid-v0";

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CatalogSnapshotRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "kebab-case")]
pub enum GameIdentity {
    Hash(String),
    Provider(GameProviderIdentity),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct GameProviderIdentity {
    pub provider: String,
    #[serde(rename = "ref")]
    pub provider_ref: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_public_key: Option<String>,
    pub label: String,
    pub is_local: bool,
}

/// Derived, read-only view of one person's play history for one game.
/// Mirrors the legacy `PlayStats` record: never authored, always computed
/// from the play log. `lastPlayed` is absent when the game was never played.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayStats {
    /// RFC 3339 UTC end time of the newest play, absent when never played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played: Option<String>,
    pub play_count: u32,
    pub total_playtime_seconds: f64,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<GameIdentity>,
    /// The holder's `LocalGame.releaseIdentity`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_identity: Option<GameIdentity>,
    pub source: GameSource,
    /// The host's dynamic catalog producer supports installed-runner selection.
    /// Static host.toml commands do not, even when source.isLocal is true.
    pub supports_runner_selection: bool,
    /// Play statistics for the authenticated person who asked. A host
    /// derives them from its own play log; a brain forwards what the peer
    /// returned for the brain's own identity.
    #[serde(default, rename = "playStats", skip_serializing_if = "Option::is_none")]
    pub play_stats: Option<PlayStats>,
    /// The holder's `LocalGame.system`: the system's title, else its id
    /// (ADR 0094). Absent for a game that is not in the holder's library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// The holder's `LocalGame.systemId`.
    #[serde(default, rename = "systemId", skip_serializing_if = "Option::is_none")]
    pub system_id: Option<String>,
    /// The holder's `LocalGame.coverAssetId`. Only a device of the holder's
    /// owner receives it: art moves only between one owner's devices.
    #[serde(
        default,
        rename = "coverAssetId",
        skip_serializing_if = "Option::is_none"
    )]
    pub cover_asset_id: Option<String>,
    /// The holder's `LocalGame.media`, for a device of the holder's owner
    /// only. A device that shows it reads the bytes from the holder with
    /// `app.game-assets.object` on `/peer-game-assets-object`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Vec<launcher::LocalGameMedia>>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CatalogHostFailure {
    pub host: String,
    pub code: String,
    pub message: String,
    /// The read of every streamed peer's games failed as one; `host` then
    /// names them all ("Peers"), not one device.
    #[serde(
        default,
        rename = "allPeers",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub all_peers: bool,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CatalogSnapshot {
    pub games: Vec<Game>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failures: Option<Vec<CatalogHostFailure>>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPrepareRequest {
    pub game_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_display: Option<crate::launcher::plugin_launch::PluginDisplay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The values of this one launch (ADR 0066), as `SessionStartRequest`
    /// carries them. A holder accepts them only from a device of its owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<launch_settings::LaunchOverride>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPrepared {
    pub game_id: String,
    /** Identity created by korrid while preparing this exact launch. */
    pub launch_id: String,
    /** The display used by this launch's composition, when it has one. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<crate::launcher::plugin_launch::PluginDisplay>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionReserveRequest {
    pub game_id: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionStartRequest {
    pub game_id: String,
    pub expected_launch_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<launch_settings::LaunchOverride>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionCancelRequest {
    pub expected_launch_id: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoonlightCertificateAttestRequest {
    pub host_uuid: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoonlightCertificateAttested {
    pub matched: bool,
}

#[typeshare]
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoonlightCertificateProvisionRequest {
    pub host_uuid: String,
    pub client_certificate: String,
}

impl std::fmt::Debug for MoonlightCertificateProvisionRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MoonlightCertificateProvisionRequest")
            .field("host_uuid", &self.host_uuid)
            .field("client_certificate", &"[redacted]")
            .finish()
    }
}

#[typeshare]
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoonlightCertificateProvisioned {
    pub server_certificate: String,
}

impl std::fmt::Debug for MoonlightCertificateProvisioned {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MoonlightCertificateProvisioned")
            .field("server_certificate", &"[redacted]")
            .finish()
    }
}

#[typeshare]
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoonlightCertificateRevokeRequest {
    pub host_uuid: String,
    pub client_certificate: String,
}

impl std::fmt::Debug for MoonlightCertificateRevokeRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MoonlightCertificateRevokeRequest")
            .field("host_uuid", &self.host_uuid)
            .field("client_certificate", &"[redacted]")
            .finish()
    }
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoonlightCertificateRevoked {
    pub removed: bool,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum MoonlightCertificateAttestOutcome {
    Ok(MoonlightCertificateAttested),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum MoonlightCertificateProvisionOutcome {
    Ok(MoonlightCertificateProvisioned),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum MoonlightCertificateRevokeOutcome {
    Ok(MoonlightCertificateRevoked),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", content = "payload", rename_all = "kebab-case")]
pub enum SessionControlInteraction {
    Command,
    Toggle {
        value: bool,
        #[serde(rename = "trueLabel")]
        true_label: String,
        #[serde(rename = "falseLabel")]
        false_label: String,
    },
    Choice {
        value: String,
        options: Vec<SessionControlChoice>,
    },
    Range {
        value: f64,
        min: f64,
        max: f64,
        step: f64,
    },
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SessionControlChoice {
    pub value: String,
    pub label: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionControl {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
    pub destructive: bool,
    pub dismiss_on_success: bool,
    pub interaction: SessionControlInteraction,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SessionControlGroup {
    pub id: String,
    pub label: String,
    pub controls: Vec<SessionControl>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionControls {
    pub launch_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub groups: Vec<SessionControlGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retroarch_telemetry: Option<RetroarchSessionTelemetry>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetroarchSessionTelemetry {
    pub content_basename: String,
    pub crc32: String,
    pub menu_alive: bool,
    pub menu_selection: u32,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionControlsRequest {
    pub launch_id: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "kebab-case",
    deny_unknown_fields
)]
pub enum SessionControlValue {
    Toggle(bool),
    Choice(String),
    Range(f64),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionControlInvokeRequest {
    pub launch_id: String,
    pub control_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<SessionControlValue>,
}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum SessionControlFailureReason {
    NotSessionStarter,
    StaleSession,
    UnknownControl,
    Disabled,
    InvalidValue,
    Unavailable,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SessionControlFailure {
    pub reason: SessionControlFailureReason,
    pub message: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SessionControlsOutcome {
    Ok(SessionControls),
    Err(SessionControlFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionControlCompleted {
    pub launch_id: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SessionControlInvokeOutcome {
    Ok(SessionControlCompleted),
    Err(SessionControlFailure),
}

fn ulp_at(value: f64) -> f64 {
    let magnitude = value.abs();
    if magnitude < f64::MIN_POSITIVE {
        return f64::from_bits(1);
    }
    let exponent = ((magnitude.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    2.0_f64.powi(exponent - 52)
}

fn valid_range_value(value: f64, min: f64, max: f64, step: f64) -> bool {
    if !value.is_finite()
        || !min.is_finite()
        || !max.is_finite()
        || !step.is_finite()
        || step <= 0.0
        || min + step == min
        || min > max
        || value < min
        || value > max
    {
        return false;
    }
    if value == min || value == max {
        return true;
    }

    let offset = value - min;
    let steps = if offset.is_finite() {
        offset / step
    } else {
        value / step - min / step
    };
    if !steps.is_finite() {
        return false;
    }
    let nearest = steps.round().mul_add(step, min);
    if !nearest.is_finite() {
        return false;
    }

    // Subtraction, division, rounding, and the fused grid reconstruction can
    // each move the result by an ULP. Compare in value space, but cap that
    // tolerance to the declared step so absolute magnitude cannot admit a
    // material fraction of one step.
    let arithmetic_tolerance = 4.0 * ulp_at(value).max(ulp_at(min)).max(ulp_at(nearest));
    let grid_tolerance = step * 1e-9;
    (value - nearest).abs() <= arithmetic_tolerance.min(grid_tolerance)
}

/** Validate the invocation against the current materialized control before an
 * integration effect can be selected or protected. */
pub fn validate_session_control_invocation(
    active_launch_id: &str,
    request: &SessionControlInvokeRequest,
    control: &SessionControl,
) -> Result<(), SessionControlFailure> {
    if request.launch_id != active_launch_id {
        return Err(SessionControlFailure {
            reason: SessionControlFailureReason::StaleSession,
            message: "The gameplay session changed. Reopen the overlay and try again.".into(),
        });
    }
    if request.control_id != control.id {
        return Err(SessionControlFailure {
            reason: SessionControlFailureReason::UnknownControl,
            message: "That gameplay control is no longer available.".into(),
        });
    }
    if !control.enabled {
        return Err(SessionControlFailure {
            reason: SessionControlFailureReason::Disabled,
            message: control
                .disabled_reason
                .clone()
                .unwrap_or_else(|| "That gameplay control is currently unavailable.".into()),
        });
    }

    let valid = match (&control.interaction, &request.value) {
        (SessionControlInteraction::Command, None) => true,
        (SessionControlInteraction::Toggle { .. }, Some(SessionControlValue::Toggle(_))) => true,
        (
            SessionControlInteraction::Choice { options, .. },
            Some(SessionControlValue::Choice(value)),
        ) => options.iter().any(|option| option.value == *value),
        (
            SessionControlInteraction::Range {
                value: current,
                min,
                max,
                step,
            },
            Some(SessionControlValue::Range(submitted)),
        ) => {
            valid_range_value(*current, *min, *max, *step)
                && valid_range_value(*submitted, *min, *max, *step)
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(SessionControlFailure {
            reason: SessionControlFailureReason::InvalidValue,
            message: "That value is not valid for this gameplay control.".into(),
        })
    }
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionStatusRequest {}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum FocusOwnership {
    Launch,
    Excluded,
    Other,
}

/// Initial first-frame history, separate from current focus ownership.
#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum InitialHandoff {
    /// This daemon accepted the launch and is waiting for Sway's first new window.
    Waiting,
    /// Sway accepted a first frame, or the 30 s limit released this launch.
    /// Later focus loss does not reset it.
    Observed,
    /// An existing live unit has no initial-startup history in this runtime.
    /// Journal reconstruction must not manufacture a new startup or past focus proof.
    Recovered,
}

/// Direct projection of the reservation producer's atomic phases.
#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum PendingLaunchPhase {
    Reserved,
    Preparing,
    Committing,
    Cancelling,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PendingLaunch {
    pub session: SessionPrepared,
    pub phase: PendingLaunchPhase,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveSession {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<korri_surface_treaty::SurfaceSteps>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[typeshare(serialized_as = "Option<NetplaySession>")]
    pub netplay: Option<Box<netplay::NetplaySession>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_public_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stream_players: Vec<StreamPlayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_handoff: Option<InitialHandoff>,
    /** Exact compositor ownership observation, not a rendered-frame guarantee. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_ownership: Option<FocusOwnership>,
    pub launch_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netplay: Option<netplay::NetplayStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_play_launch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_play_ended: Option<StreamPlayEnded>,
    /// All pending reservations owned by this authenticated surface host caller; never a selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_launches: Option<Vec<PendingLaunch>>,
    /// Pending identities remain observable when native state is unknown.
    /// This failure is not idle, completion, cancellation, or handoff readiness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_failure: Option<RpcFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<ActiveSession>,
    /** Ephemeral exact launch authorized for surface host overlay handoff. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<ActiveSession>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEndRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
    /** Required by every host surface to end an exact live session. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_launch_id: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionEndPhase {
    Ended,
    Pending,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionEndResult {
    pub phase: SessionEndPhase,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLeaveRequest {
    /** Required by every host surface to leave an exact live session. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_launch_id: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResumeRequest {
    /** Required by every host surface to resume an exact live session. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_launch_id: Option<String>,
}

/// Local stream-viewer effects. They never change the streamed game's execution.
/// Grounded in LinuxStreamViewer's background and stop effects.
#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum SessionViewerAction {
    OpenKorri,
    Disconnect,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionViewerRequest {
    pub expected_launch_id: String,
    pub action: SessionViewerAction,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SessionViewerOutcome {
    Ok,
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SessionFreezerState {
    Frozen,
    Running,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTransitionResult {
    pub launch_id: String,
    /** Freezer state of the exact launch after the request. */
    pub state: SessionFreezerState,
    /** False when the launch was already in the requested state. */
    pub changed: bool,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PeerListRequest {}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum PeerListState {
    Loading,
    Ready,
    Failed,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerListEntry {
    pub device_public_key: String,
    pub label: String,
    pub state: PeerListState,
    /** Local state observation time in Unix seconds, not endpoint issue time. */
    pub updated_at: typeshare::U53,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PeerList {
    /** Verified peers in ascending device-public-key order. */
    pub peers: Vec<PeerListEntry>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatusRequest {
    /** Selects exactly one native peer by its expected device public key. */
    pub device_public_key: String,
}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SourceCatalogState {
    Available,
    Unavailable,
}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SourceStreamControlState {
    Enabled,
    Disabled,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    /** Whether the host can produce a catalog snapshot right now. */
    pub catalog: SourceCatalogState,
    /** Whether the protected Sunshine certificate control is reachable. */
    pub stream_control: SourceStreamControlState,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LocalGamesListRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LocalGames {
    pub games: Vec<launcher::LocalGame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failures: Option<Vec<RpcFailure>>,
    /// The library games with no route here: the `playable_id` of each
    /// route diagnostic among `failures`. A download is what they need.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unrouted: Option<Vec<String>>,
}

#[cfg(test)]
mod failure_cause_tests {
    use super::*;

    /// A failed game unit is the game closing as it started, unless the
    /// unit's own status says why (ADR 0083's Steam Cloud refusal).
    #[test]
    fn a_failed_launch_status_carries_its_cause() {
        let failed = |cause| {
            host_session_status_outcome(Ok(host::control::HostSessionStatus::Failed {
                launch_id: "L1".into(),
                message: "game unit failed with exit status 1".into(),
                cause,
            }))
        };
        let SessionStatusOutcome::Err(failure) = failed(None) else {
            panic!("a failed launch is an error status")
        };
        assert_eq!(failure.code, "HostLaunchFailed");
        assert_eq!(failure.cause, Some(FailureCause::GameClosedAtStart));
        let SessionStatusOutcome::Err(failure) = failed(Some(FailureCause::SteamCloudConflict))
        else {
            panic!("a failed launch is an error status")
        };
        assert_eq!(failure.cause, Some(FailureCause::SteamCloudConflict));
    }

    /// A peer's failure keeps the peer's code and cause; a peer that already
    /// plays is busy elsewhere; an unknown label names no device.
    #[test]
    fn a_peer_failure_keeps_its_code_and_cause() {
        let tagged = |code: &str, cause| upstreams::UpstreamError::Tagged {
            code: code.into(),
            message: "holder words".into(),
            cause,
        };
        let failure = upstream_failure(tagged(
            "LocalRouteUnavailable",
            Some(FailureCause::RunnerNotInstalled),
        ));
        assert_eq!(failure.code, "LocalRouteUnavailable");
        assert_eq!(failure.cause, Some(FailureCause::RunnerNotInstalled));
        for cause in [None, Some(FailureCause::AlreadyWatchingStream)] {
            let failure = upstream_failure(tagged("ActiveSessionConflict", cause));
            assert_eq!(failure.code, "ActiveSessionConflict");
            assert_eq!(failure.cause, Some(FailureCause::BusyElsewhere));
        }
        let failure = upstream_failure(upstreams::UpstreamError::Failure(
            "upstream host \"odin\" is not configured".into(),
            Some(FailureCause::DeviceNotFound),
        ));
        assert_eq!(failure.code, "UpstreamFailure");
        assert_eq!(
            failure.message,
            "upstream call failed: upstream host \"odin\" is not configured"
        );
        assert_eq!(failure.cause, Some(FailureCause::DeviceNotFound));
        let failure = upstream_failure(upstreams::UpstreamError::Failure(
            "host is required when multiple upstreams are configured".into(),
            None,
        ));
        assert_eq!(failure.cause, None);
    }
}

#[cfg(test)]
mod unrouted_tests {
    use crate::config::resolver::{RouteDiagnostic, RouteDiagnosticCode};

    #[test]
    fn unrouted_lists_each_diagnostics_playable_id_once() {
        let diagnostic = |id: Option<&str>| RouteDiagnostic {
            code: RouteDiagnosticCode::LocalRouteUnavailable,
            message: "text korri does not read".into(),
            playable_id: id.map(str::to_owned),
            cause: None,
        };
        assert_eq!(
            super::unrouted(&[
                diagnostic(Some("vvvvvv-2")),
                diagnostic(None),
                diagnostic(Some("app1658150")),
                diagnostic(Some("vvvvvv-2")),
            ]),
            Some(vec!["vvvvvv-2".to_owned(), "app1658150".to_owned()])
        );
        assert_eq!(super::unrouted(&[diagnostic(None)]), None);
    }
}

/// The playable ids of these route diagnostics, once each, in order.
pub(crate) fn unrouted(diagnostics: &[config::resolver::RouteDiagnostic]) -> Option<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    for id in diagnostics.iter().filter_map(|d| d.playable_id.clone()) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    (!ids.is_empty()).then_some(ids)
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum LocalGamesListOutcome {
    Ok(LocalGames),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HealthRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LibraryFoldersSnapshotRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolderAddRequest {
    pub receipt: String,
    pub system: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolderRemoveRequest {
    pub folder: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolderChangeRequest {
    pub folder: String,
    pub system: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AttentionListRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttentionAssignRequest {
    pub item: String,
    pub system: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttentionIgnoreRequest {
    pub item: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttentionItem {
    pub id: String,
    pub kind: String,
    /// Scan origin: a library folder or a declared game's account root.
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub candidates: Vec<String>,
    pub message: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AttentionList {
    pub items: Vec<AttentionItem>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum AttentionOutcome {
    Ok(AttentionList),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LibraryFoldersRescanRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum LibraryFoldersState {
    Idle {},
    Scanning {},
    Enriching {},
    Problem {},
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolder {
    pub id: String,
    pub label: String,
    pub system: String,
    pub status: LibraryFolderStatus,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum LibraryFolderStatus {
    Ready {},
    Overlap {},
    SystemUnavailable {},
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolderDiagnostic {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location_id: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFoldersSnapshot {
    pub generation: String,
    pub state: LibraryFoldersState,
    pub folders: Vec<LibraryFolder>,
    pub attention: u32,
    pub diagnostics: Vec<LibraryFolderDiagnostic>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum LibraryFoldersSnapshotOutcome {
    Ok(LibraryFoldersSnapshot),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SettingsSnapshotRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSetting {
    pub id: String,
    pub title: String,
    pub enabled: bool,
    /// Present when the plugin declares a secret (ADR 0034): whether the
    /// person has set it on this device. Never the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<config::settings::SecretSettingStatus>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshot {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_name: Option<String>,
    pub player_count: u8,
    /// Supported write handlers authorized for this caller. Advisory only:
    /// every write still checks authority and runtime preconditions.
    pub editable_setting_ids: Vec<String>,
    pub plugins: Vec<PluginSetting>,
}

/// Set one plugin's secret on this device (ADR 0034). The answer carries the
/// status, never the value.
#[typeshare]
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialSetRequest {
    pub plugin_id: String,
    pub token: String,
}

impl std::fmt::Debug for CredentialSetRequest {
    /// A request can reach a log through `Debug`; the secret must not.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CredentialSetRequest")
            .field("plugin_id", &self.plugin_id)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// Delete one plugin's secret from this device (ADR 0034).
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialClearRequest {
    pub plugin_id: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SensitiveSettingResult {
    pub status: config::settings::SecretSettingStatus,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdateRequest {
    pub expected_revision: String,
    pub setting_id: String,
    /** Text transport keeps the surface treaty generic. Plugin values are
     * exactly "true" or "false"; device-name values are the name itself;
     * host.preferences.playerCount is an integer from 1 through 255. */
    pub value: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SettingsSnapshotOutcome {
    Ok(SettingsSnapshot),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SettingsUpdateOutcome {
    Ok(SettingsSnapshot),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SensitiveSettingOutcome {
    Ok(SensitiveSettingResult),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Health {
    pub version: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RpcFailure {
    pub code: String,
    pub message: String,
    /// The situation behind `code` where the code names several, or a value
    /// the situation carries. The CLI prints `code` and `message`; a surface
    /// words the cause and never sees the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<FailureCause>,
}

impl RpcFailure {
    /// A failure its code says all about; `with_cause` adds the situation.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            cause: None,
        }
    }

    pub fn with_cause(mut self, cause: FailureCause) -> Self {
        self.cause = Some(cause);
        self
    }
}

/// Which of a code's situations a failure is. Only producers that know more
/// than their code set one: `LocalRouteUnavailable`'s causes, the two ways
/// `HostLaunchFailed` happens, the stream and the peer behind
/// `ActiveSessionConflict`, an unknown peer behind `UpstreamFailure`, each
/// download failure behind `AcquisitionFailed`, and the bytes a netplay copy
/// needs behind `NotEnoughSpace`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum FailureCause {
    GameNotInLibrary,
    RunnerNotInstalled,
    RunnerChoiceNeeded,
    RunnerUnavailable,
    GameFilesMissing,
    StorageUnavailable,
    LaunchSettingsInvalid,
    LaunchOptionNeedsSetup,
    RunnerRefused,
    /// The game unit ended as it started.
    GameClosedAtStart,
    /// The game unit never started.
    GameDidNotStart,
    /// The Steam shim refused the launch: the launch sync found a Steam
    /// Cloud conflict, and korrid wrote the split (ADR 0083).
    SteamCloudConflict,
    /// This device already watches a stream.
    AlreadyWatchingStream,
    /// The peer that holds the game refused: it already plays one.
    BusyElsewhere,
    /// No configured peer has the label the call names.
    DeviceNotFound,
    DownloadInterrupted,
    DownloadStalled,
    DownloadCorrupt,
    DownloadStorageUnavailable,
    NotEnoughSpace {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[typeshare(serialized_as = "number")]
        bytes: Option<u64>,
    },
    UnpackFailed,
    DownloadCancelled,
    DownloadAddressRefused,
    DownloadTooLarge,
    DownloadNotAFile,
    DownloadEmpty,
    DownloadWrongSystem,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum CatalogSnapshotOutcome {
    Ok(CatalogSnapshot),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SessionReserveOutcome {
    Ok(SessionPrepared),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
// One owned response per RPC; preserve the shared projection constructors.
#[allow(clippy::large_enum_variant)]
pub enum SessionStatusOutcome {
    Ok(SessionStatus),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SessionEndOutcome {
    Ok(SessionEndResult),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SessionTransitionOutcome {
    Ok(SessionTransitionResult),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SourceStatusOutcome {
    Ok(SourceStatus),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PeerListOutcome {
    Ok(PeerList),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum HealthOutcome {
    Ok(Health),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IdentityDataDisposition {
    Transfer,
    Delete,
}

impl From<IdentityDataDisposition> for identity_switch::DataDisposition {
    fn from(value: IdentityDataDisposition) -> Self {
        match value {
            IdentityDataDisposition::Transfer => Self::Transfer,
            IdentityDataDisposition::Delete => Self::Delete,
        }
    }
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct IdentityStatusRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerBindingRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum OwnerBindingOutcome {
    Ok(owner_binding::OwnerBindingSnapshot),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityStatus {
    pub identity: identity::IdentityState,
    pub can_switch_identity: bool,
}

/// Switch this device to the person key that recovery words make (ADR
/// 0073). The new key signs the device's new owner statement in the local
/// signer, which then erases it. The current owner signs the old
/// statement's revocation as before. korrid carries the words in memory only
/// and Debug never shows them.
#[typeshare]
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IdentityWordsSwitchRequest {
    /// The 12 recovery words of the new person key.
    pub words: String,
    /// The current owner's NIP-46 bunker URI, for a device that keeps no
    /// connection to its owner's signer. korrid uses it for the one
    /// revocation and keeps nothing of it after the switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_owner_bunker_uri: Option<String>,
    pub data_disposition: IdentityDataDisposition,
    pub trust_loss_confirmed: bool,
}

impl std::fmt::Debug for IdentityWordsSwitchRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IdentityWordsSwitchRequest")
            .field("data_disposition", &self.data_disposition)
            .field("trust_loss_confirmed", &self.trust_loss_confirmed)
            .finish_non_exhaustive()
    }
}

impl Drop for IdentityWordsSwitchRequest {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.words);
        if let Some(uri) = &mut self.current_owner_bunker_uri {
            zeroize::Zeroize::zeroize(uri);
        }
    }
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IdentityNip46SwitchRequest {
    pub bunker_uri: String,
    pub data_disposition: IdentityDataDisposition,
    pub trust_loss_confirmed: bool,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentitySwitchCompleted {
    pub owner_public_key: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum IdentityStatusOutcome {
    Ok(IdentityStatus),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum IdentitySwitchOutcome {
    Ok(IdentitySwitchCompleted),
    Err(RpcFailure),
}

// Plugin repository outcomes. Payloads are the plugin host's own projections
// (plugin_admin.rs); korrid forwards them unchanged.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginRepositoriesOutcome {
    Ok(plugin_admin::PluginRepositories),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginRepositoryAddOutcome {
    Ok(plugin_admin::PluginRepositoryAddResult),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginRepositoryRemoveOutcome {
    Ok(plugin_admin::PluginRepositoryRemoveResult),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginCatalogOutcome {
    Ok(plugin_admin::PluginCatalog),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
// One owned response per RPC; preserve the shared projection constructors.
#[allow(clippy::large_enum_variant)]
pub enum PluginInspectOutcome {
    Ok(plugin_admin::PluginInspection),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginChangeOutcome {
    Ok(plugin_admin::PluginChangeApplied),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginPublishersOutcome {
    Ok(plugin_admin::PluginPublishers),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum PluginArchiveBeginOutcome {
    Ok(plugin_admin::PluginArchiveUpload),
    Err(RpcFailure),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum RpcRequest {
    #[serde(rename = "app.displays.idle")]
    DisplayIdle(host::display_placement::DisplayIdleRequest),
    #[typeshare(skip)]
    #[serde(rename = "app.displays.swap")]
    DisplaySwap(host::display_placement::DisplaySwapRequest),
    #[serde(rename = "app.displays.wake")]
    DisplayWake(host::display_placement::DisplayWakeRequest),
    #[serde(rename = "app.surface.displays")]
    SurfaceDisplays(host::display_placement::SurfaceDisplaysRequest),
    #[serde(rename = "app.surface.model")]
    SurfaceModel(surface::SurfaceModelRequest),
    #[serde(rename = "app.surface.request")]
    SurfaceRequest(surface::SurfaceRequestRequest),
    #[serde(rename = "app.surface.preferences")]
    SurfacePreferences(surface::SurfacePreferencesRequest),
    #[serde(rename = "app.surface.declare")]
    SurfaceDeclare(surface::SurfaceDeclareRequest),
    #[serde(rename = "app.launch-settings.snapshot")]
    LaunchSettingsSnapshot(launch_settings::LaunchSettingsSnapshotRequest),
    #[serde(rename = "app.launch-settings.set")]
    LaunchSettingsSet(launch_settings::LaunchSetRequest),
    #[serde(rename = "app.launch-settings.profile.save")]
    LaunchProfileSave(launch_settings::LaunchProfileSaveRequest),
    #[serde(rename = "app.launch-settings.profile.remove")]
    LaunchProfileRemove(launch_settings::LaunchProfileRemoveRequest),
    #[serde(rename = "app.launch-settings.profile.select")]
    LaunchProfileSelect(launch_settings::LaunchProfileSelectRequest),
    #[typeshare(skip)]
    #[serde(rename = "app.saves.heads")]
    SaveHeads(saves::types::SaveHeadsRequest),
    #[typeshare(skip)]
    #[serde(rename = "app.saves.records")]
    SaveRecords(saves::types::SaveRecordsRequest),
    #[typeshare(skip)]
    #[serde(rename = "app.saves.inUse")]
    SaveInUse(saves::types::SaveGameRequest),
    #[typeshare(skip)]
    #[serde(rename = "app.saves.object")]
    SaveObject(saves::types::SaveObjectRequest),
    /// Answered with the image's bytes on the surface host's object route.
    #[typeshare(skip)]
    #[serde(rename = "app.game-assets.object")]
    GameAssetObject(game_assets::GameAssetObjectRequest),
    #[serde(rename = "app.saves.status")]
    SavesStatus(saves::types::SaveStatusRequest),
    #[serde(rename = "app.saves.history")]
    SavesHistory(saves::types::SaveGameRequest),
    /// ADR 0101: the save and config locations the Ludusavi manifest names
    /// for one library game. Only the CLI reads it so far.
    #[typeshare(skip)]
    #[serde(rename = "app.ludusavi.locations")]
    LudusaviLocations(ludusavi::LudusaviLocationsRequest),
    #[serde(rename = "app.saves.choose")]
    SavesChoose(saves::types::SavePickRequest),
    #[serde(rename = "app.saves.restore")]
    SavesRestore(saves::types::SavePickRequest),
    #[serde(rename = "app.saves.check")]
    SavesCheck(saves::types::SaveCheckRequest),

    #[serde(rename = "system.onboarding.restart")]
    OnboardingRestart(onboarding::OnboardingRestartRequest),
    #[serde(rename = "app.acquisition.status")]
    AcquisitionStatus(acquisition::AcquisitionStatusRequest),
    #[serde(rename = "app.acquisition.start")]
    AcquisitionStart(acquisition::AcquisitionStartRequest),
    #[serde(rename = "app.acquisition.cancel")]
    AcquisitionCancel(acquisition::AcquisitionCancelRequest),
    #[serde(rename = "app.acquisition.download")]
    AcquisitionDownload(acquisition::AcquisitionDownloadRequest),
    #[serde(rename = "app.acquisition.remove")]
    AcquisitionRemove(acquisition::AcquisitionRemoveRequest),
    #[serde(rename = "app.acquisition.providers")]
    AcquisitionProviders(acquisition::AcquisitionPluginsPayload),
    #[serde(rename = "app.acquisition.search")]
    AcquisitionSearch(acquisition::SearchRequest),
    #[serde(rename = "app.acquisition.details")]
    AcquisitionDetails(acquisition::DetailsRequest),
    #[serde(rename = "app.acquisition.acquire")]
    AcquisitionAcquire(acquisition::AcquireArtifactRequest),
    #[serde(rename = "app.acquisition.acquire-status")]
    AcquisitionAcquireStatus(acquisition::AcquireStatusRequest),
    #[serde(rename = "app.acquisition.acquire-cancel")]
    AcquisitionAcquireCancel(acquisition::AcquireCancelRequest),
    #[serde(rename = "system.onboarding.finish")]
    OnboardingFinish(onboarding::OnboardingFinishRequest),
    #[serde(rename = "system.onboarding.recovery-words")]
    OnboardingRecoveryWords(onboarding::OnboardingRecoveryWordsRequest),
    #[serde(rename = "system.onboarding.confirm-words")]
    OnboardingConfirmWords(onboarding::OnboardingConfirmWordsRequest),
    #[serde(rename = "system.onboarding.status")]
    OnboardingStatus(onboarding::OnboardingStatusRequest),
    #[serde(rename = "system.wifi.connectHidden")]
    WifiConnectHidden(network::WifiConnectHiddenRequest),
    #[serde(rename = "system.wifi.connect")]
    WifiConnect(network::WifiConnectRequest),
    #[serde(rename = "system.wifi.scan")]
    WifiScan(network::WifiScanRequest),
    #[serde(rename = "system.network.status")]
    NetworkStatus(network::NetworkStatusRequest),
    #[serde(rename = "app.local-games.routes")]
    GameRoutes(game_routes::GameRoutesRequest),
    #[serde(rename = "app.local-games.launch.selected")]
    SelectedGameLaunch(game_routes::SelectedGameLaunchRequest),
    #[serde(rename = "app.catalog.snapshot")]
    CatalogSnapshot(CatalogSnapshotRequest),
    #[serde(rename = "app.moonlight.certificate.attest")]
    MoonlightCertificateAttest(MoonlightCertificateAttestRequest),
    #[serde(rename = "app.moonlight.certificate.provision")]
    MoonlightCertificateProvision(MoonlightCertificateProvisionRequest),
    #[serde(rename = "app.moonlight.certificate.revoke")]
    MoonlightCertificateRevoke(MoonlightCertificateRevokeRequest),
    #[serde(rename = "app.session.prepare")]
    SessionPrepare(SessionPrepareRequest),
    #[serde(rename = "app.session.reserve")]
    SessionReserve(SessionReserveRequest),
    #[serde(rename = "app.session.start")]
    SessionStart(SessionStartRequest),
    #[serde(rename = "app.session.cancel")]
    SessionCancel(SessionCancelRequest),
    #[serde(rename = "app.session.netplay")]
    SessionNetplay(netplay::SessionNetplayRequest),
    /// ADR 0092 (#552): what a holder holds of a release, for an install.
    #[typeshare(skip)]
    #[serde(rename = "app.installs.manifest")]
    InstallManifest(acquisition::pieces::InstallManifestRequest),
    /// ADR 0092 (#552): one checked piece, answered on its own route.
    #[typeshare(skip)]
    #[serde(rename = "app.installs.piece")]
    InstallPiece(acquisition::pieces::InstallPieceRequest),
    #[serde(rename = "app.invites.netplay")]
    InvitesNetplay(InviteRequest),
    #[serde(rename = "app.session.streamPlay")]
    SessionStreamPlay(SessionStreamPlayRequest),
    #[serde(rename = "app.invites.list")]
    InvitesList(InvitesListRequest),
    #[serde(rename = "app.invites.streamPlay")]
    InvitesStreamPlay(InviteRequest),
    #[serde(rename = "app.invites.dismiss")]
    InvitesDismiss(InviteRequest),
    #[serde(rename = "app.session.status")]
    SessionStatus(SessionStatusRequest),
    #[serde(rename = "app.session.events")]
    SessionEvents(session_events::SessionEventsRequest),
    #[serde(rename = "app.session.controls")]
    SessionControls(SessionControlsRequest),
    #[serde(rename = "app.session.control.invoke")]
    SessionControlInvoke(SessionControlInvokeRequest),
    #[serde(rename = "app.session.end")]
    SessionEnd(SessionEndRequest),
    #[serde(rename = "app.session.leave")]
    SessionLeave(SessionLeaveRequest),
    #[serde(rename = "app.session.resume")]
    SessionResume(SessionResumeRequest),
    #[serde(rename = "app.session.viewer")]
    SessionViewer(SessionViewerRequest),
    #[serde(rename = "app.session.viewer.display")]
    SessionViewerDisplay(live_display::SessionViewerDisplayRequest),
    #[serde(rename = "app.session.viewer.resize")]
    SessionViewerResize(live_display::SessionViewerResizeRequest),
    #[serde(rename = "app.source.status")]
    SourceStatus(SourceStatusRequest),
    #[serde(rename = "app.peer.list")]
    PeerList(PeerListRequest),
    #[serde(rename = "app.local-games.list")]
    LocalGamesList(LocalGamesListRequest),
    #[serde(rename = "system.health")]
    Health(HealthRequest),
    #[serde(rename = "app.library.folders.snapshot")]
    LibraryFoldersSnapshot(LibraryFoldersSnapshotRequest),
    #[serde(rename = "app.library.folders.add")]
    LibraryFolderAdd(LibraryFolderAddRequest),
    #[serde(rename = "app.library.folders.change")]
    LibraryFolderChange(LibraryFolderChangeRequest),
    #[serde(rename = "app.attention.list")]
    AttentionList(AttentionListRequest),
    #[serde(rename = "app.attention.assign")]
    AttentionAssign(AttentionAssignRequest),
    #[serde(rename = "app.attention.ignore")]
    AttentionIgnore(AttentionIgnoreRequest),
    #[serde(rename = "app.library.folders.remove")]
    LibraryFolderRemove(LibraryFolderRemoveRequest),
    #[serde(rename = "app.library.folders.rescan")]
    LibraryFoldersRescan(LibraryFoldersRescanRequest),
    #[serde(rename = "system.settings.snapshot")]
    SettingsSnapshot(SettingsSnapshotRequest),
    #[serde(rename = "system.settings.update")]
    SettingsUpdate(SettingsUpdateRequest),
    #[serde(rename = "system.settings.credential.set")]
    CredentialSet(CredentialSetRequest),
    #[serde(rename = "system.settings.credential.clear")]
    CredentialClear(CredentialClearRequest),
    #[serde(rename = "system.identity.status")]
    IdentityStatus(IdentityStatusRequest),
    #[serde(rename = "system.identity.owner-binding.snapshot")]
    OwnerBindingSnapshot(OwnerBindingRequest),
    #[serde(rename = "system.identity.owner-binding.start")]
    OwnerBindingStart(OwnerBindingRequest),
    #[serde(rename = "system.identity.switch.words")]
    IdentityWordsSwitch(IdentityWordsSwitchRequest),
    #[serde(rename = "system.identity.switch.nip46")]
    IdentityNip46Switch(IdentityNip46SwitchRequest),
    #[serde(rename = "system.identity.join.start")]
    JoinStart(join::JoinStartRequest),
    #[serde(rename = "system.identity.join.enter")]
    JoinEnter(join::JoinEnterRequest),
    #[serde(rename = "system.identity.join.status")]
    JoinStatus(join::JoinStatusRequest),
    #[serde(rename = "system.identity.join.accept")]
    JoinAccept(join::JoinAcceptRequest),
    #[serde(rename = "system.plugins.publishers")]
    PluginPublishers(plugin_admin::PluginPublishersRequest),
    #[serde(rename = "system.plugins.publisher.trust")]
    PluginTrustPublisher(plugin_admin::PluginTrustPublisherRequest),
    #[serde(rename = "system.plugins.publisher.revoke")]
    PluginRevokePublisher(plugin_admin::PluginRevokePublisherRequest),
    #[serde(rename = "system.plugins.archive.begin")]
    PluginArchiveBegin(plugin_admin::PluginArchiveBeginRequest),
    #[serde(rename = "system.plugins.archive.chunk")]
    PluginArchiveChunk(plugin_admin::PluginArchiveChunkRequest),
    #[serde(rename = "system.plugins.archive.finish")]
    PluginArchiveFinish(plugin_admin::PluginArchiveUploadRequest),
    #[serde(rename = "system.plugins.archive.inspect")]
    PluginArchiveInspect(plugin_admin::PluginArchiveUploadRequest),
    #[serde(rename = "system.plugins.archive.install")]
    PluginArchiveInstall(plugin_admin::PluginArchiveUploadInstallRequest),
    #[serde(rename = "system.plugins.repositories")]
    PluginRepositories(plugin_admin::PluginRepositoriesRequest),
    #[serde(rename = "system.plugins.repository.add")]
    PluginRepositoryAdd(plugin_admin::PluginRepositoryRequest),
    #[serde(rename = "system.plugins.repository.remove")]
    PluginRepositoryRemove(plugin_admin::PluginRepositoryRequest),
    #[serde(rename = "system.plugins.catalog")]
    PluginCatalog(plugin_admin::PluginRepositoryRequest),
    #[serde(rename = "system.plugins.inspect")]
    PluginInspect(plugin_admin::PluginInspectRequest),
    #[serde(rename = "system.plugins.install")]
    PluginInstall(plugin_admin::PluginInstallRequest),
    #[serde(rename = "system.plugins.update")]
    PluginUpdate(plugin_admin::PluginUpdateRequest),
    #[serde(rename = "system.plugins.setEnabled")]
    PluginSetEnabled(plugin_admin::PluginSetEnabledRequest),
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "outcome")]
// One owned response per RPC; preserve the shared projection constructors.
#[allow(clippy::large_enum_variant)]
pub enum RpcResponse {
    #[serde(rename = "app.displays.idle")]
    DisplayIdle(host::display_placement::DisplayIdleOutcome),
    #[typeshare(skip)]
    #[serde(rename = "app.displays.swap")]
    DisplaySwap(host::display_placement::DisplaySwapOutcome),
    #[serde(rename = "app.displays.wake")]
    DisplayWake(host::display_placement::DisplayWakeOutcome),
    #[serde(rename = "app.surface.displays")]
    SurfaceDisplays(host::display_placement::SurfaceDisplaysOutcome),
    #[serde(rename = "app.surface.model")]
    SurfaceModel(surface::SurfaceModelOutcome),
    #[serde(rename = "app.surface.request")]
    SurfaceRequest(surface::SurfaceAcceptedOutcome),
    #[serde(rename = "app.surface.preferences")]
    SurfacePreferences(surface::SurfacePreferencesOutcome),
    #[serde(rename = "app.surface.declare")]
    SurfaceDeclare(surface::SurfaceAcceptedOutcome),
    #[serde(rename = "app.launch-settings.snapshot")]
    LaunchSettingsSnapshot(launch_settings::LaunchSettingsSnapshotOutcome),
    #[serde(rename = "app.launch-settings.set")]
    LaunchSettingsSet(launch_settings::LaunchSettingsWriteOutcome),
    #[serde(rename = "app.launch-settings.profile.save")]
    LaunchProfileSave(launch_settings::LaunchSettingsWriteOutcome),
    #[serde(rename = "app.launch-settings.profile.remove")]
    LaunchProfileRemove(launch_settings::LaunchSettingsWriteOutcome),
    #[serde(rename = "app.launch-settings.profile.select")]
    LaunchProfileSelect(launch_settings::LaunchSettingsWriteOutcome),
    #[typeshare(skip)]
    #[serde(rename = "app.saves.heads")]
    SaveHeads(saves::peer::SaveHeadsOutcome),
    #[typeshare(skip)]
    #[serde(rename = "app.saves.records")]
    SaveRecords(saves::peer::SaveRecordsOutcome),
    #[typeshare(skip)]
    #[serde(rename = "app.saves.inUse")]
    SaveInUse(saves::peer::SaveInUseOutcome),
    #[serde(rename = "app.saves.status")]
    SavesStatus(saves::types::SaveStatusOutcome),
    #[serde(rename = "app.saves.history")]
    SavesHistory(saves::types::SaveHistoryOutcome),
    #[typeshare(skip)]
    #[serde(rename = "app.ludusavi.locations")]
    LudusaviLocations(ludusavi::LudusaviLocationsOutcome),
    #[serde(rename = "app.saves.choose")]
    SavesChoose(saves::types::SaveHistoryOutcome),
    #[serde(rename = "app.saves.restore")]
    SavesRestore(saves::types::SaveHistoryOutcome),
    #[serde(rename = "app.saves.check")]
    SavesCheck(saves::types::SaveCheckOutcome),

    #[serde(rename = "system.onboarding.restart")]
    OnboardingRestart(onboarding::OnboardingStatusOutcome),
    #[serde(rename = "app.acquisition.status")]
    AcquisitionStatus(acquisition::AcquisitionOutcome),
    #[serde(rename = "app.acquisition.start")]
    AcquisitionStart(acquisition::AcquisitionOutcome),
    #[serde(rename = "app.acquisition.cancel")]
    AcquisitionCancel(acquisition::AcquisitionOutcome),
    #[serde(rename = "app.acquisition.download")]
    AcquisitionDownload(acquisition::AcquisitionOutcome),
    #[serde(rename = "app.acquisition.remove")]
    AcquisitionRemove(acquisition::AcquisitionOutcome),
    #[serde(rename = "app.acquisition.providers")]
    AcquisitionProviders(acquisition::PluginListOutcome),
    #[serde(rename = "app.acquisition.search")]
    AcquisitionSearch(acquisition::SearchOutcome),
    #[serde(rename = "app.acquisition.details")]
    AcquisitionDetails(acquisition::DetailsOutcome),
    #[serde(rename = "app.acquisition.acquire")]
    AcquisitionAcquire(acquisition::AcquireJobOutcome),
    #[serde(rename = "app.acquisition.acquire-status")]
    AcquisitionAcquireStatus(acquisition::AcquireJobOutcome),
    #[serde(rename = "app.acquisition.acquire-cancel")]
    AcquisitionAcquireCancel(acquisition::AcquireJobOutcome),
    #[serde(rename = "system.onboarding.finish")]
    OnboardingFinish(onboarding::OnboardingStatusOutcome),
    #[serde(rename = "system.onboarding.recovery-words")]
    OnboardingRecoveryWords(onboarding::RecoveryWordsOutcome),
    #[serde(rename = "system.onboarding.confirm-words")]
    OnboardingConfirmWords(onboarding::OnboardingStatusOutcome),
    #[serde(rename = "system.onboarding.status")]
    OnboardingStatus(onboarding::OnboardingStatusOutcome),
    #[serde(rename = "system.wifi.connectHidden")]
    WifiConnectHidden(network::NetworkStatusOutcome),
    #[serde(rename = "system.wifi.connect")]
    WifiConnect(network::NetworkStatusOutcome),
    #[serde(rename = "system.wifi.scan")]
    WifiScan(network::NetworkStatusOutcome),
    #[serde(rename = "system.network.status")]
    NetworkStatus(network::NetworkStatusOutcome),
    #[serde(rename = "app.local-games.routes")]
    GameRoutes(game_routes::GameRoutesOutcome),
    #[serde(rename = "app.local-games.launch.selected")]
    SelectedGameLaunch(game_routes::SelectedGameLaunchOutcome),
    #[serde(rename = "app.catalog.snapshot")]
    CatalogSnapshot(CatalogSnapshotOutcome),

    #[serde(rename = "app.moonlight.certificate.attest")]
    MoonlightCertificateAttest(MoonlightCertificateAttestOutcome),
    #[serde(rename = "app.moonlight.certificate.provision")]
    MoonlightCertificateProvision(MoonlightCertificateProvisionOutcome),
    #[serde(rename = "app.moonlight.certificate.revoke")]
    MoonlightCertificateRevoke(MoonlightCertificateRevokeOutcome),
    #[serde(rename = "app.session.prepare")]
    SessionPrepare(game_routes::SelectedGameLaunchOutcome),
    #[serde(rename = "app.session.reserve")]
    SessionReserve(SessionReserveOutcome),
    #[serde(rename = "app.session.start")]
    SessionStart(game_routes::SelectedGameLaunchOutcome),
    #[serde(rename = "app.session.cancel")]
    SessionCancel(SessionEndOutcome),
    #[serde(rename = "app.session.netplay")]
    SessionNetplay(netplay::SessionNetplayOutcome),
    #[typeshare(skip)]
    #[serde(rename = "app.installs.manifest")]
    InstallManifest(acquisition::pieces::InstallManifestOutcome),
    #[serde(rename = "app.invites.netplay")]
    InvitesNetplay(SessionStreamPlayOutcome),
    #[serde(rename = "app.session.streamPlay")]
    SessionStreamPlay(SessionStreamPlayOutcome),
    #[serde(rename = "app.invites.list")]
    InvitesList(InvitesListOutcome),
    #[serde(rename = "app.invites.streamPlay")]
    InvitesStreamPlay(SessionStreamPlayOutcome),
    #[serde(rename = "app.invites.dismiss")]
    InvitesDismiss(InviteDismissOutcome),
    #[serde(rename = "app.session.status")]
    SessionStatus(SessionStatusOutcome),
    #[serde(rename = "app.session.controls")]
    SessionControls(SessionControlsOutcome),
    #[serde(rename = "app.session.control.invoke")]
    SessionControlInvoke(SessionControlInvokeOutcome),
    #[serde(rename = "app.session.end")]
    SessionEnd(SessionEndOutcome),
    #[serde(rename = "app.session.leave")]
    SessionLeave(SessionTransitionOutcome),
    #[serde(rename = "app.session.resume")]
    SessionResume(SessionTransitionOutcome),
    #[serde(rename = "app.session.viewer")]
    SessionViewer(SessionViewerOutcome),
    #[serde(rename = "app.session.viewer.display")]
    SessionViewerDisplay(live_display::SessionViewerDisplayOutcome),
    #[serde(rename = "app.session.viewer.resize")]
    SessionViewerResize(live_display::SessionViewerResizeOutcome),
    #[serde(rename = "app.source.status")]
    SourceStatus(SourceStatusOutcome),
    #[serde(rename = "app.peer.list")]
    PeerList(PeerListOutcome),
    #[serde(rename = "app.local-games.list")]
    LocalGamesList(LocalGamesListOutcome),
    #[serde(rename = "system.health")]
    Health(HealthOutcome),
    #[serde(rename = "app.library.folders.snapshot")]
    LibraryFoldersSnapshot(LibraryFoldersSnapshotOutcome),
    #[serde(rename = "app.library.folders.add")]
    LibraryFolderAdd(LibraryFoldersSnapshotOutcome),
    #[serde(rename = "app.library.folders.change")]
    LibraryFolderChange(LibraryFoldersSnapshotOutcome),
    #[serde(rename = "app.attention.list")]
    AttentionList(AttentionOutcome),
    #[serde(rename = "app.attention.assign")]
    AttentionAssign(AttentionOutcome),
    #[serde(rename = "app.attention.ignore")]
    AttentionIgnore(AttentionOutcome),
    #[serde(rename = "app.library.folders.remove")]
    LibraryFolderRemove(LibraryFoldersSnapshotOutcome),
    #[serde(rename = "app.library.folders.rescan")]
    LibraryFoldersRescan(LibraryFoldersSnapshotOutcome),
    #[serde(rename = "system.settings.snapshot")]
    SettingsSnapshot(SettingsSnapshotOutcome),
    #[serde(rename = "system.settings.update")]
    SettingsUpdate(SettingsUpdateOutcome),
    #[serde(rename = "system.settings.credential.set")]
    CredentialSet(SensitiveSettingOutcome),
    #[serde(rename = "system.settings.credential.clear")]
    CredentialClear(SensitiveSettingOutcome),
    #[serde(rename = "system.identity.status")]
    IdentityStatus(IdentityStatusOutcome),
    #[serde(rename = "system.identity.owner-binding.snapshot")]
    OwnerBindingSnapshot(OwnerBindingOutcome),
    #[serde(rename = "system.identity.owner-binding.start")]
    OwnerBindingStart(OwnerBindingOutcome),
    #[serde(rename = "system.identity.switch.words")]
    IdentityWordsSwitch(IdentitySwitchOutcome),
    #[serde(rename = "system.identity.switch.nip46")]
    IdentityNip46Switch(IdentitySwitchOutcome),
    #[serde(rename = "system.identity.join.start")]
    JoinStart(join::JoinOutcome),
    #[serde(rename = "system.identity.join.enter")]
    JoinEnter(join::JoinOutcome),
    #[serde(rename = "system.identity.join.status")]
    JoinStatus(join::JoinOutcome),
    #[serde(rename = "system.identity.join.accept")]
    JoinAccept(join::JoinOutcome),
    #[serde(rename = "system.plugins.publishers")]
    PluginPublishers(PluginPublishersOutcome),
    #[serde(rename = "system.plugins.publisher.trust")]
    PluginTrustPublisher(PluginChangeOutcome),
    #[serde(rename = "system.plugins.publisher.revoke")]
    PluginRevokePublisher(PluginChangeOutcome),
    #[serde(rename = "system.plugins.archive.begin")]
    PluginArchiveBegin(PluginArchiveBeginOutcome),
    #[serde(rename = "system.plugins.archive.chunk")]
    PluginArchiveChunk(PluginChangeOutcome),
    #[serde(rename = "system.plugins.archive.finish")]
    PluginArchiveFinish(PluginChangeOutcome),
    #[serde(rename = "system.plugins.archive.inspect")]
    PluginArchiveInspect(PluginInspectOutcome),
    #[serde(rename = "system.plugins.archive.install")]
    PluginArchiveInstall(PluginChangeOutcome),
    #[serde(rename = "system.plugins.repositories")]
    PluginRepositories(PluginRepositoriesOutcome),
    #[serde(rename = "system.plugins.repository.add")]
    PluginRepositoryAdd(PluginRepositoryAddOutcome),
    #[serde(rename = "system.plugins.repository.remove")]
    PluginRepositoryRemove(PluginRepositoryRemoveOutcome),
    #[serde(rename = "system.plugins.catalog")]
    PluginCatalog(PluginCatalogOutcome),
    #[serde(rename = "system.plugins.inspect")]
    PluginInspect(PluginInspectOutcome),
    #[serde(rename = "system.plugins.install")]
    PluginInstall(PluginChangeOutcome),
    #[serde(rename = "system.plugins.update")]
    PluginUpdate(PluginChangeOutcome),
    #[serde(rename = "system.plugins.setEnabled")]
    PluginSetEnabled(PluginChangeOutcome),
}

#[derive(Clone)]
struct BrainRuntime {
    upstream: upstreams::UpstreamRegistry,
    local_storage_root: PathBuf,
    private_state_root: PathBuf,
    /// The verified owner of this brain device at construction. `None`
    /// while the device is unowned, revoked, or invalid.
    local_owner_public_key: Option<String>,
    registry_source: plugin_policy::RegistrySource,
    config_snapshot: config::snapshot::ConfigSnapshotCoordinator,
    discovery: discovery::DiscoveryLifecycleCoordinator,
    /** Serialises revision-check + replace; external file-manager edits are
     * detected by the revision inside this same critical section. */
    settings_write_lock: Arc<Mutex<()>>,
}

impl BrainRuntime {
    fn local_owner_public_key(&self) -> Option<&str> {
        self.local_owner_public_key.as_deref()
    }
}

/// The verified owner key of the local device, read once at construction.
/// A device that cannot load its identity has no owner.
fn brain_owner_public_key(private_state_root: &Path) -> Option<String> {
    let identity = identity::DeviceIdentity::load_or_create(private_state_root).ok()?;
    match identity.state() {
        identity::IdentityState::Owned {
            owner_public_key, ..
        } => Some(owner_public_key.clone()),
        _ => None,
    }
}

#[derive(Clone)]
enum ServerMode {
    Brain(BrainRuntime),
    Host(host::HostRuntime),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum RpcSurface {
    Lan,
    LocalControl,
}

#[derive(Clone)]
struct AppState {
    idle_power: Arc<idle_power::IdlePower>,
    netplay_holder: Arc<netplay::holder::Holder>,
    netplay_receiver: netplay::receiver::Receiver,
    person_names: stream_play::person_name::device::PersonNames,
    invites: invites::device::Invites,
    session_selection: Arc<tokio::sync::Mutex<()>>,
    remote: Option<upstreams::UpstreamRegistry>,
    saves: Option<Arc<saves::peer::SavePeerService>>,
    acquisition: acquisition::AcquisitionCoordinator,
    network: network::NetworkService,
    // Retain the actual shared directory for snapshot-only B5 consumers.
    federation: Option<federation::FederationDirectory>,
    federation_wake: Option<DiscoveryControl>,
    identity_switch: Option<Arc<identity_switch::IdentitySwitchCoordinator>>,
    owner_binding: Option<owner_binding::OwnerBindingCoordinator>,
    /// The one join on this device (ADRs 0069 and 0070), when it can join.
    join: Option<join::JoinCoordinator>,
    /// korrid's only route to the root plugin host, when this device has one.
    plugin_admin: Option<plugin_repositories::PluginAdminSocket>,
    mode: ServerMode,
    surface_host_access: Option<SurfaceHostAccess>,
    rpc_surface: RpcSurface,
    /// Exact Home freeze waiting for the surface host handoff. This is deliberately
    /// process-local and is never written to the active-session journal.
    overlay_intent: Arc<overlay_intent::OverlayIntent>,
    /// The native surface host of this surface host router (`surface/`). Only the
    /// surface host state a surface host router serves carries one.
    surfaces: Option<Arc<surface::SurfaceHub>>,
    /// ADR 0094: the images of peers' games: which peer listed which, the
    /// ones this device has shown, and the read of a missing one. Absent
    /// when its cache cannot be opened; peer images are then not shown.
    peer_art: Option<peer_art::PeerArt>,
}

impl AppState {
    fn recover_acquisition(&self) {
        // ADR 0092 (#556): installs yield to play on this device.
        self.acquisition.yield_to(acquisition::play::source(self));
        if let Ok((root, registry)) = self.acquisition_context() {
            // ADR 0092: provider installs resume only where a library can
            // record them. The registry is the one already read.
            let games = self
                .local_library()
                .map(|library| acquisition::GameContext {
                    root: root.to_path_buf(),
                    private_root: self.private_state_root().to_path_buf(),
                    registry: registry.clone(),
                    discovery: library.discovery.clone(),
                });
            if let Err(failure) = self.acquisition.recover_installs(
                root,
                self.private_state_root(),
                &registry,
                games.as_ref(),
            ) {
                eprintln!("korrid acquisition recovery: {}", failure.message);
            }
        }
    }
    fn acquisition_context(&self) -> Result<(&Path, plugin::PluginRegistry), RpcFailure> {
        match &self.mode {
            ServerMode::Host(host) => Ok((host.route_root()?, host.route_registry()?)),
            ServerMode::Brain(brain) => Ok((
                &brain.local_storage_root,
                brain.registry_source.registry().map_err(|_| {
                    RpcFailure::new(
                        "AcquisitionUnavailable",
                        "Downloads are unavailable on this device.",
                    )
                })?,
            )),
        }
    }

    /// ADR 0017: this device's own library. Discovery and the store run on
    /// it in both modes: the brain's local library, or the host's installed
    /// library root. A host with no installed library has none.
    fn local_library(&self) -> Option<LocalLibrary<'_>> {
        match &self.mode {
            ServerMode::Brain(brain) => Some(LocalLibrary {
                discovery: &brain.discovery,
                owner_public_key: brain.local_owner_public_key().map(str::to_owned),
            }),
            ServerMode::Host(host) => host.library_discovery().map(|discovery| LocalLibrary {
                discovery,
                owner_public_key: host.owner_public_key(),
            }),
        }
    }

    /// Game acquisition writes the library through discovery.
    fn game_context(&self) -> Result<acquisition::GameContext, RpcFailure> {
        let unavailable = || {
            RpcFailure::new(
                "AcquisitionUnavailable",
                "Downloads are unavailable on this device.",
            )
        };
        let library = self.local_library().ok_or_else(unavailable)?;
        let (root, registry) = self.acquisition_context().map_err(|_| unavailable())?;
        Ok(acquisition::GameContext {
            root: root.to_path_buf(),
            private_root: self.private_state_root().to_path_buf(),
            registry,
            discovery: library.discovery.clone(),
        })
    }

    fn private_state_root(&self) -> &Path {
        match &self.mode {
            ServerMode::Brain(brain) => &brain.private_state_root,
            ServerMode::Host(host) => host.private_state_root(),
        }
    }
    /// Where a catalog read records which peer listed which image.
    fn art_listings(&self) -> Option<&peer_art::ArtListings> {
        self.peer_art.as_ref().map(peer_art::PeerArt::listings)
    }
    /// The plugins the settings of this device speak about, in either mode.
    fn settings_registry_source(&self) -> plugin_policy::RegistrySource {
        match &self.mode {
            ServerMode::Brain(brain) => brain.registry_source.clone(),
            ServerMode::Host(host) => host.settings_registry_source(),
        }
    }
    fn record_overlay_intent(&self, outcome: &SessionTransitionOutcome) {
        if let SessionTransitionOutcome::Ok(result) = outcome {
            *self
                .overlay_intent
                .lock()
                .expect("overlay intent mutex poisoned") = Some(result.launch_id.clone());
        }
    }

    fn clear_overlay_intent(&self, expected_launch_id: Option<&str>) {
        let mut intent = self
            .overlay_intent
            .lock()
            .expect("overlay intent mutex poisoned");
        if expected_launch_id.is_none() || intent.as_deref() == expected_launch_id {
            intent.take();
        }
    }

    fn reconcile_freeze_overlay_intent(
        &self,
        expected: Option<&str>,
        outcome: &SessionTransitionOutcome,
    ) {
        match outcome {
            SessionTransitionOutcome::Ok(_)
                if self.rpc_surface == RpcSurface::LocalControl || cfg!(target_os = "android") =>
            {
                self.record_overlay_intent(outcome);
            }
            SessionTransitionOutcome::Err(failure)
                if is_terminal_session_identity_code(&failure.code) =>
            {
                if let Some(expected) = expected {
                    self.clear_overlay_intent(Some(expected));
                }
            }
            SessionTransitionOutcome::Ok(_) | SessionTransitionOutcome::Err(_) => {}
        }
    }

    fn reconcile_thaw_overlay_intent(
        &self,
        expected: Option<&str>,
        outcome: &SessionTransitionOutcome,
    ) {
        if thaw_invalidates_overlay_intent(outcome) {
            if let Some(expected) = expected {
                self.clear_overlay_intent(Some(expected));
            }
        }
    }

    fn record_recovered_overlay_intent(&self, recovered: Option<String>) {
        restore_recovered_overlay_intent(&self.overlay_intent, recovered);
    }

    fn correlate_overlay_status(&self, outcome: SessionStatusOutcome) -> SessionStatusOutcome {
        correlate_overlay_status_for(&self.overlay_intent, outcome, cfg!(target_os = "android"))
    }
}

fn restore_recovered_overlay_intent(
    overlay_intent: &overlay_intent::OverlayIntent,
    recovered: Option<String>,
) {
    let Some(recovered) = recovered else {
        return;
    };
    let mut intent = overlay_intent
        .lock()
        .expect("overlay intent mutex poisoned");
    if intent.is_none() {
        *intent = Some(recovered);
    }
}

fn is_terminal_session_identity_code(code: &str) -> bool {
    matches!(
        code,
        "NoActiveSession"
            | "SessionCompleted"
            | "StaleLaunchIdentity"
            | "SelectedRemoteSessionReplaced"
    )
}

fn thaw_invalidates_overlay_intent(outcome: &SessionTransitionOutcome) -> bool {
    matches!(outcome, SessionTransitionOutcome::Ok(_))
        || matches!(
            outcome,
            SessionTransitionOutcome::Err(failure)
                if is_terminal_session_identity_code(&failure.code)
        )
}

fn stop_invalidates_overlay_intent(outcome: &SessionEndOutcome) -> bool {
    matches!(
        outcome,
        SessionEndOutcome::Ok(SessionEndResult {
            phase: SessionEndPhase::Ended
        })
    ) || matches!(
        outcome,
        SessionEndOutcome::Err(failure)
            if is_terminal_session_identity_code(&failure.code)
    )
}

fn reconcile_stop_overlay_intent(
    overlay_intent: &overlay_intent::OverlayIntent,
    expected_launch_id: Option<&str>,
    outcome: &SessionEndOutcome,
) {
    if !stop_invalidates_overlay_intent(outcome) {
        return;
    }
    let mut intent = overlay_intent
        .lock()
        .expect("overlay intent mutex poisoned");
    if expected_launch_id.is_some() && intent.as_deref() == expected_launch_id {
        intent.take();
    }
}

#[cfg(test)]
fn correlate_overlay_status(
    overlay_intent: &overlay_intent::OverlayIntent,
    outcome: SessionStatusOutcome,
) -> SessionStatusOutcome {
    correlate_overlay_status_for(overlay_intent, outcome, false)
}

fn correlate_overlay_status_for(
    overlay_intent: &overlay_intent::OverlayIntent,
    mut outcome: SessionStatusOutcome,
    live_overlay: bool,
) -> SessionStatusOutcome {
    let mut intent = overlay_intent
        .lock()
        .expect("overlay intent mutex poisoned");
    match &mut outcome {
        SessionStatusOutcome::Ok(status) => {
            status.overlay = None;
            if let Some(expected) = intent.clone() {
                match status.active.as_ref() {
                    Some(active)
                        if active.launch_id == expected
                            && matches!(
                                active.phase.as_deref(),
                                Some("frozen" | "focus-failed")
                            )
                            || (active.launch_id == expected
                                && live_overlay
                                && active.phase.as_deref() == Some("running")) =>
                    {
                        status.overlay = Some(active.clone());
                    }
                    // A confirmed pending stop is still bound to this exact
                    // launch. Hide it from new overlay mounts, but retain the
                    // intent until completion or authoritative absence.
                    Some(active)
                        if active.launch_id == expected
                            && active.phase.as_deref() == Some("stopping") => {}
                    // Running proves Return completed. A different launch, a
                    // phase-less legacy session, or no active session
                    // invalidates this exact Home handoff.
                    Some(_) | None => {
                        intent.take();
                    }
                }
            }
        }
        SessionStatusOutcome::Err(failure) if is_terminal_session_identity_code(&failure.code) => {
            intent.take();
        }
        SessionStatusOutcome::Err(_) => {}
    }
    outcome
}

fn snapshot_diagnostic_failure(diagnostic: &config::snapshot::SnapshotDiagnostic) -> RpcFailure {
    RpcFailure::new(
        snapshot_diagnostic_code(diagnostic.code),
        diagnostic.message.clone(),
    )
}

fn snapshot_diagnostic_code(code: config::snapshot::SnapshotDiagnosticCode) -> &'static str {
    match code {
        config::snapshot::SnapshotDiagnosticCode::LocalConfigReloadFailed => {
            "LocalConfigReloadFailed"
        }
        config::snapshot::SnapshotDiagnosticCode::LocalConfigUnsupported => {
            "LocalConfigUnsupported"
        }
        config::snapshot::SnapshotDiagnosticCode::LocalConfigUnauthorized => {
            "LocalConfigUnauthorized"
        }
    }
}

fn route_diagnostic_failure(diagnostic: &config::resolver::RouteDiagnostic) -> RpcFailure {
    RpcFailure {
        code: route_diagnostic_code(diagnostic.code).into(),
        message: diagnostic.message.clone(),
        cause: diagnostic.cause.clone(),
    }
}

/// Whether this `LocalGames.failures` entry is one game's route diagnostic.
/// It belongs to that game (`LocalGames.unrouted`), not to the library, so it
/// fails no other game's call and not the listing.
pub fn is_route_failure(failure: &RpcFailure) -> bool {
    use config::resolver::RouteDiagnosticCode::*;
    [LocalRomMissing, LocalRouteUnavailable, LocalRouteCollision]
        .into_iter()
        .any(|code| route_diagnostic_code(code) == failure.code)
}

fn route_diagnostic_code(code: config::resolver::RouteDiagnosticCode) -> &'static str {
    match code {
        config::resolver::RouteDiagnosticCode::LocalRomMissing => "LocalRomMissing",
        config::resolver::RouteDiagnosticCode::LocalRouteUnavailable => "LocalRouteUnavailable",
        config::resolver::RouteDiagnosticCode::LocalRouteCollision => "LocalRouteCollision",
    }
}

/// A peer's own failure keeps its code and cause; the message says it came
/// from that peer. A peer that refuses because it already plays a game is
/// busy elsewhere, whatever made it busy.
fn upstream_failure(error: upstreams::UpstreamError) -> RpcFailure {
    let cause = match &error {
        upstreams::UpstreamError::Tagged { code, .. } if code == "ActiveSessionConflict" => {
            Some(FailureCause::BusyElsewhere)
        }
        error => error.cause(),
    };
    RpcFailure {
        code: error.code().into(),
        message: error.to_string(),
        cause,
    }
}

/// Maps peer session observations without dropping launch progress or handoff.
fn session_status_outcome(
    result: Result<upstream::UpstreamSessionStatus, upstreams::UpstreamError>,
) -> SessionStatusOutcome {
    match result {
        Ok(upstream::UpstreamSessionStatus::SessionStatus { active }) => {
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: active.map(|active| ActiveSession {
                    netplay: active.netplay,
                    person_public_key: active.person_public_key,
                    stream_players: active.stream_players,
                    steps: active.steps,
                    initial_handoff: active.initial_handoff,
                    focus_ownership: None,
                    launch_id: active.launch_id,
                    host: active.host,
                    game_id: active.game_id,
                    title: active.title,
                    phase: active.phase,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            })
        }
        Ok(upstream::UpstreamSessionStatus::SessiondNotConfigured {}) => {
            SessionStatusOutcome::Err(RpcFailure::new(
                "SessiondNotConfigured",
                "host session daemon is not configured",
            ))
        }
        Ok(upstream::UpstreamSessionStatus::HostUnavailable {}) => {
            SessionStatusOutcome::Err(RpcFailure::new("HostUnavailable", "host is unavailable"))
        }
        Err(error) => SessionStatusOutcome::Err(upstream_failure(error)),
    }
}

/// Pure mapping from the legacy stop union to the korrid-shaped outcome.
fn session_stop_outcome(
    result: Result<upstream::UpstreamSessionStop, upstreams::UpstreamError>,
) -> SessionEndOutcome {
    match result {
        Ok(upstream::UpstreamSessionStop::Stopped { .. }) => {
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended,
            })
        }
        Ok(upstream::UpstreamSessionStop::StopPending { .. }) => {
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Pending,
            })
        }
        Ok(upstream::UpstreamSessionStop::NothingToStop {}) => {
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended,
            })
        }
        Ok(upstream::UpstreamSessionStop::ConfirmationRequired { action }) => {
            SessionEndOutcome::Err(RpcFailure::new(
                "ConfirmationRequired",
                action.unwrap_or_else(|| "session stop requires confirmation".into()),
            ))
        }
        Ok(upstream::UpstreamSessionStop::SessiondNotConfigured {}) => {
            SessionEndOutcome::Err(RpcFailure::new(
                "SessiondNotConfigured",
                "host session daemon is not configured",
            ))
        }
        Ok(upstream::UpstreamSessionStop::HostUnavailable {}) => {
            SessionEndOutcome::Err(RpcFailure::new("HostUnavailable", "host is unavailable"))
        }
        Err(error) => SessionEndOutcome::Err(upstream_failure(error)),
    }
}

fn host_session_status_outcome(
    result: Result<host::control::HostSessionStatus, RpcFailure>,
) -> SessionStatusOutcome {
    use host::control::HostSessionStatus;
    match result {
        Ok(HostSessionStatus::Running { launch_id, game_id }) => {
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(ActiveSession {
                    netplay: None,
                    person_public_key: None,
                    stream_players: Vec::new(),
                    launch_id,
                    host: None,
                    game_id,
                    title: None,
                    phase: Some("running".into()),
                    steps: None,
                    initial_handoff: None,
                    focus_ownership: None,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            })
        }
        Ok(HostSessionStatus::Frozen { launch_id, game_id }) => {
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(ActiveSession {
                    netplay: None,
                    person_public_key: None,
                    stream_players: Vec::new(),
                    launch_id,
                    host: None,
                    game_id,
                    title: None,
                    phase: Some("frozen".into()),
                    steps: None,
                    initial_handoff: None,
                    focus_ownership: None,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            })
        }
        Ok(HostSessionStatus::FocusFailed { launch_id, game_id }) => {
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(ActiveSession {
                    netplay: None,
                    person_public_key: None,
                    stream_players: Vec::new(),
                    launch_id,
                    host: None,
                    game_id,
                    title: None,
                    phase: Some("focus-failed".into()),
                    steps: None,
                    initial_handoff: None,
                    focus_ownership: None,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            })
        }
        Ok(HostSessionStatus::Stopping { launch_id, game_id }) => {
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(ActiveSession {
                    netplay: None,
                    person_public_key: None,
                    stream_players: Vec::new(),
                    launch_id,
                    host: None,
                    game_id,
                    title: None,
                    phase: Some("stopping".into()),
                    steps: None,
                    initial_handoff: None,
                    focus_ownership: None,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            })
        }
        Ok(HostSessionStatus::Failed {
            launch_id,
            message,
            cause,
        }) => SessionStatusOutcome::Err(RpcFailure {
            code: "HostLaunchFailed".into(),
            message: format!("host launch {launch_id} failed: {message}"),
            cause: Some(cause.unwrap_or(FailureCause::GameClosedAtStart)),
        }),
        Ok(HostSessionStatus::Completed { launch_id }) => SessionStatusOutcome::Err(RpcFailure::new("SessionCompleted", format!("host launch {launch_id} completed"))),
        Ok(HostSessionStatus::NoActive) => SessionStatusOutcome::Err(RpcFailure::new("NoActiveSession", "no host launch is active")),
        Ok(HostSessionStatus::RecoveryBlocked) => SessionStatusOutcome::Err(RpcFailure::new("HostRecoveryBlocked", "host recovery is blocked; run korri end to resolve an ended exact unit; live or unverified units stay protected")),
        Err(failure) => SessionStatusOutcome::Err(failure),
    }
}

fn host_session_stop_outcome(
    result: Result<host::control::HostSessionStop, RpcFailure>,
) -> SessionEndOutcome {
    use host::control::HostSessionStop;
    match result {
        Ok(HostSessionStop::Completed { .. }) => SessionEndOutcome::Ok(SessionEndResult {
            phase: SessionEndPhase::Ended,
        }),
        Ok(HostSessionStop::AlreadyStopping { .. }) => SessionEndOutcome::Ok(SessionEndResult {
            phase: SessionEndPhase::Pending,
        }),
        Ok(HostSessionStop::NoActive) => SessionEndOutcome::Err(RpcFailure::new("NoActiveSession", "no host launch is active")),
        Ok(HostSessionStop::StaleIdentity { .. }) => SessionEndOutcome::Err(RpcFailure::new("StaleLaunchIdentity", "expectedLaunchId does not identify the active host launch")),
        Ok(HostSessionStop::RecoveryBlocked) => SessionEndOutcome::Err(RpcFailure::new("HostRecoveryBlocked", "host recovery is blocked; run korri end to resolve an ended exact unit; live or unverified units stay protected")),
        Err(failure) => SessionEndOutcome::Err(failure),
    }
}

fn host_session_freeze_outcome(
    result: Result<host::control::HostSessionFreezeChange, RpcFailure>,
    state: SessionFreezerState,
) -> SessionTransitionOutcome {
    use host::control::HostSessionFreezeChange;
    match result {
        Ok(HostSessionFreezeChange::Changed { launch_id }) => {
            SessionTransitionOutcome::Ok(SessionTransitionResult {
                launch_id,
                state,
                changed: true,
            })
        }
        Ok(HostSessionFreezeChange::Unchanged { launch_id }) => {
            SessionTransitionOutcome::Ok(SessionTransitionResult {
                launch_id,
                state,
                changed: false,
            })
        }
        Ok(HostSessionFreezeChange::NoActive) => SessionTransitionOutcome::Err(RpcFailure::new("NoActiveSession", "no host launch is active")),
        Ok(HostSessionFreezeChange::StaleIdentity { .. }) => {
            SessionTransitionOutcome::Err(RpcFailure::new("StaleLaunchIdentity", "expectedLaunchId does not identify the active host launch"))
        }
        Ok(HostSessionFreezeChange::Stopping { .. }) => SessionTransitionOutcome::Err(RpcFailure::new("SessionStopping", "the host launch is stopping")),
        // The game is running but could not come forward. A separate code lets
        // the shell show the exact focus failure and offer Return again.
        Ok(HostSessionFreezeChange::FocusFailed { message, .. }) => {
            SessionTransitionOutcome::Err(RpcFailure::new("HostFocusFailed", message))
        }
        Ok(HostSessionFreezeChange::HelperFailed { message, .. }) => {
            SessionTransitionOutcome::Err(RpcFailure::new("HostFreezerFailed", message))
        }
        Ok(HostSessionFreezeChange::RecoveryBlocked) => SessionTransitionOutcome::Err(RpcFailure::new("HostRecoveryBlocked", "host recovery is blocked; run korri end to resolve an ended exact unit; live or unverified units stay protected")),
        Err(failure) => SessionTransitionOutcome::Err(failure),
    }
}

fn source_status_outcome(
    result: Result<SourceStatus, upstreams::UpstreamError>,
) -> SourceStatusOutcome {
    match result {
        Ok(status) => SourceStatusOutcome::Ok(status),
        Err(error) => SourceStatusOutcome::Err(upstream_failure(error)),
    }
}

fn session_freeze_outcome(
    result: Result<SessionTransitionResult, upstreams::UpstreamError>,
) -> SessionTransitionOutcome {
    match result {
        Ok(result) => SessionTransitionOutcome::Ok(result),
        Err(error) => SessionTransitionOutcome::Err(upstream_failure(error)),
    }
}

fn exact_host_launch_id(
    expected_launch_id: Option<&str>,
    verb: &str,
) -> Result<String, RpcFailure> {
    expected_launch_id.map(str::to_owned).ok_or_else(|| {
        RpcFailure::new(
            "ExpectedLaunchIdRequired",
            format!("expectedLaunchId is required for exact host {verb}"),
        )
    })
}

/// The device's own library and the owner key its changes answer to.
struct LocalLibrary<'a> {
    discovery: &'a discovery::DiscoveryLifecycleCoordinator,
    owner_public_key: Option<String>,
}

fn library_unavailable(what: &str) -> RpcFailure {
    RpcFailure::new(
        "OperationUnsupported",
        format!("{what} needs this device's game library"),
    )
}

/// Whether a brain caller acts for the brain's own owner. Local surfaces act
/// for the device owner. A peer principal must present the same owner as
/// the brain device; a household or guest pass holder is a different person
/// even when the brain owner issued the pass.
fn brain_caller_is_owner(
    brain: &BrainRuntime,
    authorization: &authorization::AuthorizationContext,
) -> bool {
    caller_is_owner(brain.local_owner_public_key(), authorization)
}

/// The same rule for either mode, against the device's verified owner key.
fn caller_is_owner(
    local_owner_public_key: Option<&str>,
    authorization: &authorization::AuthorizationContext,
) -> bool {
    match authorization {
        authorization::AuthorizationContext::LocalSurfaceHost
        | authorization::AuthorizationContext::LocalCli
        | authorization::AuthorizationContext::LocalUnixControl => true,
        authorization::AuthorizationContext::Peer(principal) => match principal {
            authorization::Principal::OwnerDevice {
                owner_public_key, ..
            } => local_owner_public_key.is_some_and(|local| local == *owner_public_key),
            _ => false,
        },
        authorization::AuthorizationContext::TrustReconciliation => false,
    }
}

fn brain_local_games(
    brain: &BrainRuntime,
    config_state: &config::snapshot::ConfigSnapshotState,
) -> Result<LocalGames, RpcFailure> {
    let registry = brain
        .registry_source
        .registry()
        .map_err(|error| RpcFailure::new("PluginPolicyInvalid", error.to_string()))?;
    let catalog = launcher::local_games_with_cover_assets(
        &brain.local_storage_root,
        Some(&brain.private_state_root),
        config_state,
        &registry,
    );
    let mut failures = Vec::new();
    if let Some(diagnostic) = &config_state.diagnostic {
        failures.push(snapshot_diagnostic_failure(diagnostic));
    }
    failures.extend(catalog.diagnostics.iter().map(route_diagnostic_failure));
    Ok(LocalGames {
        games: catalog.games,
        failures: (!failures.is_empty()).then_some(failures),
        unrouted: unrouted(&catalog.diagnostics),
    })
}

/// Adapt the existing local game producer to the existing peer catalog treaty.
fn brain_local_catalog(
    brain: &BrainRuntime,
    authorization: &authorization::AuthorizationContext,
) -> Result<CatalogSnapshot, RpcFailure> {
    let identity =
        identity::DeviceIdentity::load_or_create(&brain.private_state_root).map_err(|_| {
            RpcFailure::new(
                "IdentityUnavailable",
                "This device's identity is unavailable",
            )
        })?;
    let key = identity.device_public_key().ok_or_else(|| {
        RpcFailure::new(
            "IdentityUnavailable",
            "This device's identity is unavailable",
        )
    })?;
    let config_state = brain.config_snapshot.reload();
    let label = federation::coordinator::device_label(&config_state.snapshot, Some(key.into()))
        .expect("device key supplies the existing label fallback");
    let local = brain_local_games(brain, &config_state)?;
    let source = GameSource {
        device_public_key: Some(key.into()),
        label: label.clone(),
        is_local: true,
    };
    let snapshot = CatalogSnapshot {
        games: local
            .games
            .into_iter()
            .map(|game| Game {
                id: game.id,
                title: game.title,
                host: Some(label.clone()),
                identity: game.identity,
                release_identity: game.release_identity,
                source: source.clone(),
                supports_runner_selection: true,
                play_stats: game.play_stats,
                system: Some(game.system),
                system_id: game.system_id,
                cover_asset_id: game.cover_asset_id,
                media: game.media,
            })
            .collect(),
        failures: local.failures.map(|failures| {
            failures
                .into_iter()
                .map(|failure| CatalogHostFailure {
                    host: label.clone(),
                    code: failure.code,
                    message: failure.message,
                    all_peers: false,
                })
                .collect()
        }),
    };
    Ok(if brain_caller_is_owner(brain, authorization) {
        snapshot
    } else {
        strip_art(strip_play_stats(snapshot))
    })
}

fn strip_play_stats(mut snapshot: CatalogSnapshot) -> CatalogSnapshot {
    for game in &mut snapshot.games {
        game.play_stats = None;
    }
    snapshot
}

/// Art moves only between the devices of one owner (ADR 0094, ADR 0091): a
/// caller that is not the owner gets the games' facts without their images.
fn strip_art(mut snapshot: CatalogSnapshot) -> CatalogSnapshot {
    for game in &mut snapshot.games {
        game.cover_asset_id = None;
        game.media = None;
    }
    snapshot
}

fn peer_list(state: &AppState) -> PeerListOutcome {
    let result = (|| {
        let peers = state
            .federation
            .as_ref()
            .map(federation::FederationDirectory::snapshot)
            .transpose()?
            .unwrap_or_default();
        let labels = match &state.mode {
            ServerMode::Brain(brain) => brain.upstream.configured_peer_labels(),
            ServerMode::Host(_) => Default::default(),
        };
        let peers = peers
            .into_iter()
            .map(|peer| {
                let label = labels
                    .get(&peer.device_public_key)
                    .cloned()
                    .or_else(|| {
                        peer.remembered_endpoint
                            .as_ref()
                            .and_then(|endpoint| endpoint.label.clone())
                    })
                    .unwrap_or_else(|| peer.device_public_key.clone());
                let (state, last_error) = match peer.state {
                    federation::PeerState::Loading => (PeerListState::Loading, None),
                    federation::PeerState::Ready => (PeerListState::Ready, None),
                    // Native candidate operations already sanitize this at the producer.
                    federation::PeerState::Failed { error } => (PeerListState::Failed, Some(error)),
                };
                Ok(PeerListEntry {
                    device_public_key: peer.device_public_key,
                    label,
                    state,
                    updated_at: peer
                        .updated_at
                        .try_into()
                        .map_err(|_| federation::FederationError::Bounds)?,
                    last_error,
                })
            })
            .collect::<Result<Vec<_>, federation::FederationError>>()?;
        Ok::<_, federation::FederationError>(PeerList { peers })
    })();
    match result {
        Ok(peers) => PeerListOutcome::Ok(peers),
        Err(_) => PeerListOutcome::Err(RpcFailure::new(
            "PeerListUnavailable",
            "peer directory unavailable",
        )),
    }
}

/// Preserve native observation results while projecting the real caller-owned
/// reservation table. Unknown observation is never healthy idle or completion.
fn with_pending_launches(
    outcome: SessionStatusOutcome,
    pending: Option<Vec<PendingLaunch>>,
) -> SessionStatusOutcome {
    let Some(pending) = pending else {
        return outcome;
    };
    match outcome {
        SessionStatusOutcome::Ok(mut status) => {
            status.pending_launches = Some(pending);
            SessionStatusOutcome::Ok(status)
        }
        SessionStatusOutcome::Err(failure) => {
            let observation_failure =
                (!is_terminal_session_identity_code(&failure.code)).then_some(failure);
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                pending_launches: Some(pending),
                observation_failure,
                active: None,
                overlay: None,
            })
        }
    }
}

fn local_launch_caller<'a>(
    state: &'a AppState,
    context: &authorization::AuthorizationContext,
) -> Result<&'a str, RpcFailure> {
    if matches!(context, authorization::AuthorizationContext::LocalCli) {
        return Ok("local-cli");
    }
    if state.rpc_surface == RpcSurface::Lan
        && matches!(
            context,
            authorization::AuthorizationContext::LocalSurfaceHost
        )
    {
        if let Some(access) = &state.surface_host_access {
            return Ok(access.reservation_caller());
        }
    }
    Err(RpcFailure::new(
        "OperationUnsupported",
        "launch reservations require the local shell capability",
    ))
}

/// Remove download refuses while the game runs on this device. A session
/// whose game is unknown, or one whose recovery is unresolved, also refuses:
/// its files might be the ones in use.
async fn acquisition_remove(
    state: &AppState,
    game_id: &str,
) -> Result<acquisition::AcquisitionSnapshot, RpcFailure> {
    if let ServerMode::Host(host) = &state.mode {
        use host::control::HostSessionStatus;
        let in_use = match host.session_status().await? {
            HostSessionStatus::Running {
                game_id: active, ..
            }
            | HostSessionStatus::Frozen {
                game_id: active, ..
            }
            | HostSessionStatus::FocusFailed {
                game_id: active, ..
            }
            | HostSessionStatus::Stopping {
                game_id: active, ..
            } => active.as_deref().is_none_or(|active| active == game_id),
            HostSessionStatus::RecoveryBlocked => true,
            HostSessionStatus::Completed { .. }
            | HostSessionStatus::Failed { .. }
            | HostSessionStatus::NoActive => false,
        };
        if in_use {
            return Err(RpcFailure::new(
                "ActiveSessionConflict",
                "This game is running. Stop it before removing its download.",
            ));
        }
    }
    // ADR 0083: Remove download of a game on the Steam engine runner is the
    // engine's uninstall; discovery then drops it, and its saves stay.
    if let Some((plugin, app)) = steam_engine_app(state, game_id) {
        let (plan, runner) = SteamEngineFacts::ready(state)?;
        steam_engine::store()
            .uninstall(&plugin, plan, runner, app)
            .await?;
        if let Some(library) = state.local_library() {
            library.discovery.rescan();
        }
        return Ok(acquisition::AcquisitionSnapshot { artifacts: vec![] });
    }
    let (root, registry) = state.acquisition_context()?;
    let game = acquisition::game_artifacts_for_removal(root, &registry, game_id)?;
    state
        .acquisition
        .remove(root, &registry, game_id, &game)
        .await
}

async fn dispatch(
    state: &AppState,
    authorization: &authorization::AuthorizationContext,
    request: RpcRequest,
) -> Result<RpcResponse, authorization::AuthorizationDenied> {
    let request_arrived = tokio::time::Instant::now();
    authorization::authorize(authorization, &request)?;
    if let Some(response) = netplay::receiver::dispatch(state, authorization, &request).await {
        return Ok(response);
    }
    let _selection = stream_play::device::serialize_selection(state, &request).await;
    let refusal = match &state.mode {
        ServerMode::Host(host) => stream_play::rights::refusal(host, authorization, &request).await,
        ServerMode::Brain(_) => stream_play::rights::brain_refusal(authorization, &request),
    };
    if let Some(response) = refusal {
        return Ok(response);
    }
    if let Some(response) = stream_play::device::dispatch(state, authorization, &request).await {
        return Ok(response);
    }
    // A device that only plays (a phone, a TV) holds no launch settings for a
    // streamed game: its korrid asks the holder the request names (ADR 0066).
    if let ServerMode::Brain(brain) = &state.mode {
        if stream_play::device::is_local_caller(authorization) {
            if let Some(response) = stream_play::device::ask_holder(&brain.upstream, &request).await
            {
                return Ok(response);
            }
        }
    }
    let mut response = match request {
        // Objects are answered with bytes on their own routes, never here.
        RpcRequest::SaveObject(_)
        | RpcRequest::InstallPiece(_)
        | RpcRequest::GameAssetObject(_) => return Err(authorization::AuthorizationDenied),
        RpcRequest::InstallManifest(request) => {
            RpcResponse::InstallManifest(acquisition::pieces::manifest_rpc(state, &request).await)
        }
        RpcRequest::SaveHeads(_) => {
            let service = state
                .saves
                .as_ref()
                .ok_or(authorization::AuthorizationDenied)?;
            if matches!(
                authorization,
                authorization::AuthorizationContext::Peer(
                    authorization::Principal::OwnerDevice { .. }
                )
            ) {
                if let ServerMode::Host(host) = &state.mode {
                    if let Err(error) = host.baseline_saves().await {
                        return Ok(RpcResponse::SaveHeads(saves::peer::SaveHeadsOutcome::Err(
                            error,
                        )));
                    }
                }
            }
            RpcResponse::SaveHeads(match service.heads(authorization).await {
                Ok(value) => saves::peer::SaveHeadsOutcome::Ok(value),
                Err(error) => saves::peer::SaveHeadsOutcome::Err(error.failure()),
            })
        }
        RpcRequest::SaveRecords(request) => {
            let service = state
                .saves
                .as_ref()
                .ok_or(authorization::AuthorizationDenied)?;
            RpcResponse::SaveRecords(match service.records(authorization, request).await {
                Ok(value) => saves::peer::SaveRecordsOutcome::Ok(value),
                Err(error) => saves::peer::SaveRecordsOutcome::Err(error.failure()),
            })
        }
        RpcRequest::SaveInUse(request) => {
            let service = state
                .saves
                .as_ref()
                .ok_or(authorization::AuthorizationDenied)?;
            RpcResponse::SaveInUse(match service.in_use(authorization, &request.game_id) {
                Ok(value) => saves::peer::SaveInUseOutcome::Ok(value),
                Err(error) => saves::peer::SaveInUseOutcome::Err(error.failure()),
            })
        }
        RpcRequest::SavesStatus(_) => {
            let result = match &state.mode {
                ServerMode::Host(host) => host.save_status().await,
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::SavesStatus(match result {
                Ok(value) => saves::types::SaveStatusOutcome::Ok(value),
                Err(error) => saves::types::SaveStatusOutcome::Err(error),
            })
        }
        RpcRequest::SavesHistory(request) => {
            let result = match &state.mode {
                ServerMode::Host(host) => host.save_history(request.game_id).await,
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::SavesHistory(match result {
                Ok(value) => saves::types::SaveHistoryOutcome::Ok(value),
                Err(error) => saves::types::SaveHistoryOutcome::Err(error),
            })
        }
        RpcRequest::LudusaviLocations(request) => {
            let result = match (&state.mode, state.local_library()) {
                (ServerMode::Host(host), Some(library)) => {
                    host.ludusavi_locations(library.discovery.ludusavi().clone(), request.game_id)
                        .await
                }
                (ServerMode::Host(_), None) => Err(library_unavailable("the Ludusavi manifest")),
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::LudusaviLocations(match result {
                Ok(value) => ludusavi::LudusaviLocationsOutcome::Ok(value),
                Err(error) => ludusavi::LudusaviLocationsOutcome::Err(error),
            })
        }
        RpcRequest::SavesChoose(request) => {
            let result = match &state.mode {
                ServerMode::Host(host) => host.save_pick(request, false).await,
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::SavesChoose(match result {
                Ok(value) => saves::types::SaveHistoryOutcome::Ok(value),
                Err(error) => saves::types::SaveHistoryOutcome::Err(error),
            })
        }
        RpcRequest::SavesRestore(request) => {
            let result = match &state.mode {
                ServerMode::Host(host) => host.save_pick(request, true).await,
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::SavesRestore(match result {
                Ok(value) => saves::types::SaveHistoryOutcome::Ok(value),
                Err(error) => saves::types::SaveHistoryOutcome::Err(error),
            })
        }
        RpcRequest::SavesCheck(request) => {
            let result = match &state.mode {
                ServerMode::Host(host) => {
                    let game_id = request.game_id.clone();
                    let result = host
                        .save_check(
                            request,
                            state.saves.clone(),
                            state.federation.clone(),
                            request_arrived,
                        )
                        .await;
                    launch_timeline::record(
                        &game_id,
                        launch_timeline::LaunchStage::SavesCheck,
                        request_arrived.elapsed(),
                    );
                    result
                }
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::SavesCheck(match result {
                Ok(value) => saves::types::SaveCheckOutcome::Ok(value),
                Err(error) => saves::types::SaveCheckOutcome::Err(error),
            })
        }
        RpcRequest::AcquisitionStatus(request) => {
            let outcome = (|| {
                let (root, registry) = state.acquisition_context()?;
                match &request.game_id {
                    Some(id) => {
                        let game = acquisition::game_artifacts(
                            root,
                            &registry,
                            id,
                            request.runner_id.as_deref(),
                        )?;
                        let mut snapshot = state.acquisition.game_status(root, &registry, &game)?;
                        if let Some((plugin, app)) = steam_engine_app(state, id) {
                            snapshot
                                .artifacts
                                .push(steam_engine::store::installed_status(&plugin, app));
                        }
                        Ok(snapshot)
                    }
                    None => state.acquisition.status(root, &registry, None),
                }
            })();
            RpcResponse::AcquisitionStatus(
                outcome
                    .map(acquisition::AcquisitionOutcome::Ok)
                    .unwrap_or_else(acquisition::AcquisitionOutcome::Err),
            )
        }
        RpcRequest::AcquisitionStart(request) => {
            let outcome = state.acquisition_context().and_then(|(root, registry)| {
                state.acquisition.start(
                    root,
                    state.private_state_root(),
                    &registry,
                    &request.artifact_ids,
                )
            });
            RpcResponse::AcquisitionStart(
                outcome
                    .map(acquisition::AcquisitionOutcome::Ok)
                    .unwrap_or_else(acquisition::AcquisitionOutcome::Err),
            )
        }
        RpcRequest::AcquisitionCancel(request) => {
            let outcome = match state.acquisition_context() {
                Ok((root, registry)) => {
                    state
                        .acquisition
                        .cancel(root, &registry, &request.artifact_id)
                        .await
                }
                Err(error) => Err(error),
            };
            RpcResponse::AcquisitionCancel(
                outcome
                    .map(acquisition::AcquisitionOutcome::Ok)
                    .unwrap_or_else(acquisition::AcquisitionOutcome::Err),
            )
        }
        RpcRequest::AcquisitionDownload(request) => {
            let outcome = state.acquisition_context().and_then(|(root, registry)| {
                let game = acquisition::game_artifacts(root, &registry, &request.game_id, None)?;
                state
                    .acquisition
                    .download(root, state.private_state_root(), &registry, &game)
            });
            RpcResponse::AcquisitionDownload(
                outcome
                    .map(acquisition::AcquisitionOutcome::Ok)
                    .unwrap_or_else(acquisition::AcquisitionOutcome::Err),
            )
        }
        RpcRequest::AcquisitionRemove(request) => {
            let outcome = acquisition_remove(state, &request.game_id).await;
            RpcResponse::AcquisitionRemove(
                outcome
                    .map(acquisition::AcquisitionOutcome::Ok)
                    .unwrap_or_else(acquisition::AcquisitionOutcome::Err),
            )
        }
        RpcRequest::AcquisitionProviders(_) => {
            RpcResponse::AcquisitionProviders(match state.game_context() {
                Ok(context) => acquisition::PluginListOutcome::Ok(
                    state.acquisition.providers(&context.registry),
                ),
                Err(error) => acquisition::PluginListOutcome::Err(error),
            })
        }
        RpcRequest::AcquisitionSearch(request)
            if request.provider_ids.len() == 1
                && steam_engine::is_steam_plugin(&request.provider_ids[0]) =>
        {
            RpcResponse::AcquisitionSearch(
                match SteamEngineFacts::ready(state) {
                    Ok((plan, runner)) => {
                        steam_engine::store()
                            .search(&request.provider_ids[0], plan, runner, &request.query)
                            .await
                    }
                    Err(error) => Err(error),
                }
                .map(acquisition::SearchOutcome::Ok)
                .unwrap_or_else(acquisition::SearchOutcome::Err),
            )
        }
        RpcRequest::AcquisitionDetails(request)
            if steam_engine::is_steam_plugin(&request.provider_id) =>
        {
            RpcResponse::AcquisitionDetails(
                match SteamEngineFacts::ready(state) {
                    Ok((plan, runner)) => {
                        steam_engine::store()
                            .details(&request.provider_id, plan, runner, &request.id)
                            .await
                    }
                    Err(error) => Err(error),
                }
                .map(acquisition::DetailsOutcome::Ok)
                .unwrap_or_else(acquisition::DetailsOutcome::Err),
            )
        }
        RpcRequest::AcquisitionAcquire(request)
            if steam_engine::is_steam_plugin(&request.provider_id) =>
        {
            RpcResponse::AcquisitionAcquire(job_outcome(
                match (state.game_context(), SteamEngineFacts::ready(state)) {
                    (Ok(context), Ok((plan, runner))) => steam_engine::store().acquire(
                        &request.provider_id,
                        plan,
                        runner,
                        &request.id,
                        steam_imported(context, request.provider_id.clone()),
                    ),
                    (Err(error), _) | (_, Err(error)) => Err(error),
                },
            ))
        }
        RpcRequest::AcquisitionAcquireStatus(request)
            if steam_engine::store().status(&request.job_id).is_some() =>
        {
            RpcResponse::AcquisitionAcquireStatus(job_outcome(
                steam_engine::store()
                    .status(&request.job_id)
                    .ok_or_else(|| {
                        RpcFailure::new("UnknownJob", "This download is no longer known.")
                    }),
            ))
        }
        RpcRequest::AcquisitionAcquireCancel(request)
            if steam_engine::store().status(&request.job_id).is_some() =>
        {
            RpcResponse::AcquisitionAcquireCancel(job_outcome(
                steam_engine::store()
                    .cancel(&request.job_id)
                    .ok_or_else(|| {
                        RpcFailure::new("UnknownJob", "This download is no longer known.")
                    }),
            ))
        }
        RpcRequest::AcquisitionSearch(request) => {
            RpcResponse::AcquisitionSearch(match state.game_context() {
                Ok(context) => match state.acquisition.search(&context.registry, &request).await {
                    Ok(response) => acquisition::SearchOutcome::Ok(response),
                    Err(error) => acquisition::SearchOutcome::Err(error),
                },
                Err(error) => acquisition::SearchOutcome::Err(error),
            })
        }
        RpcRequest::AcquisitionDetails(request) => {
            RpcResponse::AcquisitionDetails(match state.game_context() {
                Ok(context) => match state.acquisition.details(&context.registry, &request).await {
                    Ok(response) => acquisition::DetailsOutcome::Ok(response),
                    Err(error) => acquisition::DetailsOutcome::Err(error),
                },
                Err(error) => acquisition::DetailsOutcome::Err(error),
            })
        }
        RpcRequest::AcquisitionAcquire(request) => {
            RpcResponse::AcquisitionAcquire(job_outcome(match state.game_context() {
                Ok(context) => state.acquisition.acquire(&context, &request).await,
                Err(error) => Err(error),
            }))
        }
        RpcRequest::AcquisitionAcquireStatus(request) => {
            RpcResponse::AcquisitionAcquireStatus(job_outcome(
                state
                    .game_context()
                    .and_then(|_| state.acquisition.acquire_status(&request.job_id)),
            ))
        }
        RpcRequest::AcquisitionAcquireCancel(request) => {
            RpcResponse::AcquisitionAcquireCancel(job_outcome(match state.game_context() {
                Ok(_) => state.acquisition.acquire_cancel(&request.job_id).await,
                Err(error) => Err(error),
            }))
        }
        RpcRequest::NetworkStatus(_) => RpcResponse::NetworkStatus(state.network.status().await),
        RpcRequest::WifiScan(_) => RpcResponse::WifiScan(state.network.scan().await),
        RpcRequest::WifiConnect(request) => RpcResponse::WifiConnect(
            state
                .network
                .connect(&request.network_id, false, request.password.as_deref())
                .await,
        ),
        RpcRequest::WifiConnectHidden(request) => RpcResponse::WifiConnectHidden(
            state
                .network
                .connect(&request.ssid, true, request.password.as_deref())
                .await,
        ),
        RpcRequest::OnboardingStatus(_) => {
            RpcResponse::OnboardingStatus(onboarding::status(state.private_state_root()))
        }
        RpcRequest::OnboardingFinish(_) => {
            RpcResponse::OnboardingFinish(match &state.identity_switch {
                // ADR 0022: a device that is joining keeps setup open until the
                // join ends.
                _ if joining(state) => join_in_progress(),
                // ADR 0082: a device without an owner ends setup only by
                // confirming its recovery words.
                Some(coordinator) => {
                    onboarding::finish_with_owner(
                        state.private_state_root(),
                        &coordinator.local_signer(),
                    )
                    .await
                }
                None => onboarding::finish(state.private_state_root()),
            })
        }
        RpcRequest::OnboardingRecoveryWords(_) => {
            RpcResponse::OnboardingRecoveryWords(match &state.identity_switch {
                Some(coordinator) => {
                    onboarding::recovery_words(
                        state.private_state_root(),
                        &coordinator.local_signer(),
                    )
                    .await
                }
                None => onboarding::RecoveryWordsOutcome::Err(identity_unavailable()),
            })
        }
        RpcRequest::OnboardingConfirmWords(request) => {
            RpcResponse::OnboardingConfirmWords(match &state.identity_switch {
                _ if joining(state) => join_in_progress(),
                // ADRs 0022 and 0082: confirmed words give a device that did
                // not join its automatic identity, and setup ends. korrid then
                // restarts with it, as it starts after setup.
                Some(coordinator) => {
                    let (outcome, bound) = onboarding::confirm_words(
                        state.private_state_root(),
                        &coordinator.local_signer(),
                        &request.words,
                        peer_rpc::unix_time(),
                    )
                    .await;
                    if bound {
                        schedule_identity_restart();
                    }
                    outcome
                }
                None => onboarding::OnboardingStatusOutcome::Err(identity_unavailable()),
            })
        }
        RpcRequest::OnboardingRestart(_) => {
            RpcResponse::OnboardingRestart(onboarding::restart(state.private_state_root()))
        }
        RpcRequest::GameRoutes(request) => RpcResponse::GameRoutes(match &state.mode {
            ServerMode::Host(host) => host
                .game_routes(request.game_id)
                .await
                .map(game_routes::GameRoutesOutcome::Ok)
                .unwrap_or_else(game_routes::GameRoutesOutcome::Err),
            ServerMode::Brain(brain) if android_local_sessions().is_some() => {
                // ADR 0054: routes for games on this Android device.
                let person = authorization
                    .person_public_key(brain.local_owner_public_key())
                    .map(str::to_owned);
                let root = brain.local_storage_root.clone();
                match brain.registry_source.registry() {
                    Ok(registry) => tokio::task::spawn_blocking(move || {
                        game_routes::list(&root, &registry, &request.game_id, person.as_deref())
                    })
                    .await
                    .map_err(|_| installed_routes_unsupported())
                    .and_then(|result| result)
                    .map(game_routes::GameRoutesOutcome::Ok)
                    .unwrap_or_else(game_routes::GameRoutesOutcome::Err),
                    Err(error) => game_routes::GameRoutesOutcome::Err(RpcFailure::new(
                        "PluginPolicyInvalid",
                        error.to_string(),
                    )),
                }
            }
            ServerMode::Brain(_) => {
                game_routes::GameRoutesOutcome::Err(installed_routes_unsupported())
            }
        }),
        RpcRequest::LaunchSettingsSnapshot(request) => {
            RpcResponse::LaunchSettingsSnapshot(match &state.mode {
                ServerMode::Host(host) => host
                    .launch_settings_snapshot(request)
                    .await
                    .map(|snapshot| {
                        launch_settings::LaunchSettingsSnapshotOutcome::Ok(Box::new(snapshot))
                    })
                    .unwrap_or_else(launch_settings::LaunchSettingsSnapshotOutcome::Err),
                ServerMode::Brain(brain) if android_local_sessions().is_some() => {
                    // ADR 0054: games on this Android device have no Korri
                    // launch settings yet; show only the person's layers.
                    let root = brain.local_storage_root.clone();
                    let owner = brain.local_owner_public_key().map(str::to_owned);
                    tokio::task::spawn_blocking(move || {
                        launch_settings::resolution::snapshot_for_person(
                            &root,
                            None,
                            request.game_id.as_deref(),
                            &launch_settings::helper::Client::default(),
                            owner.as_deref(),
                        )
                        .map(|mut snapshot| {
                            snapshot.route_layers =
                                launch_settings::LaunchSettingsRouteLayers::Unavailable(
                                    "Android games have no Korri launch settings".into(),
                                );
                            snapshot
                        })
                        .map_err(game_routes::settings_failure)
                    })
                    .await
                    .map_err(|_| installed_routes_unsupported())
                    .and_then(|result| result)
                    .map(|snapshot| {
                        launch_settings::LaunchSettingsSnapshotOutcome::Ok(Box::new(snapshot))
                    })
                    .unwrap_or_else(launch_settings::LaunchSettingsSnapshotOutcome::Err)
                }
                ServerMode::Brain(_) => launch_settings::LaunchSettingsSnapshotOutcome::Err(
                    installed_routes_unsupported(),
                ),
            })
        }
        RpcRequest::LaunchSettingsSet(request) => {
            RpcResponse::LaunchSettingsSet(match &state.mode {
                ServerMode::Host(host) => host
                    .launch_settings_set(request)
                    .await
                    .map(launch_settings::LaunchSettingsWriteOutcome::Ok)
                    .unwrap_or_else(launch_settings::LaunchSettingsWriteOutcome::Err),
                ServerMode::Brain(_) => {
                    launch_settings::LaunchSettingsWriteOutcome::Err(installed_routes_unsupported())
                }
            })
        }
        RpcRequest::LaunchProfileSave(request) => {
            RpcResponse::LaunchProfileSave(match &state.mode {
                ServerMode::Host(host) => host
                    .launch_profile_save(request)
                    .await
                    .map(launch_settings::LaunchSettingsWriteOutcome::Ok)
                    .unwrap_or_else(launch_settings::LaunchSettingsWriteOutcome::Err),
                ServerMode::Brain(_) => {
                    launch_settings::LaunchSettingsWriteOutcome::Err(installed_routes_unsupported())
                }
            })
        }
        RpcRequest::LaunchProfileRemove(request) => {
            RpcResponse::LaunchProfileRemove(match &state.mode {
                ServerMode::Host(host) => host
                    .launch_profile_remove(request)
                    .await
                    .map(launch_settings::LaunchSettingsWriteOutcome::Ok)
                    .unwrap_or_else(launch_settings::LaunchSettingsWriteOutcome::Err),
                ServerMode::Brain(_) => {
                    launch_settings::LaunchSettingsWriteOutcome::Err(installed_routes_unsupported())
                }
            })
        }
        RpcRequest::LaunchProfileSelect(request) => {
            RpcResponse::LaunchProfileSelect(match &state.mode {
                ServerMode::Host(host) => host
                    .launch_profile_select(request)
                    .await
                    .map(launch_settings::LaunchSettingsWriteOutcome::Ok)
                    .unwrap_or_else(launch_settings::LaunchSettingsWriteOutcome::Err),
                ServerMode::Brain(_) => {
                    launch_settings::LaunchSettingsWriteOutcome::Err(installed_routes_unsupported())
                }
            })
        }
        // The runner the person chose for a streamed game (issue #401).
        RpcRequest::SelectedGameLaunch(request)
            if request.holder.is_some()
                && matches!(state.mode, ServerMode::Brain(_))
                && stream_play::device::is_local_caller(authorization) =>
        {
            let ServerMode::Brain(brain) = &state.mode else {
                unreachable!("checked Brain mode")
            };
            RpcResponse::SelectedGameLaunch(
                brain
                    .upstream
                    .prepare_streamed_launch(
                        &request.game_id,
                        request.holder.as_deref(),
                        upstreams::StreamedLaunch {
                            runner_id: Some(request.runner_id),
                            launch: request.launch,
                        },
                    )
                    .await
                    .map(game_routes::SelectedGameLaunchOutcome::Ok)
                    .unwrap_or_else(|error| {
                        game_routes::SelectedGameLaunchOutcome::Err(upstream_failure(error))
                    }),
            )
        }
        RpcRequest::SelectedGameLaunch(request) => {
            RpcResponse::SelectedGameLaunch(match &state.mode {
                ServerMode::Host(host) => host
                    .clone()
                    .for_starting_device(authorization.starting_device())
                    .prepare_selected(
                        request,
                        authorization.person_public_key(host.owner_public_key().as_deref()),
                    )
                    .await
                    .map(game_routes::SelectedGameLaunchOutcome::Ok)
                    .unwrap_or_else(game_routes::SelectedGameLaunchOutcome::Err),
                ServerMode::Brain(brain) => match android_local_sessions() {
                    Some(sessions) => {
                        android_selected_launch(brain, sessions, request, authorization)
                            .await
                            .map(game_routes::SelectedGameLaunchOutcome::Ok)
                            .unwrap_or_else(game_routes::SelectedGameLaunchOutcome::Err)
                    }
                    None => {
                        game_routes::SelectedGameLaunchOutcome::Err(installed_routes_unsupported())
                    }
                },
            })
        }
        RpcRequest::PeerList(_) => RpcResponse::PeerList(peer_list(state)),
        RpcRequest::CatalogSnapshot(_) => {
            let outcome = match &state.mode {
                // ADR 0035: peers ask for this device's games. Forwarding
                // their read into the federation creates recursive fan-out.
                ServerMode::Brain(brain)
                    if matches!(authorization, authorization::AuthorizationContext::Peer(_)) =>
                {
                    brain_local_catalog(brain, authorization)
                        .map(CatalogSnapshotOutcome::Ok)
                        .unwrap_or_else(CatalogSnapshotOutcome::Err)
                }
                ServerMode::Brain(brain) if android_local_sessions().is_some() => {
                    // ADR 0054: the Android app also plays games on itself.
                    // Its own games join the peers' library; with no peer
                    // reachable, its own games are the library.
                    let local = brain_local_catalog(brain, authorization);
                    let peers = brain
                        .upstream
                        .catalog_snapshot_listing_art(state.art_listings())
                        .await;
                    match (peers, local) {
                        (Ok(mut snapshot), Ok(local)) => {
                            if !brain_caller_is_owner(brain, authorization) {
                                snapshot = strip_art(strip_play_stats(snapshot));
                            }
                            snapshot.games.extend(local.games);
                            CatalogSnapshotOutcome::Ok(snapshot)
                        }
                        (Err(_), Ok(local)) => CatalogSnapshotOutcome::Ok(local),
                        (Ok(snapshot), Err(_)) => CatalogSnapshotOutcome::Ok(snapshot),
                        (Err(error), Err(_)) => {
                            CatalogSnapshotOutcome::Err(upstream_failure(error))
                        }
                    }
                }
                ServerMode::Brain(brain) => brain
                    .upstream
                    .catalog_snapshot_listing_art(state.art_listings())
                    .await
                    .map(|snapshot| {
                        // The second federation hop authenticates as this
                        // brain's own device, so the peer derives play
                        // statistics for the brain owner. Only a caller
                        // proven to be that owner may see them.
                        if brain_caller_is_owner(brain, authorization) {
                            snapshot
                        } else {
                            strip_art(strip_play_stats(snapshot))
                        }
                    })
                    .map(CatalogSnapshotOutcome::Ok)
                    .unwrap_or_else(|error| CatalogSnapshotOutcome::Err(upstream_failure(error))),
                ServerMode::Host(host) => {
                    let owner = host.owner_public_key();
                    host.catalog_snapshot_for(authorization.person_public_key(owner.as_deref()))
                        .await
                        .map(|snapshot| {
                            if caller_is_owner(owner.as_deref(), authorization) {
                                snapshot
                            } else {
                                strip_art(snapshot)
                            }
                        })
                        .map(CatalogSnapshotOutcome::Ok)
                        .unwrap_or_else(CatalogSnapshotOutcome::Err)
                }
            };
            RpcResponse::CatalogSnapshot(outcome)
        }
        RpcRequest::MoonlightCertificateAttest(request) => {
            let outcome = match host::moonlight_certificate::validate_host_uuid(&request.host_uuid)
            {
                Err(failure) => MoonlightCertificateAttestOutcome::Err(failure),
                Ok(()) => match (&state.mode, state.rpc_surface) {
                    (ServerMode::Brain(brain), RpcSurface::Lan) => brain
                        .upstream
                        .moonlight_certificate_attest(&request.host_uuid)
                        .await
                        .map(MoonlightCertificateAttestOutcome::Ok)
                        .unwrap_or_else(|error| {
                            MoonlightCertificateAttestOutcome::Err(upstream_failure(error))
                        }),
                    (ServerMode::Host(host), RpcSurface::Lan) => host
                        .moonlight_certificate_attest(&request.host_uuid)
                        .await
                        .map(|matched| {
                            MoonlightCertificateAttestOutcome::Ok(MoonlightCertificateAttested {
                                matched,
                            })
                        })
                        .unwrap_or_else(MoonlightCertificateAttestOutcome::Err),
                    (_, RpcSurface::LocalControl) => {
                        MoonlightCertificateAttestOutcome::Err(RpcFailure::new(
                            "OperationUnsupported",
                            "certificate attestation is unavailable on the local control listener",
                        ))
                    }
                },
            };
            RpcResponse::MoonlightCertificateAttest(outcome)
        }
        RpcRequest::MoonlightCertificateProvision(request) => {
            let outcome = match host::moonlight_certificate::validate_host_uuid(&request.host_uuid)
                .and_then(|()| {
                    host::moonlight_certificate::validate_single_pem(&request.client_certificate)
                }) {
                Err(failure) => MoonlightCertificateProvisionOutcome::Err(failure),
                Ok(()) => match (&state.mode, state.rpc_surface) {
                    (ServerMode::Brain(brain), RpcSurface::Lan) => brain
                        .upstream
                        .moonlight_certificate_provision(
                            &request.host_uuid,
                            &request.client_certificate,
                        )
                        .await
                        .map(MoonlightCertificateProvisionOutcome::Ok)
                        .unwrap_or_else(|error| {
                            MoonlightCertificateProvisionOutcome::Err(upstream_failure(error))
                        }),
                    (ServerMode::Host(host), RpcSurface::Lan) => host
                        .moonlight_certificate_provision(
                            &request.host_uuid,
                            &request.client_certificate,
                        )
                        .await
                        .map(MoonlightCertificateProvisionOutcome::Ok)
                        .unwrap_or_else(MoonlightCertificateProvisionOutcome::Err),
                    (_, RpcSurface::LocalControl) => {
                        MoonlightCertificateProvisionOutcome::Err(RpcFailure::new(
                            "OperationUnsupported",
                            "certificate provision is unavailable on the local control listener",
                        ))
                    }
                },
            };
            RpcResponse::MoonlightCertificateProvision(outcome)
        }
        RpcRequest::MoonlightCertificateRevoke(request) => {
            let outcome = match host::moonlight_certificate::validate_host_uuid(&request.host_uuid)
                .and_then(|()| {
                    host::moonlight_certificate::validate_single_pem(&request.client_certificate)
                }) {
                Err(failure) => MoonlightCertificateRevokeOutcome::Err(failure),
                Ok(()) => match (&state.mode, state.rpc_surface) {
                    (ServerMode::Brain(brain), RpcSurface::Lan) => brain
                        .upstream
                        .moonlight_certificate_revoke(
                            &request.host_uuid,
                            &request.client_certificate,
                        )
                        .await
                        .map(MoonlightCertificateRevokeOutcome::Ok)
                        .unwrap_or_else(|error| {
                            MoonlightCertificateRevokeOutcome::Err(upstream_failure(error))
                        }),
                    (ServerMode::Host(host), RpcSurface::Lan) => host
                        .moonlight_certificate_revoke(
                            &request.host_uuid,
                            &request.client_certificate,
                        )
                        .await
                        .map(|removed| {
                            MoonlightCertificateRevokeOutcome::Ok(MoonlightCertificateRevoked {
                                removed,
                            })
                        })
                        .unwrap_or_else(MoonlightCertificateRevokeOutcome::Err),
                    (_, RpcSurface::LocalControl) => {
                        MoonlightCertificateRevokeOutcome::Err(RpcFailure::new(
                            "OperationUnsupported",
                            "certificate revoke is unavailable on the local control listener",
                        ))
                    }
                },
            };
            RpcResponse::MoonlightCertificateRevoke(outcome)
        }
        RpcRequest::SessionReserve(request)
            if matches!(state.mode, ServerMode::Brain(_)) && android_local_sessions().is_some() =>
        {
            let sessions = android_local_sessions().expect("checked");
            let launch_id = sessions.reserve(&request.game_id);
            RpcResponse::SessionReserve(SessionReserveOutcome::Ok(SessionPrepared {
                game_id: request.game_id,
                launch_id,
                display: None,
            }))
        }
        RpcRequest::SessionStart(request)
            if matches!(state.mode, ServerMode::Brain(_)) && android_local_sessions().is_some() =>
        {
            let ServerMode::Brain(brain) = &state.mode else {
                unreachable!("checked Brain mode")
            };
            let sessions = android_local_sessions().expect("checked");
            let outcome =
                match sessions.take_reservation(&request.game_id, &request.expected_launch_id) {
                    Ok(()) => {
                        android_launch(
                            brain,
                            sessions,
                            request.game_id,
                            request.runner_id,
                            Some(request.expected_launch_id),
                            authorization,
                        )
                        .await
                    }
                    Err(failure) => Err(failure),
                };
            RpcResponse::SessionStart(
                outcome
                    .map(game_routes::SelectedGameLaunchOutcome::Ok)
                    .unwrap_or_else(game_routes::SelectedGameLaunchOutcome::Err),
            )
        }
        RpcRequest::SessionCancel(request)
            if matches!(state.mode, ServerMode::Brain(_))
                && android_local_sessions()
                    .is_some_and(|s| s.cancel(&request.expected_launch_id)) =>
        {
            RpcResponse::SessionCancel(SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended,
            }))
        }
        RpcRequest::SessionReserve(request) => {
            let outcome = match (local_launch_caller(state, authorization), &state.mode) {
                (Ok(caller), ServerMode::Host(host)) => host.reserve_launch(
                    &request.game_id,
                    caller,
                    authorization.person_public_key(host.owner_public_key().as_deref()),
                ),
                (Err(failure), _) => Err(failure),
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::SessionReserve(
                outcome
                    .map(SessionReserveOutcome::Ok)
                    .unwrap_or_else(SessionReserveOutcome::Err),
            )
        }
        RpcRequest::SessionStart(request) => {
            let outcome = match (local_launch_caller(state, authorization), &state.mode) {
                (Ok(caller), ServerMode::Host(host)) => {
                    host.start_launch(
                        request,
                        caller,
                        authorization.person_public_key(host.owner_public_key().as_deref()),
                        stream_play::admission::LocalLaunchAdmission::for_device(state),
                    )
                    .await
                }
                (Err(failure), _) => Err(failure),
                _ => Err(installed_routes_unsupported()),
            };
            RpcResponse::SessionStart(
                outcome
                    .map(game_routes::SelectedGameLaunchOutcome::Ok)
                    .unwrap_or_else(game_routes::SelectedGameLaunchOutcome::Err),
            )
        }
        RpcRequest::SessionCancel(request) => {
            let outcome = match (local_launch_caller(state, authorization), &state.mode) {
                (Ok(caller), ServerMode::Host(host)) => host_session_stop_outcome(
                    host.cancel_launch(
                        &request.expected_launch_id,
                        caller,
                        authorization.person_public_key(host.owner_public_key().as_deref()),
                    )
                    .await,
                ),
                (Err(failure), _) => SessionEndOutcome::Err(failure),
                _ => SessionEndOutcome::Err(installed_routes_unsupported()),
            };
            reconcile_stop_overlay_intent(
                &state.overlay_intent,
                Some(&request.expected_launch_id),
                &outcome,
            );
            RpcResponse::SessionCancel(outcome)
        }
        RpcRequest::SessionPrepare(_)
            if matches!(state.mode, ServerMode::Brain(_))
                && matches!(authorization, authorization::AuthorizationContext::Peer(_)) =>
        {
            // A peer asks this device's holder, never its selected viewer route.
            RpcResponse::SessionPrepare(game_routes::SelectedGameLaunchOutcome::Err(
                installed_routes_unsupported(),
            ))
        }
        RpcRequest::SessionViewerDisplay(request) => {
            let outcome = if let (ServerMode::Host(host), Some(peer)) =
                (&state.mode, authorization.starting_device())
            {
                host.viewer_display_report(peer, request.clone()).await
            } else {
                Err(RpcFailure::new(
                    "OperationUnsupported",
                    "Viewer display reports require an authenticated peer and a native holder.",
                ))
            };
            RpcResponse::SessionViewerDisplay(match outcome {
                Ok(value) => live_display::SessionViewerDisplayOutcome::Ok(value),
                Err(error) => live_display::SessionViewerDisplayOutcome::Err(error),
            })
        }
        // The Android fixture APK's proof trigger (#476 slice 3): this device's
        // own app asks for its selected stream's size, as the Portrait control
        // does. No shipped korrid has this arm.
        #[cfg(feature = "proof")]
        RpcRequest::SessionViewerResize(request)
            if matches!(state.mode, ServerMode::Brain(_))
                && stream_play::device::is_local_caller(authorization) =>
        {
            let ServerMode::Brain(brain) = &state.mode else {
                unreachable!("checked brain mode")
            };
            RpcResponse::SessionViewerResize(
                match brain
                    .upstream
                    .resize_selected_stream(&request.expected_launch_id, request.display)
                    .await
                {
                    Ok(answer) => live_display::SessionViewerResizeOutcome::Ok(answer),
                    Err(error) => {
                        live_display::SessionViewerResizeOutcome::Err(upstream_failure(error))
                    }
                },
            )
        }
        RpcRequest::SessionViewerResize(request) => {
            let outcome = if let (ServerMode::Host(host), Some(peer)) =
                (&state.mode, authorization.starting_device())
            {
                host.viewer_resize(peer, request).await
            } else {
                Err(RpcFailure::new(
                    "OperationUnsupported",
                    "Viewer resize requests require an authenticated peer and a native holder.",
                ))
            };
            RpcResponse::SessionViewerResize(match outcome {
                Ok(value) => live_display::SessionViewerResizeOutcome::Ok(value),
                Err(error) => live_display::SessionViewerResizeOutcome::Err(error),
            })
        }
        RpcRequest::SessionPrepare(request) => {
            let outcome = match (&state.mode, state.rpc_surface) {
                (ServerMode::Brain(brain), RpcSurface::Lan) => brain
                    .upstream
                    .prepare_streamed_launch(
                        &request.game_id,
                        request.host.as_deref(),
                        upstreams::StreamedLaunch {
                            runner_id: None,
                            launch: request.launch,
                        },
                    )
                    .await
                    .map(game_routes::SelectedGameLaunchOutcome::Ok)
                    .unwrap_or_else(|error| {
                        game_routes::SelectedGameLaunchOutcome::Err(upstream_failure(error))
                    }),
                (ServerMode::Host(host), RpcSurface::Lan) => host
                    .clone()
                    .for_starting_device(authorization.starting_device())
                    .prepare_for_launch(
                        &request.game_id,
                        authorization.person_public_key(host.owner_public_key().as_deref()),
                        request.viewer_display,
                        request.launch,
                    )
                    .await
                    .map(game_routes::SelectedGameLaunchOutcome::Ok)
                    .unwrap_or_else(game_routes::SelectedGameLaunchOutcome::Err),
                (ServerMode::Brain(_), RpcSurface::LocalControl)
                | (ServerMode::Host(_), RpcSurface::LocalControl) => {
                    game_routes::SelectedGameLaunchOutcome::Err(RpcFailure::new(
                        "OperationUnsupported",
                        "session prepare is unavailable on the local control listener",
                    ))
                }
            };
            RpcResponse::SessionPrepare(outcome)
        }
        RpcRequest::SessionStreamPlay(request) => RpcResponse::SessionStreamPlay(
            stream_play::registration::register(state, authorization, &request).await,
        ),
        RpcRequest::SessionNetplay(request) => RpcResponse::SessionNetplay(
            netplay::holder::register(state, authorization, &request).await,
        ),
        RpcRequest::InvitesNetplay(request) => {
            RpcResponse::InvitesNetplay(netplay::receiver::start(state, &request).await)
        }
        RpcRequest::InvitesList(_) => RpcResponse::InvitesList(invites::device::list(state).await),
        RpcRequest::InvitesStreamPlay(request) => {
            RpcResponse::InvitesStreamPlay(invites::device::stream_play(state, &request).await)
        }
        RpcRequest::InvitesDismiss(request) => {
            RpcResponse::InvitesDismiss(invites::device::dismiss(state, &request))
        }
        RpcRequest::SessionEvents(_) => {
            RpcResponse::SessionStatus(SessionStatusOutcome::Err(RpcFailure::new(
                "OperationUnsupported",
                "session events require the peer session-events stream",
            )))
        }
        RpcRequest::SessionStatus(_)
            if matches!(state.mode, ServerMode::Brain(_))
                && matches!(authorization, authorization::AuthorizationContext::Peer(_)) =>
        {
            RpcResponse::SessionStatus(SessionStatusOutcome::Err(RpcFailure::new(
                "NoActiveSession",
                "This device holds no local game session.",
            )))
        }
        RpcRequest::SessionStatus(_)
            if matches!(state.mode, ServerMode::Brain(_))
                && android_local_sessions().is_some_and(|s| s.active().is_some()) =>
        {
            let session = android_local_sessions()
                .and_then(|s| s.active())
                .expect("checked");
            RpcResponse::SessionStatus(SessionStatusOutcome::Ok(android_session_status(session)))
        }
        RpcRequest::SessionStatus(_) => {
            let (outcome, recovered_overlay_intent) = match (&state.mode, state.rpc_surface) {
                (ServerMode::Brain(brain), RpcSurface::Lan) => (
                    session_status_outcome(brain.upstream.session_status().await),
                    None,
                ),
                (ServerMode::Host(host), RpcSurface::LocalControl) => {
                    return Ok(RpcResponse::SessionStatus(state.correlate_overlay_status(
                        host_session_status_outcome(host.session_control_status().await),
                    )));
                }
                (ServerMode::Host(host), RpcSurface::Lan) => {
                    let observer = state.clone();
                    let observed_host = host.clone();
                    let caller = local_launch_caller(state, authorization)
                        .ok()
                        .map(str::to_owned);
                    let person = authorization
                        .person_public_key(host.owner_public_key().as_deref())
                        .map(str::to_owned);
                    let observed_caller = caller.clone();
                    let observed_person = person.clone();
                    // Classify this authenticated caller before entering native
                    // authority; the copied reservation snapshot holds no lock.
                    let has_owned_pending = caller.as_deref().is_some_and(|caller| {
                        host.pending_launches(caller, person.as_deref()).is_some()
                    });
                    let outcome = host
                        .observe_session_status(has_owned_pending, move |status, ownership, handoff, recovered| {
                            let mut outcome = host_session_status_outcome(Ok(status));
                            if let SessionStatusOutcome::Ok(status) = &mut outcome {
                                if let Some(active) = &mut status.active {
                                    active.focus_ownership = ownership;
                                    active.initial_handoff = handoff;
                                    if let Err(failure) = observed_host.describe_active_session_players(active) {
                                        status.observation_failure = Some(failure);
                                    }
                                }
                            }
                            let pending = observed_caller.as_deref().and_then(|caller| observed_host.pending_launches(caller, observed_person.as_deref()));
                            let outcome = with_pending_launches(outcome, pending);
                            if matches!(&outcome, SessionStatusOutcome::Ok(status) if status.observation_failure.is_some()) {
                                return outcome;
                            }
                            // Local snapshot, restart intent and native Home/Return
                            // publication share the exact-session transition lock.
                            observer.record_recovered_overlay_intent(recovered);
                            observer.correlate_overlay_status(outcome)
                        })
                        .await
                        .unwrap_or_else(|failure| {
                            // Busy/unavailable observation publishes owned identities
                            // independently, with no Home correlation or effects.
                            let pending = caller.as_deref().and_then(|caller| host.pending_launches(caller, person.as_deref()));
                            with_pending_launches(host_session_status_outcome(Err(failure)), pending)
                        });
                    // Only exact liveness, journal facts and Home correlation
                    // run under transition authority. Presentation enrichment
                    // may be slow, but cannot publish or reconcile an old fact.
                    let presentation_host = host.clone();
                    let outcome = tokio::task::spawn_blocking(move || {
                        let mut outcome = outcome;
                        if let SessionStatusOutcome::Ok(status) = &mut outcome {
                            if status.observation_failure.is_none() {
                                if let Some(active) = &mut status.active {
                                    if let Err(failure) =
                                        presentation_host.describe_active_session_catalog(active)
                                    {
                                        status.observation_failure = Some(failure);
                                    }
                                    if status.overlay.as_ref().is_some_and(|overlay| {
                                        overlay.launch_id == active.launch_id
                                    }) {
                                        status.overlay = Some(active.clone());
                                    }
                                }
                            }
                        }
                        outcome
                    })
                    .await
                    .unwrap_or_else(|error| {
                        SessionStatusOutcome::Err(RpcFailure::new(
                            "HostControlFailed",
                            format!("status presentation worker failed: {error}"),
                        ))
                    });
                    return Ok(RpcResponse::SessionStatus(outcome));
                }
                (ServerMode::Brain(brain), RpcSurface::LocalControl) => (
                    session_status_outcome(brain.upstream.session_status().await),
                    None,
                ),
            };
            state.record_recovered_overlay_intent(recovered_overlay_intent);
            RpcResponse::SessionStatus(state.correlate_overlay_status(outcome))
        }
        RpcRequest::SessionControls(request) => RpcResponse::SessionControls(match &state.mode {
            ServerMode::Host(host) => host
                .session_controls(&request.launch_id)
                .await
                .map(SessionControlsOutcome::Ok)
                .unwrap_or_else(SessionControlsOutcome::Err),
            ServerMode::Brain(brain) => brain.upstream.session_controls(&request.launch_id).await,
        }),
        RpcRequest::SessionControlInvoke(request) => {
            RpcResponse::SessionControlInvoke(match &state.mode {
                ServerMode::Host(host) => host.invoke_session_control(request).await,
                ServerMode::Brain(brain) => brain.upstream.invoke_session_control(request).await,
            })
        }
        RpcRequest::SessionEnd(request)
            if matches!(state.mode, ServerMode::Brain(_))
                && android_local_sessions().is_some_and(|s| s.active().is_some()) =>
        {
            let sessions = android_local_sessions().expect("checked");
            RpcResponse::SessionEnd(android_end(sessions, request.expected_launch_id.as_deref()))
        }
        RpcRequest::SessionEnd(request) => {
            let outcome = match (&state.mode, state.rpc_surface) {
                (ServerMode::Brain(brain), RpcSurface::Lan) => session_stop_outcome(
                    brain
                        .upstream
                        .session_stop(
                            request.expected_launch_id.as_deref(),
                            request.force.unwrap_or(false),
                        )
                        .await,
                ),
                (ServerMode::Host(host), RpcSurface::Lan)
                | (ServerMode::Host(host), RpcSurface::LocalControl) => {
                    if request.expected_launch_id.is_none()
                        && state.rpc_surface == RpcSurface::LocalControl
                    {
                        let result = host.resolve_ended_session().await;
                        let resolved_id = match &result {
                            Ok(host::control::HostSessionStop::Completed { launch_id }) => {
                                Some(launch_id.clone())
                            }
                            _ => None,
                        };
                        let outcome = host_session_stop_outcome(result);
                        if let Some(launch_id) = resolved_id {
                            reconcile_stop_overlay_intent(
                                &state.overlay_intent,
                                Some(&launch_id),
                                &outcome,
                            );
                        }
                        return Ok(RpcResponse::SessionEnd(outcome));
                    }
                    let outcome = request
                        .expected_launch_id
                        .as_deref()
                        .ok_or_else(|| {
                            RpcFailure::new(
                                "ExpectedLaunchIdRequired",
                                "expectedLaunchId is required for exact host stop",
                            )
                        })
                        .map(|expected| expected.to_owned());
                    let outcome = match outcome {
                        Ok(expected) => {
                            let observer = state.clone();
                            let observed_id = expected.clone();
                            host.observe_session_stop(&expected, move |change| {
                                let outcome = host_session_stop_outcome(Ok(change));
                                reconcile_stop_overlay_intent(
                                    &observer.overlay_intent,
                                    Some(&observed_id),
                                    &outcome,
                                );
                                outcome
                            })
                            .await
                            .unwrap_or_else(|failure| host_session_stop_outcome(Err(failure)))
                        }
                        Err(failure) => SessionEndOutcome::Err(failure),
                    };
                    return Ok(RpcResponse::SessionEnd(outcome));
                }
                (ServerMode::Brain(brain), RpcSurface::LocalControl) => session_stop_outcome(
                    brain
                        .upstream
                        .session_stop(
                            request.expected_launch_id.as_deref(),
                            request.force.unwrap_or(false),
                        )
                        .await,
                ),
            };
            reconcile_stop_overlay_intent(
                &state.overlay_intent,
                request.expected_launch_id.as_deref(),
                &outcome,
            );
            RpcResponse::SessionEnd(outcome)
        }
        RpcRequest::SessionViewer(request) => {
            let result = match &state.mode {
                ServerMode::Brain(brain) if cfg!(target_os = "android") => {
                    brain
                        .upstream
                        .session_viewer(&request.expected_launch_id, request.action)
                        .await
                }
                _ => Err(upstreams::UpstreamError::Failure(
                    "Local viewer control is unavailable".into(),
                    None,
                )),
            };
            let outcome = match result {
                Ok(()) => {
                    state.clear_overlay_intent(Some(&request.expected_launch_id));
                    SessionViewerOutcome::Ok
                }
                Err(error) => SessionViewerOutcome::Err(upstream_failure(error)),
            };
            RpcResponse::SessionViewer(outcome)
        }
        RpcRequest::SessionLeave(request)
            if matches!(state.mode, ServerMode::Brain(_))
                && android_local_sessions().is_some_and(|s| s.active().is_some()) =>
        {
            let sessions = android_local_sessions().expect("checked");
            RpcResponse::SessionLeave(android_freeze(
                sessions,
                request.expected_launch_id.as_deref(),
            ))
        }
        RpcRequest::SessionLeave(request) => {
            if cfg!(target_os = "android") {
                if let ServerMode::Brain(brain) = &state.mode {
                    let outcome = session_freeze_outcome(
                        brain
                            .upstream
                            .session_leave_live(request.expected_launch_id.as_deref())
                            .await,
                    );
                    state.reconcile_freeze_overlay_intent(
                        request.expected_launch_id.as_deref(),
                        &outcome,
                    );
                    return Ok(RpcResponse::SessionLeave(outcome));
                }
            }
            let outcome = match (&state.mode, state.rpc_surface) {
                (ServerMode::Brain(brain), RpcSurface::Lan) => session_freeze_outcome(
                    brain
                        .upstream
                        .session_freeze(request.expected_launch_id.as_deref())
                        .await,
                ),
                (ServerMode::Host(host), RpcSurface::Lan)
                | (ServerMode::Host(host), RpcSurface::LocalControl) => {
                    let outcome =
                        match exact_host_launch_id(request.expected_launch_id.as_deref(), "freeze")
                        {
                            Ok(expected) => {
                                let observer = state.clone();
                                let observed_id = expected.clone();
                                host.observe_session_freeze(
                                    &expected,
                                    request_arrived.into_std(),
                                    move |change| {
                                        let outcome = host_session_freeze_outcome(
                                            Ok(change),
                                            SessionFreezerState::Frozen,
                                        );
                                        observer.reconcile_freeze_overlay_intent(
                                            Some(&observed_id),
                                            &outcome,
                                        );
                                        outcome
                                    },
                                )
                                .await
                                .unwrap_or_else(|failure| {
                                    host_session_freeze_outcome(
                                        Err(failure),
                                        SessionFreezerState::Frozen,
                                    )
                                })
                            }
                            Err(failure) => SessionTransitionOutcome::Err(failure),
                        };
                    return Ok(RpcResponse::SessionLeave(outcome));
                }
                (ServerMode::Brain(brain), RpcSurface::LocalControl) => session_freeze_outcome(
                    brain
                        .upstream
                        .session_freeze(request.expected_launch_id.as_deref())
                        .await,
                ),
            };
            state.reconcile_freeze_overlay_intent(request.expected_launch_id.as_deref(), &outcome);
            RpcResponse::SessionLeave(outcome)
        }
        RpcRequest::SessionResume(request)
            if matches!(state.mode, ServerMode::Brain(_))
                && android_local_sessions().is_some_and(|s| s.active().is_some()) =>
        {
            let sessions = android_local_sessions().expect("checked");
            RpcResponse::SessionResume(android_thaw(
                sessions,
                request.expected_launch_id.as_deref(),
            ))
        }
        RpcRequest::SessionResume(request) => {
            if cfg!(target_os = "android") {
                if let ServerMode::Brain(brain) = &state.mode {
                    let outcome = session_freeze_outcome(
                        brain
                            .upstream
                            .session_resume_live(request.expected_launch_id.as_deref())
                            .await,
                    );
                    state.reconcile_thaw_overlay_intent(
                        request.expected_launch_id.as_deref(),
                        &outcome,
                    );
                    return Ok(RpcResponse::SessionResume(outcome));
                }
            }
            let outcome = match (&state.mode, state.rpc_surface) {
                (ServerMode::Brain(brain), RpcSurface::Lan) => session_freeze_outcome(
                    brain
                        .upstream
                        .session_thaw(request.expected_launch_id.as_deref())
                        .await,
                ),
                (ServerMode::Host(host), RpcSurface::Lan)
                | (ServerMode::Host(host), RpcSurface::LocalControl) => {
                    let outcome =
                        match exact_host_launch_id(request.expected_launch_id.as_deref(), "thaw") {
                            Ok(expected) => {
                                let observer = state.clone();
                                let observed_id = expected.clone();
                                host.observe_session_thaw(&expected, move |change| {
                                    let outcome = host_session_freeze_outcome(
                                        Ok(change),
                                        SessionFreezerState::Running,
                                    );
                                    observer.reconcile_thaw_overlay_intent(
                                        Some(&observed_id),
                                        &outcome,
                                    );
                                    outcome
                                })
                                .await
                                .unwrap_or_else(|failure| {
                                    host_session_freeze_outcome(
                                        Err(failure),
                                        SessionFreezerState::Running,
                                    )
                                })
                            }
                            Err(failure) => SessionTransitionOutcome::Err(failure),
                        };
                    return Ok(RpcResponse::SessionResume(outcome));
                }
                (ServerMode::Brain(brain), RpcSurface::LocalControl) => session_freeze_outcome(
                    brain
                        .upstream
                        .session_thaw(request.expected_launch_id.as_deref())
                        .await,
                ),
            };
            state.reconcile_thaw_overlay_intent(request.expected_launch_id.as_deref(), &outcome);
            RpcResponse::SessionResume(outcome)
        }
        RpcRequest::SourceStatus(request) => {
            let outcome = match (&state.mode, state.rpc_surface) {
                (ServerMode::Brain(brain), RpcSurface::Lan) => source_status_outcome(
                    brain
                        .upstream
                        .source_status(&request.device_public_key)
                        .await,
                ),
                (ServerMode::Host(host), RpcSurface::Lan)
                | (ServerMode::Host(host), RpcSurface::LocalControl) => host
                    .source_status(&request.device_public_key)
                    .await
                    .map(SourceStatusOutcome::Ok)
                    .unwrap_or_else(SourceStatusOutcome::Err),
                (ServerMode::Brain(_), RpcSurface::LocalControl) => {
                    SourceStatusOutcome::Err(RpcFailure::new(
                        "SourceStatusUnsupported",
                        "source status is unavailable on this listener",
                    ))
                }
            };
            RpcResponse::SourceStatus(outcome)
        }
        RpcRequest::LocalGamesList(_) => match &state.mode {
            ServerMode::Brain(brain) => RpcResponse::LocalGamesList(
                brain_local_games(brain, &brain.config_snapshot.reload())
                    .map(LocalGamesListOutcome::Ok)
                    .unwrap_or_else(LocalGamesListOutcome::Err),
            ),
            ServerMode::Host(host) => RpcResponse::LocalGamesList(
                host.local_games()
                    .await
                    .map(LocalGamesListOutcome::Ok)
                    .unwrap_or_else(LocalGamesListOutcome::Err),
            ),
        },
        RpcRequest::DisplaySwap(_) => {
            use host::display_placement::DisplaySwapOutcome;
            let result = match (&state.mode, state.rpc_surface) {
                (ServerMode::Host(host), RpcSurface::LocalControl) => host.swap_displays().await,
                _ => Err("display swap requires the machine-local control socket".into()),
            };
            RpcResponse::DisplaySwap(match result {
                Ok(()) => DisplaySwapOutcome::Ok,
                Err(message) => {
                    DisplaySwapOutcome::Err(RpcFailure::new("PlacementFailed", message))
                }
            })
        }
        RpcRequest::DisplayIdle(_) => {
            use host::display_placement::DisplayIdleOutcome;
            let result = match &state.mode {
                ServerMode::Host(host) => host.idle_displays().await,
                _ => Err("display power requires a local host".into()),
            };
            RpcResponse::DisplayIdle(match result {
                Ok(()) => DisplayIdleOutcome::Ok,
                Err(message) => {
                    DisplayIdleOutcome::Err(RpcFailure::new("PlacementFailed", message))
                }
            })
        }
        RpcRequest::DisplayWake(_) => {
            use host::display_placement::DisplayWakeOutcome;
            let result = match &state.mode {
                ServerMode::Host(host) => host.wake_displays().await,
                _ => Err("display power requires a local host".into()),
            };
            RpcResponse::DisplayWake(match result {
                Ok(()) => DisplayWakeOutcome::Ok,
                Err(message) => {
                    eprintln!("korrid: PlacementFailed {{ reason: {message} }}");
                    DisplayWakeOutcome::Err(RpcFailure::new("PlacementFailed", message))
                }
            })
        }
        RpcRequest::SurfaceDisplays(request) => {
            use host::display_placement::{surface_windows, SurfaceDisplaysOutcome};
            let result = match &state.mode {
                ServerMode::Host(host) => host.surface_displays(request).await.map(|p| p.windows),
                // A brain places nothing: both panes share window 0.
                ServerMode::Brain(_) => Ok(surface_windows(request.panes.as_ref(), None)),
            };
            RpcResponse::SurfaceDisplays(match result {
                Ok(windows) => SurfaceDisplaysOutcome::Ok(windows),
                Err(message) => {
                    eprintln!("korrid: PlacementFailed {{ reason: {message} }}");
                    SurfaceDisplaysOutcome::Err(RpcFailure::new("PlacementFailed", message))
                }
            })
        }
        RpcRequest::SurfaceModel(request) => RpcResponse::SurfaceModel(match &state.surfaces {
            None => surface::SurfaceModelOutcome::Err(surface::surface_unavailable()),
            Some(hub) => match hub.model(&request.surface_id) {
                Ok(model) => surface::SurfaceModelOutcome::Ok(Box::new(model)),
                Err(failure) => surface::SurfaceModelOutcome::Err(failure),
            },
        }),
        RpcRequest::SurfaceRequest(request) => RpcResponse::SurfaceRequest(surface_accepted(
            state
                .surfaces
                .as_ref()
                .ok_or_else(surface::surface_unavailable)
                .and_then(|hub| hub.request(&request.surface_id, request.request)),
        )),
        RpcRequest::SurfaceDeclare(request) => RpcResponse::SurfaceDeclare(surface_accepted(
            state
                .surfaces
                .as_ref()
                .ok_or_else(surface::surface_unavailable)
                .and_then(|hub| {
                    hub.declare(&request.surface_id, request.preferences, request.panes)
                }),
        )),
        RpcRequest::SurfacePreferences(request) => RpcResponse::SurfacePreferences(
            match state
                .surfaces
                .as_ref()
                .ok_or_else(surface::surface_unavailable)
                .and_then(|hub| hub.preferences(&request.surface_id))
            {
                Ok(values) => surface::SurfacePreferencesOutcome::Ok(values),
                Err(failure) => surface::SurfacePreferencesOutcome::Err(failure),
            },
        ),
        RpcRequest::Health(_) => RpcResponse::Health(HealthOutcome::Ok(Health {
            version: VERSION.into(),
        })),
        RpcRequest::LibraryFoldersSnapshot(_) => {
            RpcResponse::LibraryFoldersSnapshot(match state.local_library() {
                Some(library) => LibraryFoldersSnapshotOutcome::Ok(discovery_snapshot(
                    library.discovery.snapshot(),
                )),
                None => LibraryFoldersSnapshotOutcome::Err(library_unavailable("discovery")),
            })
        }
        RpcRequest::LibraryFolderAdd(request) => {
            RpcResponse::LibraryFolderAdd(discovery_mutation(state, authorization, |discovery| {
                discovery.pair(&request.receipt, &request.system)
            }))
        }
        RpcRequest::LibraryFolderChange(request) => RpcResponse::LibraryFolderChange(
            discovery_mutation(state, authorization, |discovery| {
                discovery.change(&request.folder, &request.system)
            }),
        ),
        RpcRequest::LibraryFolderRemove(request) => RpcResponse::LibraryFolderRemove(
            discovery_mutation(state, authorization, |discovery| {
                discovery.unpair(&request.folder)
            }),
        ),
        RpcRequest::AttentionList(_) => {
            RpcResponse::AttentionList(attention_operation(state, |discovery| {
                discovery.attention()
            }))
        }
        RpcRequest::AttentionAssign(request) => {
            RpcResponse::AttentionAssign(attention_operation(state, |discovery| {
                discovery.assign(&request.item, &request.system)
            }))
        }
        RpcRequest::AttentionIgnore(request) => {
            RpcResponse::AttentionIgnore(attention_operation(state, |discovery| {
                discovery.ignore(&request.item)
            }))
        }
        RpcRequest::LibraryFoldersRescan(_) => {
            RpcResponse::LibraryFoldersRescan(match state.local_library() {
                Some(library) => LibraryFoldersSnapshotOutcome::Ok(discovery_snapshot(
                    library.discovery.rescan(),
                )),
                None => LibraryFoldersSnapshotOutcome::Err(library_unavailable("discovery")),
            })
        }
        RpcRequest::SettingsSnapshot(_) => match &state.mode {
            ServerMode::Brain(brain) => RpcResponse::SettingsSnapshot(
                config::settings::read_with_registry_source(
                    &brain.local_storage_root,
                    &brain.registry_source,
                )
                .and_then(|readable| settings_snapshot(readable, &brain.private_state_root))
                .map(SettingsSnapshotOutcome::Ok)
                .unwrap_or_else(|error| SettingsSnapshotOutcome::Err(settings_failure(error))),
            ),
            ServerMode::Host(host) if cli::settings_caller_allowed(state, authorization) => {
                RpcResponse::SettingsSnapshot(
                    host.settings_snapshot()
                        .await
                        .map(SettingsSnapshotOutcome::Ok)
                        .unwrap_or_else(SettingsSnapshotOutcome::Err),
                )
            }
            ServerMode::Host(_) => RpcResponse::SettingsSnapshot(SettingsSnapshotOutcome::Err(
                local_settings_required(),
            )),
        },
        RpcRequest::SettingsUpdate(request)
            if request.setting_id == stream_play::person_name::SETTING_ID =>
        {
            RpcResponse::SettingsUpdate(
                stream_play::person_name::device::update(state, authorization, &request).await,
            )
        }
        RpcRequest::SettingsUpdate(request) => match &state.mode {
            ServerMode::Brain(brain) => {
                // Brain mode has no authoritative local session transition lock.
                // Do not let its general settings writer bypass the idle gate.
                if request.setting_id == config::settings::PLAYER_COUNT_SETTING_ID {
                    return Ok(RpcResponse::SettingsUpdate(SettingsUpdateOutcome::Err(
                        RpcFailure::new(
                            "HostRecoveryBlocked",
                            "local session authority is unavailable for player count changes",
                        ),
                    )));
                }
                let change = config::settings::parse_change(&request.setting_id, request.value);
                let outcome = change.and_then(|change| {
                    config::settings::update_with_registry_source(
                        &brain.local_storage_root,
                        &brain.private_state_root,
                        &brain.settings_write_lock,
                        &request.expected_revision,
                        change,
                        &brain.registry_source,
                    )
                });
                if outcome.is_ok() {
                    brain.config_snapshot.reload();
                    if let Some(wake) = &state.federation_wake {
                        let _ = wake.wake();
                    }
                }
                RpcResponse::SettingsUpdate(
                    outcome
                        .and_then(|readable| settings_snapshot(readable, &brain.private_state_root))
                        .map(SettingsUpdateOutcome::Ok)
                        .unwrap_or_else(|error| {
                            SettingsUpdateOutcome::Err(settings_failure(error))
                        }),
                )
            }
            ServerMode::Host(host)
                if cli::settings_write_allowed(state, authorization, &request.setting_id) =>
            {
                RpcResponse::SettingsUpdate(
                    host.update_settings(request)
                        .await
                        .map(SettingsUpdateOutcome::Ok)
                        .unwrap_or_else(SettingsUpdateOutcome::Err),
                )
            }
            ServerMode::Host(_) => {
                RpcResponse::SettingsUpdate(SettingsUpdateOutcome::Err(local_settings_required()))
            }
        },
        // ADR 0034: a plugin's secret is set wherever the plugin runs, so
        // both modes answer.
        RpcRequest::CredentialSet(request) => RpcResponse::CredentialSet(set_plugin_credential(
            state,
            &request.plugin_id,
            Some(&request.token),
        )),
        RpcRequest::CredentialClear(request) => {
            RpcResponse::CredentialClear(set_plugin_credential(state, &request.plugin_id, None))
        }
        RpcRequest::IdentityStatus(_) => {
            let outcome = match &state.identity_switch {
                Some(coordinator) => coordinator
                    .status_snapshot()
                    .map(|identity| {
                        IdentityStatusOutcome::Ok(IdentityStatus {
                            identity,
                            can_switch_identity: true,
                        })
                    })
                    .unwrap_or_else(|message| {
                        IdentityStatusOutcome::Err(identity_failure(message))
                    }),
                None => match &state.federation {
                    Some(directory) => match directory.identity_state() {
                        Ok(identity)
                            if !matches!(identity, identity::IdentityState::Invalid { .. }) =>
                        {
                            IdentityStatusOutcome::Ok(IdentityStatus {
                                identity,
                                can_switch_identity: false,
                            })
                        }
                        _ => IdentityStatusOutcome::Err(RpcFailure::new(
                            "IdentityUnavailable",
                            "Device identity is unavailable. Try again.",
                        )),
                    },
                    None => IdentityStatusOutcome::Err(identity_unavailable()),
                },
            };
            RpcResponse::IdentityStatus(outcome)
        }
        RpcRequest::OwnerBindingSnapshot(_) => {
            RpcResponse::OwnerBindingSnapshot(owner_binding_snapshot(state))
        }
        RpcRequest::OwnerBindingStart(_) => {
            let outcome = match &state.owner_binding {
                Some(coordinator) => match coordinator.request(state.private_state_root()) {
                    Ok(()) => owner_binding_snapshot(state),
                    Err(message) => {
                        OwnerBindingOutcome::Err(RpcFailure::new("OwnerBindingFailed", message))
                    }
                },
                None => OwnerBindingOutcome::Err(identity_unavailable()),
            };
            RpcResponse::OwnerBindingStart(outcome)
        }
        RpcRequest::IdentityWordsSwitch(request) => {
            let outcome = match &state.identity_switch {
                Some(coordinator) => {
                    let coordinator = Arc::clone(coordinator);
                    let result = tokio::spawn(async move {
                        let result = coordinator
                            .switch(
                                identity_switch::ReplacementIdentity::Words {
                                    words: zeroize::Zeroizing::new(request.words.clone()),
                                },
                                request.current_owner_bunker_uri.as_deref(),
                                request.data_disposition.into(),
                                request.trust_loss_confirmed,
                            )
                            .await;
                        schedule_identity_restart();
                        result
                    })
                    .await
                    .map_err(|_| "Identity-switch worker failed".to_owned())
                    .and_then(|result| result);
                    result
                        .map(|owner_public_key| {
                            IdentitySwitchOutcome::Ok(IdentitySwitchCompleted { owner_public_key })
                        })
                        .unwrap_or_else(|message| {
                            IdentitySwitchOutcome::Err(identity_failure(message))
                        })
                }
                None => IdentitySwitchOutcome::Err(identity_unavailable()),
            };
            RpcResponse::IdentityWordsSwitch(outcome)
        }
        RpcRequest::IdentityNip46Switch(request) => {
            let outcome = match &state.identity_switch {
                Some(coordinator) => {
                    let coordinator = Arc::clone(coordinator);
                    let result = tokio::spawn(async move {
                        let result = coordinator
                            .switch(
                                identity_switch::ReplacementIdentity::Nip46 {
                                    bunker_uri: request.bunker_uri,
                                },
                                None,
                                request.data_disposition.into(),
                                request.trust_loss_confirmed,
                            )
                            .await;
                        schedule_identity_restart();
                        result
                    })
                    .await
                    .map_err(|_| "Identity-switch worker failed".to_owned())
                    .and_then(|result| result);
                    result
                        .map(|owner_public_key| {
                            IdentitySwitchOutcome::Ok(IdentitySwitchCompleted { owner_public_key })
                        })
                        .unwrap_or_else(|message| {
                            IdentitySwitchOutcome::Err(identity_failure(message))
                        })
                }
                None => IdentitySwitchOutcome::Err(identity_unavailable()),
            };
            RpcResponse::IdentityNip46Switch(outcome)
        }
        RpcRequest::JoinStart(_) => RpcResponse::JoinStart(match &state.join {
            Some(join) => join_outcome(join.start().await),
            None => join::JoinOutcome::Err(identity_unavailable()),
        }),
        RpcRequest::JoinEnter(request) => RpcResponse::JoinEnter(match &state.join {
            Some(join) => join_outcome(
                join.enter(
                    &request.code,
                    request.current_words.as_deref(),
                    request.trust_loss_confirmed,
                    joining_device(state).await,
                )
                .await,
            ),
            None => join::JoinOutcome::Err(identity_unavailable()),
        }),
        RpcRequest::JoinStatus(_) => RpcResponse::JoinStatus(match &state.join {
            Some(join) => join::JoinOutcome::Ok(join.status()),
            None => join::JoinOutcome::Err(identity_unavailable()),
        }),
        RpcRequest::JoinAccept(request) => RpcResponse::JoinAccept(match &state.join {
            Some(join) => join_outcome(join.decide(request.accept).await),
            None => join::JoinOutcome::Err(identity_unavailable()),
        }),
        RpcRequest::PluginPublishers(request) => RpcResponse::PluginPublishers(
            (plugin_admin_call(
                state,
                PluginAdminRequest::Publishers(request),
                |r| match r {
                    PluginAdminResponse::Publishers(payload) => Some(payload),
                    _ => None,
                },
            )
            .await)
                .map(PluginPublishersOutcome::Ok)
                .unwrap_or_else(PluginPublishersOutcome::Err),
        ),
        RpcRequest::PluginTrustPublisher(request) => RpcResponse::PluginTrustPublisher(
            (plugin_admin_call(state, PluginAdminRequest::TrustPublisher(request), applied).await)
                .map(PluginChangeOutcome::Ok)
                .unwrap_or_else(PluginChangeOutcome::Err),
        ),
        RpcRequest::PluginRevokePublisher(request) => RpcResponse::PluginRevokePublisher(
            (plugin_admin_call(state, PluginAdminRequest::RevokePublisher(request), applied).await)
                .map(PluginChangeOutcome::Ok)
                .unwrap_or_else(PluginChangeOutcome::Err),
        ),
        RpcRequest::PluginArchiveBegin(request) => RpcResponse::PluginArchiveBegin(
            (match &state.plugin_admin {
                Some(socket) => {
                    socket
                        .begin_archive(state.private_state_root(), request)
                        .await
                }
                None => Err(plugin_repositories::not_configured()),
            })
            .map(PluginArchiveBeginOutcome::Ok)
            .unwrap_or_else(PluginArchiveBeginOutcome::Err),
        ),
        RpcRequest::PluginArchiveChunk(request) => RpcResponse::PluginArchiveChunk(
            (match &state.plugin_admin {
                Some(socket) => socket.chunk_archive(request).await,
                None => Err(plugin_repositories::not_configured()),
            })
            .map(PluginChangeOutcome::Ok)
            .unwrap_or_else(PluginChangeOutcome::Err),
        ),
        RpcRequest::PluginArchiveFinish(request) => RpcResponse::PluginArchiveFinish(
            (match &state.plugin_admin {
                Some(socket) => socket.finish_archive(request).await,
                None => Err(plugin_repositories::not_configured()),
            })
            .map(PluginChangeOutcome::Ok)
            .unwrap_or_else(PluginChangeOutcome::Err),
        ),
        RpcRequest::PluginArchiveInspect(request) => RpcResponse::PluginArchiveInspect(
            (match &state.plugin_admin {
                Some(socket) => socket
                    .use_archive(&request.upload_id, None)
                    .await
                    .and_then(|r| match r {
                        PluginAdminResponse::Inspection(payload) => Ok(payload),
                        _ => Err(plugin_repositories::wrong_response()),
                    }),
                None => Err(plugin_repositories::not_configured()),
            })
            .map(PluginInspectOutcome::Ok)
            .unwrap_or_else(PluginInspectOutcome::Err),
        ),
        RpcRequest::PluginArchiveInstall(request) => RpcResponse::PluginArchiveInstall(
            (match &state.plugin_admin {
                Some(socket) => socket
                    .use_archive(&request.upload_id, Some(request.approval))
                    .await
                    .and_then(|r| (applied)(r).ok_or_else(plugin_repositories::wrong_response)),
                None => Err(plugin_repositories::not_configured()),
            })
            .map(PluginChangeOutcome::Ok)
            .unwrap_or_else(PluginChangeOutcome::Err),
        ),
        RpcRequest::PluginRepositories(request) => RpcResponse::PluginRepositories(
            plugin_admin_call(
                state,
                PluginAdminRequest::Repositories(request),
                |r| match r {
                    PluginAdminResponse::Repositories(payload) => Some(payload),
                    _ => None,
                },
            )
            .await
            .map(PluginRepositoriesOutcome::Ok)
            .unwrap_or_else(PluginRepositoriesOutcome::Err),
        ),
        RpcRequest::PluginRepositoryAdd(request) => RpcResponse::PluginRepositoryAdd(
            plugin_admin_call(
                state,
                PluginAdminRequest::RepositoryAdd(request),
                |r| match r {
                    PluginAdminResponse::RepositoryAdded(payload) => Some(payload),
                    _ => None,
                },
            )
            .await
            .map(PluginRepositoryAddOutcome::Ok)
            .unwrap_or_else(PluginRepositoryAddOutcome::Err),
        ),
        RpcRequest::PluginRepositoryRemove(request) => RpcResponse::PluginRepositoryRemove(
            plugin_admin_call(
                state,
                PluginAdminRequest::RepositoryRemove(request),
                |r| match r {
                    PluginAdminResponse::RepositoryRemoved(payload) => Some(payload),
                    _ => None,
                },
            )
            .await
            .map(PluginRepositoryRemoveOutcome::Ok)
            .unwrap_or_else(PluginRepositoryRemoveOutcome::Err),
        ),
        RpcRequest::PluginCatalog(request) => RpcResponse::PluginCatalog(
            plugin_admin_call(state, PluginAdminRequest::Catalog(request), |r| match r {
                PluginAdminResponse::Catalog(payload) => Some(payload),
                _ => None,
            })
            .await
            .map(PluginCatalogOutcome::Ok)
            .unwrap_or_else(PluginCatalogOutcome::Err),
        ),
        RpcRequest::PluginInspect(request) => RpcResponse::PluginInspect(
            plugin_admin_call(state, PluginAdminRequest::Inspect(request), |r| match r {
                PluginAdminResponse::Inspection(payload) => Some(payload),
                _ => None,
            })
            .await
            .map(PluginInspectOutcome::Ok)
            .unwrap_or_else(PluginInspectOutcome::Err),
        ),
        RpcRequest::PluginInstall(request) => RpcResponse::PluginInstall(
            plugin_admin_call(state, PluginAdminRequest::Install(request), applied)
                .await
                .map(PluginChangeOutcome::Ok)
                .unwrap_or_else(PluginChangeOutcome::Err),
        ),
        RpcRequest::PluginUpdate(request) => RpcResponse::PluginUpdate(
            plugin_admin_call(state, PluginAdminRequest::Update(request), applied)
                .await
                .map(PluginChangeOutcome::Ok)
                .unwrap_or_else(PluginChangeOutcome::Err),
        ),
        RpcRequest::PluginSetEnabled(request) => RpcResponse::PluginSetEnabled(
            plugin_admin_call(state, PluginAdminRequest::SetEnabled(request), applied)
                .await
                .map(PluginChangeOutcome::Ok)
                .unwrap_or_else(PluginChangeOutcome::Err),
        ),
    };
    match &mut response {
        RpcResponse::SettingsSnapshot(SettingsSnapshotOutcome::Ok(snapshot))
        | RpcResponse::SettingsUpdate(SettingsUpdateOutcome::Ok(snapshot)) => {
            snapshot.editable_setting_ids = editable_setting_ids(state, authorization);
            snapshot
                .editable_setting_ids
                .extend(editable_credential_ids(
                    state,
                    authorization,
                    &snapshot.plugins,
                ));
            stream_play::person_name::device::enrich(state, authorization, snapshot).await;
        }
        _ => {}
    }
    Ok(response)
}

/// Forward one request to the root plugin host and keep only the response kind
/// that answers it. Refusals carry the host's code and text unchanged.
async fn plugin_admin_call<T>(
    state: &AppState,
    request: PluginAdminRequest,
    answer: impl FnOnce(PluginAdminResponse) -> Option<T>,
) -> Result<T, RpcFailure> {
    if state.plugin_admin.is_none() {
        // ADR 0054: the Android app answers plugin requests itself.
        if let Some(admin) = android_plugin_admin() {
            let response = tokio::task::spawn_blocking(move || admin.handle(request))
                .await
                .map_err(|_| plugin_repositories::not_configured())??;
            return answer(response).ok_or_else(plugin_repositories::wrong_response);
        }
    }
    let socket = state
        .plugin_admin
        .as_ref()
        .ok_or_else(plugin_repositories::not_configured)?;
    answer(socket.request(&request).await?).ok_or_else(plugin_repositories::wrong_response)
}

static ANDROID_PLUGIN_ADMIN: std::sync::OnceLock<android_plugin_admin::AndroidPluginAdmin> =
    std::sync::OnceLock::new();

fn android_plugin_admin() -> Option<&'static android_plugin_admin::AndroidPluginAdmin> {
    ANDROID_PLUGIN_ADMIN.get()
}

/// Called once by the Android edge after `use_android_store`.
pub fn use_android_plugin_admin(private_root: &std::path::Path, official: Option<String>) {
    if let Some(store) = nixfree_install::android_store() {
        let _ = ANDROID_PLUGIN_ADMIN.set(android_plugin_admin::AndroidPluginAdmin::new(
            private_root,
            store,
            official,
            Box::new(android_plugin_admin::https_fetch),
        ));
    }
}

fn applied(response: PluginAdminResponse) -> Option<plugin_admin::PluginChangeApplied> {
    match response {
        PluginAdminResponse::Applied(payload) => Some(payload),
        _ => None,
    }
}

/// The secret row of each plugin that declares a secret, when this caller may
/// both set and clear it. The same probe as `editable_setting_ids`, in either
/// mode: a plugin's secret is set wherever the plugin runs (ADR 0034).
fn editable_credential_ids(
    state: &AppState,
    context: &authorization::AuthorizationContext,
    plugins: &[PluginSetting],
) -> Vec<String> {
    let permitted = |request: &RpcRequest| {
        authorization::authorize(context, request).is_ok()
            && (!matches!(
                context,
                authorization::AuthorizationContext::LocalSurfaceHost
            ) || state
                .surface_host_access
                .as_ref()
                .is_none_or(|access| access.permits(request)))
    };
    plugins
        .iter()
        .filter(|plugin| plugin.credential.is_some())
        .filter(|plugin| {
            permitted(&RpcRequest::CredentialSet(CredentialSetRequest {
                plugin_id: plugin.id.clone(),
                token: String::new(),
            })) && permitted(&RpcRequest::CredentialClear(CredentialClearRequest {
                plugin_id: plugin.id.clone(),
            }))
        })
        .map(|plugin| surface::plugins::credential_setting_id(&plugin.id))
        .collect()
}

/// Support comes from the implemented handlers, not the list of stored values.
/// Probe the existing authorization policies without executing any write.
fn editable_setting_ids(
    state: &AppState,
    context: &authorization::AuthorizationContext,
) -> Vec<String> {
    use authorization::AuthorizationContext;
    use config::settings::{DEVICE_NAME_SETTING_ID, PLAYER_COUNT_SETTING_ID};

    let permitted = |request: &RpcRequest| {
        authorization::authorize(context, request).is_ok()
            && (!matches!(context, AuthorizationContext::LocalSurfaceHost)
                || state
                    .surface_host_access
                    .as_ref()
                    .is_none_or(|access| access.permits(request)))
    };
    let setting_update = |id: &str| {
        RpcRequest::SettingsUpdate(SettingsUpdateRequest {
            expected_revision: String::new(),
            setting_id: id.into(),
            value: String::new(),
        })
    };
    let mut ids = Vec::new();
    match &state.mode {
        ServerMode::Host(_) if cli::settings_caller_allowed(state, context) => {
            if permitted(&setting_update(DEVICE_NAME_SETTING_ID))
                && cli::settings_write_allowed(state, context, DEVICE_NAME_SETTING_ID)
            {
                ids.push(DEVICE_NAME_SETTING_ID.into());
            }
            if permitted(&setting_update(PLAYER_COUNT_SETTING_ID))
                && cli::settings_write_allowed(state, context, PLAYER_COUNT_SETTING_ID)
            {
                ids.push(PLAYER_COUNT_SETTING_ID.into());
            }
        }
        ServerMode::Host(_) => {}
        ServerMode::Brain(_) => {
            if permitted(&setting_update(DEVICE_NAME_SETTING_ID)) {
                ids.push(DEVICE_NAME_SETTING_ID.into());
            }
            // Brain count writes and installed-plugin toggles are refused by
            // their handlers, even for an otherwise fully authorized caller.
        }
    }
    ids
}

/// Keep (`Some`) or delete (`None`) one plugin's secret on this device. A
/// secret is kept only for a plugin that declares one here; a clear works for
/// any plugin id, because removing a plugin keeps its secret (ADR 0034,
/// "Removal"). The answer and every failure carry a status or fixed words,
/// never the value.
fn set_plugin_credential(
    state: &AppState,
    plugin_id: &str,
    token: Option<&str>,
) -> SensitiveSettingOutcome {
    use plugin_secrets::PluginSecretError;
    let failure =
        |code: &str, message: &str| SensitiveSettingOutcome::Err(RpcFailure::new(code, message));
    let secrets = plugin_secrets::PluginSecrets::new(state.private_state_root());
    let result = match token {
        Some(token) => {
            // `Some(true)`: a client pair that korrid exchanges for a token
            // (ADR 0034 amendment); `Some(false)`: a value sent as it is.
            let declares_a_secret = state.settings_registry_source().registry().map(|registry| {
                registry
                    .plugin_credential_host(plugin_id)
                    .map(|_| registry.plugin_credential_token_url(plugin_id).is_some())
            });
            match declares_a_secret {
                Ok(Some(true)) => secrets.set_client_pair(plugin_id, token),
                Ok(Some(false)) => secrets.set(plugin_id, token),
                Ok(None) => {
                    return failure("SettingsInvalid", "This plugin does not use a secret.")
                }
                Err(_) => {
                    return failure(
                        "SettingsCandidateInvalid",
                        "Korri cannot read the plugins on this device.",
                    )
                }
            }
        }
        None => secrets.clear(plugin_id),
    };
    let status = match result {
        Ok(status) => status,
        Err(error @ PluginSecretError::Storage) => {
            return failure("SettingsStorageUnavailable", &error.to_string())
        }
        Err(error) => return failure("SettingsInvalid", &error.to_string()),
    };
    // ADR 0032, section 3: what an artwork pass learned with the old secret
    // goes, except the images it stored. Where a pass can run, discovery
    // clears under its own write lock.
    let cleared = match state.local_library() {
        Some(library) => library.discovery.plugin_secret_changed(plugin_id),
        None => acquisition::artwork::clear_attempts_after_secret_change(
            state.private_state_root(),
            plugin_id,
        ),
    };
    match cleared {
        Ok(()) => SensitiveSettingOutcome::Ok(SensitiveSettingResult { status }),
        Err(_) => failure(
            "SettingsStorageUnavailable",
            "private state root is unavailable",
        ),
    }
}

fn local_settings_required() -> RpcFailure {
    RpcFailure::new(
        "OperationUnsupported",
        "This setting requires local authority. Use SSH or local access on that device.",
    )
}

/// The secret status of each plugin that declares a secret, by plugin id.
fn plugin_credentials(
    private_state_root: &Path,
    settings: &config::settings::ReadableSettings,
) -> Result<
    std::collections::BTreeMap<String, config::settings::SecretSettingStatus>,
    config::settings::SettingsError,
> {
    let secrets = plugin_secrets::PluginSecrets::new(private_state_root);
    settings
        .plugins
        .iter()
        .filter(|plugin| plugin.declares_secret)
        .map(|plugin| {
            secrets
                .status(&plugin.id)
                .map(|status| (plugin.id.clone(), status))
                .map_err(|error| config::settings::SettingsError::Storage(error.to_string()))
        })
        .collect()
}

fn settings_snapshot(
    settings: config::settings::ReadableSettings,
    private_state_root: &Path,
) -> Result<SettingsSnapshot, config::settings::SettingsError> {
    let mut credentials = plugin_credentials(private_state_root, &settings)?;
    Ok(SettingsSnapshot {
        revision: settings.revision,
        device_name: settings.device_name,
        person_name: None,
        player_count: settings.player_count,
        // Dispatch fills caller-specific metadata after the successful read/write.
        editable_setting_ids: Vec::new(),
        plugins: settings
            .plugins
            .into_iter()
            .map(|plugin| PluginSetting {
                credential: credentials.remove(&plugin.id),
                id: plugin.id,
                title: plugin.title,
                enabled: plugin.enabled,
            })
            .collect(),
    })
}

fn job_outcome(
    result: Result<acquisition::AcquireJobStatus, RpcFailure>,
) -> acquisition::AcquireJobOutcome {
    match result {
        Ok(status) => acquisition::AcquireJobOutcome::Ok(status),
        Err(error) => acquisition::AcquireJobOutcome::Err(error),
    }
}

fn discovery_snapshot(snapshot: discovery::DiscoverySnapshot) -> LibraryFoldersSnapshot {
    LibraryFoldersSnapshot {
        generation: snapshot.generation,
        state: match snapshot.state {
            discovery::DiscoveryPhase::Idle => LibraryFoldersState::Idle {},
            discovery::DiscoveryPhase::Scanning => LibraryFoldersState::Scanning {},
            discovery::DiscoveryPhase::Enriching => LibraryFoldersState::Enriching {},
            discovery::DiscoveryPhase::Problem => LibraryFoldersState::Problem {},
        },
        folders: snapshot
            .sources
            .into_iter()
            .map(|source| LibraryFolder {
                id: source.id,
                label: source.label,
                system: source.system,
                status: match source.status {
                    discovery::DiscoverySourceStatus::Ready => LibraryFolderStatus::Ready {},
                    discovery::DiscoverySourceStatus::Overlap => LibraryFolderStatus::Overlap {},
                    discovery::DiscoverySourceStatus::SystemUnavailable => {
                        LibraryFolderStatus::SystemUnavailable {}
                    }
                },
            })
            .collect(),
        attention: snapshot.attention,
        diagnostics: snapshot
            .diagnostics
            .into_iter()
            .map(|diagnostic| LibraryFolderDiagnostic {
                code: diagnostic.code,
                message: diagnostic.message,
                location_id: diagnostic.location_id,
            })
            .collect(),
    }
}

fn discovery_mutation(
    state: &AppState,
    authorization: &authorization::AuthorizationContext,
    operation: impl FnOnce(
        &discovery::DiscoveryLifecycleCoordinator,
    ) -> Result<
        discovery::DiscoverySnapshot,
        discovery::coordinator::DiscoveryRequestError,
    >,
) -> LibraryFoldersSnapshotOutcome {
    match state.local_library() {
        Some(library) => {
            match require_discovery_owner(caller_is_owner(
                library.owner_public_key.as_deref(),
                authorization,
            )) {
                Ok(()) => operation(library.discovery)
                    .map(discovery_snapshot)
                    .map(LibraryFoldersSnapshotOutcome::Ok)
                    .unwrap_or_else(|error| {
                        LibraryFoldersSnapshotOutcome::Err(discovery_request_failure(error))
                    }),
                Err(error) => LibraryFoldersSnapshotOutcome::Err(error),
            }
        }
        None => LibraryFoldersSnapshotOutcome::Err(library_unavailable("discovery")),
    }
}

fn require_discovery_owner(is_owner: bool) -> Result<(), RpcFailure> {
    if is_owner {
        Ok(())
    } else {
        Err(RpcFailure::new(
            "NotOwner",
            "only the device owner can change library folders",
        ))
    }
}

fn attention_operation(
    state: &AppState,
    operation: impl FnOnce(
        &discovery::DiscoveryLifecycleCoordinator,
    ) -> Result<
        Vec<discovery::attention::AttentionFinding>,
        discovery::coordinator::DiscoveryRequestError,
    >,
) -> AttentionOutcome {
    match state.local_library() {
        Some(library) => operation(library.discovery)
            .map(|items| {
                AttentionOutcome::Ok(AttentionList {
                    items: items
                        .into_iter()
                        .map(|item| AttentionItem {
                            id: item.item_id(),
                            kind: item.kind.as_str().into(),
                            source: item.source_id,
                            path: item.path,
                            candidates: item.candidates,
                            message: item.message,
                        })
                        .collect(),
                })
            })
            .unwrap_or_else(|error| AttentionOutcome::Err(discovery_request_failure(error))),
        None => AttentionOutcome::Err(library_unavailable("attention")),
    }
}

fn discovery_request_failure(error: discovery::coordinator::DiscoveryRequestError) -> RpcFailure {
    use discovery::{coordinator::DiscoveryRequestError as E, sources::PairingError as P};
    match error {
        E::Receipt(error) => folder_selection_failure(error),
        E::Pairing(error) | E::Discovery(discovery::DiscoveryError::Pairing(error)) => {
            RpcFailure::new(
                match error {
                    P::SourceOverlap(_) => "LibraryFolderOverlap",
                    P::PluginData => "PluginData",
                    P::UnknownSystem(_) => "UnknownSystem",
                    P::UnknownSource(_) => "UnknownLibraryFolder",
                    P::InvalidPath(_) => "FolderSelectionInvalid",
                },
                "library folder could not be changed",
            )
        }
        E::UnknownItem => RpcFailure::new("UnknownItem", "attention item is no longer available"),
        E::NotACandidate => RpcFailure::new(
            "NotACandidate",
            "choose one of this clash's candidate systems",
        ),
        _ => RpcFailure::new(
            "DiscoveryStorageUnavailable",
            "discovery state is unavailable; inspect local files privately",
        ),
    }
}

fn folder_selection_failure(error: discovery::FolderSelectionGrantError) -> RpcFailure {
    let code = match &error {
        discovery::FolderSelectionGrantError::InvalidPath(_) => "FolderSelectionInvalid",
        discovery::FolderSelectionGrantError::Unknown => "FolderSelectionReceiptUnknown",
        discovery::FolderSelectionGrantError::Expired => "FolderSelectionReceiptExpired",
    };
    RpcFailure::new(code, error.to_string())
}

fn owner_binding_snapshot(state: &AppState) -> OwnerBindingOutcome {
    let Some(coordinator) = &state.owner_binding else {
        return OwnerBindingOutcome::Err(identity_unavailable());
    };
    let result = (|| {
        let directory = state
            .federation
            .as_ref()
            .ok_or("Device identity is unavailable")?;
        let identity = directory
            .identity_state()
            .map_err(|_| "Device identity is unavailable")?;
        coordinator.snapshot(identity)
    })();
    match result {
        Ok(snapshot) => OwnerBindingOutcome::Ok(snapshot),
        Err(message) => {
            OwnerBindingOutcome::Err(RpcFailure::new("OwnerBindingFailed", message.to_string()))
        }
    }
}

fn identity_failure(message: String) -> RpcFailure {
    RpcFailure::new("IdentitySwitchFailed", message)
}

fn identity_unavailable() -> RpcFailure {
    RpcFailure::new(
        "OperationUnsupported",
        "identity management is unavailable on this device",
    )
}

/// Whether this device is joining another device. Setup must not end then
/// (ADR 0022).
fn joining(state: &AppState) -> bool {
    state
        .join
        .as_ref()
        .is_some_and(join::JoinCoordinator::joining)
}

fn join_in_progress() -> onboarding::OnboardingStatusOutcome {
    onboarding::OnboardingStatusOutcome::Err(RpcFailure::new(
        "JoinInProgress",
        "This device is joining another device. Finish setup when the join ends.",
    ))
}

fn join_outcome(result: Result<join::JoinStatus, RpcFailure>) -> join::JoinOutcome {
    result
        .map(join::JoinOutcome::Ok)
        .unwrap_or_else(join::JoinOutcome::Err)
}

/// What this device tells an owned device about itself during a join
/// (ADR 0070), from facts korrid already has: the label endpoint
/// publication uses, the build's operating system and processor, and the
/// network connection NetworkManager reports.
async fn joining_device(state: &AppState) -> join::JoiningDevice {
    join::JoiningDevice {
        name: stream_play::registration::caller_label(state).ok(),
        kind: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        connection: match state.network.status().await {
            network::NetworkStatusOutcome::Ok(snapshot) => Some(snapshot.connection),
            network::NetworkStatusOutcome::Err(_) => None,
        },
    }
}

fn schedule_identity_restart() {
    #[cfg(not(test))]
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        std::process::exit(75);
    });
}

fn settings_failure(error: config::settings::SettingsError) -> RpcFailure {
    let code = match &error {
        config::settings::SettingsError::Conflict => "SettingsConflict",
        config::settings::SettingsError::Invalid(_) => "SettingsInvalid",
        config::settings::SettingsError::Storage(_) => "SettingsStorageUnavailable",
        config::settings::SettingsError::Candidate(_) => "SettingsCandidateInvalid",
    };
    RpcFailure::new(code, error.to_string())
}

fn surface_accepted(result: Result<(), RpcFailure>) -> surface::SurfaceAcceptedOutcome {
    match result {
        Ok(()) => surface::SurfaceAcceptedOutcome::Ok(surface::SurfaceAccepted {}),
        Err(failure) => surface::SurfaceAcceptedOutcome::Err(failure),
    }
}

/// ADR 0089: the generic account host's facts, read in process: the plugin
/// host's published selection and the plugin's first service.
struct PluginAccountFacts {
    state: AppState,
}

impl surface::account_sign_ins::PluginAccountAccess for PluginAccountFacts {
    fn presence(&self) -> String {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(plugin_installation::REGISTRY_PATH)
            .map(|metadata| {
                format!(
                    "{}.{}:{}",
                    metadata.mtime(),
                    metadata.mtime_nsec(),
                    metadata.len()
                )
            })
            .unwrap_or_default()
    }

    fn service(&self, plugin: &str) -> Option<String> {
        let (_, registry) = self.state.acquisition_context().ok()?;
        // The plugin host's own rule (plugin-host `unit.rs` account_units).
        registry
            .plugin(plugin)
            .and_then(|plugin| plugin_references::account_service(plugin.services()))
    }

    fn active(&self, service: &str) -> bool {
        let systemctl = std::env::var_os("KORRID_SYSTEMCTL")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("systemctl"));
        std::process::Command::new(systemctl)
            .args(["--system", "is-active", "--quiet"])
            .arg(service)
            .stdin(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    fn hosts(&self) -> Arc<dyn account_sign_in::job::AccountHosts> {
        Arc::new(account_sign_in::job::SocketHosts)
    }
}

/// ADR 0092 (#553): the install manager and the install sources, read in
/// process for the surface's play here and its list of installs.
struct InstallFacts {
    state: AppState,
}

impl InstallFacts {
    fn holders(
        &self,
        holders: Vec<surface::installs::Holder>,
    ) -> Option<Vec<Arc<acquisition::pieces::PeerHolder>>> {
        let directory = self.state.federation.clone()?;
        let credentials = peer_rpc::PeerCredentials::load(self.state.private_state_root()).ok()?;
        Some(
            holders
                .into_iter()
                .map(|holder| {
                    Arc::new(acquisition::pieces::PeerHolder {
                        route: acquisition::pieces::PeerRoute::Federation(directory.clone()),
                        credentials: credentials.clone(),
                        device: holder.device,
                    })
                })
                .collect(),
        )
    }
}

/// An install's yield to play in the treaty's words (ADR 0092, #556).
fn treaty_yield(yielding: acquisition::InstallYield) -> korri_surface_treaty::SurfaceInstallYield {
    use acquisition::{YieldPace, YieldReason};
    use korri_surface_treaty::{SurfaceInstallPace, SurfaceInstallYieldReason};
    korri_surface_treaty::SurfaceInstallYield {
        pace: match yielding.pace {
            YieldPace::Slowed => SurfaceInstallPace::Slowed,
            YieldPace::Paused => SurfaceInstallPace::Paused,
        },
        reason: match yielding.reason {
            YieldReason::Game => SurfaceInstallYieldReason::Game,
            YieldReason::Netplay => SurfaceInstallYieldReason::Netplay,
            YieldReason::Stream => SurfaceInstallYieldReason::Stream,
            YieldReason::SourcesBusy => SurfaceInstallYieldReason::SourcesBusy,
        },
    }
}

/// An artifact's place in the line. An artifact's state carries no yield of
/// its own, so a running one takes this device's pace for installs.
fn line_state(
    state: &acquisition::ArtifactState,
    yielding: Option<korri_surface_treaty::SurfaceInstallYield>,
) -> Option<surface::installs::LineState> {
    use acquisition::ArtifactState as A;
    use surface::installs::LineState as L;
    Some(match state {
        A::Queued => L::Waiting { bytes: None },
        A::Downloading {
            bytes_done,
            bytes_total,
            bytes_per_second,
            ..
        } => L::Running {
            done: *bytes_done,
            total: *bytes_total,
            bytes_per_second: *bytes_per_second,
            yielding,
        },
        A::Unpacking => L::Running {
            done: 0,
            total: None,
            bytes_per_second: None,
            yielding,
        },
        A::Failed { reason } => L::Failed {
            reason: reason.message.clone(),
        },
        A::Missing | A::Ready { .. } => return None,
    })
}

impl surface::installs::InstallsAccess for InstallFacts {
    fn line(&self) -> Vec<surface::installs::LineEntry> {
        use acquisition::{AcquireJobState as J, Member};
        use surface::installs::{LineEntry, LineState as L};
        let Ok((root, registry)) = self.state.acquisition_context() else {
            return Vec::new();
        };
        let coordinator = &self.state.acquisition;
        let artifacts = coordinator
            .status(root, &registry, None)
            .map(|snapshot| snapshot.artifacts)
            .unwrap_or_default();
        let line = coordinator.line();
        let pace = coordinator.install_yield().map(treaty_yield);
        let mut entries: Vec<LineEntry> = line
            .iter()
            .filter_map(|member| match member {
                Member::Artifact(id) => {
                    let artifact = artifacts.iter().find(|artifact| artifact.id == *id)?;
                    let state = match line_state(&artifact.state, pace)? {
                        L::Waiting { .. } => L::Waiting {
                            bytes: artifact.bytes_total,
                        },
                        state => state,
                    };
                    Some(LineEntry {
                        member: member.clone(),
                        title: Some(artifact.title.clone()),
                        state,
                    })
                }
                Member::Job(id) => {
                    if let Some(status) = coordinator.pieces().status(id) {
                        let state = match status.state {
                            acquisition::pieces::DeviceInstallState::Waiting => {
                                L::Waiting { bytes: None }
                            }
                            acquisition::pieces::DeviceInstallState::Installing {
                                bytes_done,
                                bytes_total,
                            } => L::Running {
                                done: bytes_done,
                                total: Some(bytes_total),
                                bytes_per_second: None,
                                yielding: status.yielding.map(treaty_yield),
                            },
                            _ => return None,
                        };
                        return Some(LineEntry {
                            member: member.clone(),
                            title: None,
                            state,
                        });
                    }
                    let job = coordinator.acquire_status(id).ok()?;
                    let state = match job.state {
                        J::Queued => L::Waiting { bytes: None },
                        J::Resolving | J::Unpacking | J::Placing => L::Running {
                            done: 0,
                            total: None,
                            bytes_per_second: None,
                            yielding: job.yielding.map(treaty_yield),
                        },
                        J::Downloading {
                            bytes_done,
                            bytes_total,
                            bytes_per_second,
                        } => L::Running {
                            done: bytes_done,
                            total: bytes_total,
                            bytes_per_second,
                            yielding: job.yielding.map(treaty_yield),
                        },
                        J::Imported { .. } | J::Failed { .. } | J::Cancelled => return None,
                    };
                    Some(LineEntry {
                        member: member.clone(),
                        title: Some(job.file_name.unwrap_or(job.id)),
                        state,
                    })
                }
            })
            .collect();
        // An artifact whose last try failed has left the line; it shows
        // until it is thrown away or fetched again.
        for artifact in &artifacts {
            if let acquisition::ArtifactState::Failed { reason } = &artifact.state {
                let member = Member::Artifact(artifact.id.clone());
                if !line.contains(&member) {
                    entries.push(LineEntry {
                        member,
                        title: Some(artifact.title.clone()),
                        state: L::Failed {
                            reason: reason.message.clone(),
                        },
                    });
                }
            }
        }
        entries
    }

    fn runs_system(&self, system: &str) -> bool {
        // The registry keeps only runners that run on this platform.
        self.state.acquisition_context().is_ok_and(|(_, registry)| {
            registry.runners().values().any(|runner| {
                runner
                    .systems
                    .as_ref()
                    .is_some_and(|systems| systems.iter().any(|id| id == system))
            })
        })
    }

    fn check(
        &self,
        key: String,
        holders: Vec<surface::installs::Holder>,
    ) -> futures::future::BoxFuture<
        'static,
        Result<
            surface::installs::Checked,
            (korri_surface_treaty::SurfaceInstallBlock, Option<u64>),
        >,
    > {
        use acquisition::pieces::Holder as _;
        use korri_surface_treaty::SurfaceInstallBlock as Block;
        let state = self.state.clone();
        let holders = self.holders(holders);
        Box::pin(async move {
            let holders = holders.ok_or((Block::NoSource, None))?;
            let answers = futures::future::join_all(holders.iter().map(|holder| {
                let key = key.clone();
                async move {
                    tokio::time::timeout(std::time::Duration::from_secs(60), holder.manifest(&key))
                        .await
                        .unwrap_or_else(|_| {
                            Err(RpcFailure::new(
                                "InstallSourceUnavailable",
                                "The device did not answer.",
                            ))
                        })
                }
            }))
            .await;
            let manifest = match answers.iter().find_map(|answer| answer.as_ref().ok()) {
                Some(manifest) => manifest.clone(),
                None if answers.iter().any(
                    |answer| matches!(answer, Err(failure) if failure.code == "InstallRefused"),
                ) =>
                {
                    return Err((Block::NotAllowed, None))
                }
                None => return Err((Block::NoSource, None)),
            };
            let bytes = manifest.bytes();
            let (root, registry) = state
                .acquisition_context()
                .map_err(|_| (Block::NoSource, Some(bytes)))?;
            // The netplay copy's check of free space (acquisition/netplay.rs).
            if !acquisition::netplay::room(root, bytes) {
                return Err((Block::NotEnoughSpace, Some(bytes)));
            }
            let extension = |name: &str| {
                std::path::Path::new(name)
                    .extension()
                    .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
            };
            let systems = registry
                .systems()
                .keys()
                .filter(|system| {
                    registry.content_rules(system).is_some_and(|rules| {
                        manifest.files.iter().any(|file| {
                            extension(&file.name).is_some_and(|ext| {
                                rules.extensions.iter().any(|rule| {
                                    rule.trim_start_matches('.').eq_ignore_ascii_case(&ext)
                                })
                            })
                        })
                    })
                })
                .cloned()
                .collect();
            Ok(surface::installs::Checked { bytes, systems })
        })
    }

    fn start(
        &self,
        key: &str,
        title: &str,
        holders: Vec<surface::installs::Holder>,
        place: acquisition::Place,
    ) -> Result<String, RpcFailure> {
        let context = self.state.game_context()?;
        let holders = self.holders(holders).ok_or_else(|| {
            RpcFailure::new(
                "InstallSourceUnavailable",
                "No device that holds this release is reachable.",
            )
        })?;
        self.state.acquisition.pieces().start(
            &self.state.acquisition,
            &context,
            key,
            title,
            holders,
            place,
        )
    }

    fn status(&self, job: &str) -> Option<acquisition::pieces::DeviceInstallStatus> {
        self.state.acquisition.pieces().status(job)
    }

    fn holds(&self, key: &str) -> bool {
        let Ok(context) = self.state.game_context() else {
            return false;
        };
        context.discovery.published().is_ok_and(|snapshot| {
            acquisition::pieces::release_files(&context.root, &snapshot, key).is_ok()
        })
    }

    fn cancel(
        &self,
        member: acquisition::Member,
    ) -> futures::future::BoxFuture<'static, Result<(), RpcFailure>> {
        let state = self.state.clone();
        Box::pin(async move {
            match member {
                acquisition::Member::Job(id) => {
                    if state.acquisition.pieces().status(&id).is_some() {
                        state.acquisition.pieces().cancel(&id).await;
                        Ok(())
                    } else {
                        state.acquisition.acquire_cancel(&id).await.map(|_| ())
                    }
                }
                acquisition::Member::Artifact(id) => {
                    let (root, registry) = state.acquisition_context()?;
                    state
                        .acquisition
                        .cancel(root, &registry, &id)
                        .await
                        .map(|_| ())
                }
            }
        })
    }

    fn reorder(&self, member: &acquisition::Member, index: usize) -> bool {
        self.state.acquisition.reorder(member, index)
    }
}

/// ADR 0083: the Steam engine runner's facts for the surface's sign-in
/// model, read in process from the route registry and the artifact cache.
struct SteamEngineFacts {
    state: AppState,
    downloads: EngineDownloads,
}

/// The engine runner's artifacts, so `presence` can see their downloads
/// finish. Settings showed "not downloaded yet" after the download ended,
/// until the Steam plugin was turned off and on (#654). They are read once
/// per Steam package: a registry read is too slow for every presence poll.
#[derive(Default)]
struct EngineDownloads(std::sync::Mutex<Option<(PathBuf, PathBuf, Vec<plugin::ArtifactRecord>)>>);

impl EngineDownloads {
    /// One mark per artifact of this Steam package's engine runner: `1`
    /// once it is downloaded. `read` gives the storage root and those
    /// artifacts; it runs again only for another package, or after it failed.
    fn marks(
        &self,
        package: &std::path::Path,
        read: impl FnOnce() -> Option<(PathBuf, Vec<plugin::ArtifactRecord>)>,
    ) -> String {
        let mut known = self.0.lock().expect("engine downloads poisoned");
        if known.as_ref().map(|(seen, _, _)| seen.as_path()) != Some(package) {
            *known = read().map(|(root, artifacts)| (package.to_owned(), root, artifacts));
        }
        known
            .as_ref()
            .map(|(_, root, artifacts)| {
                artifacts
                    .iter()
                    .map(|artifact| {
                        if acquisition::placement::is_ready_artifact(root, artifact) {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl SteamEngineFacts {
    /// The host plan and job runner, or why the Steam provider cannot run.
    fn ready(
        state: &AppState,
    ) -> Result<(steam_engine::host::HostPlan, steam_engine::jobs::JobRunner), RpcFailure> {
        use surface::steam_account::{SteamEngineAccess, SteamFacts};
        match (SteamEngineFacts {
            state: state.clone(),
            downloads: EngineDownloads::default(),
        })
        .facts()
        {
            SteamFacts::Ready { plan, runner } => Ok((plan, runner)),
            SteamFacts::Unavailable(reason) => Err(RpcFailure::new(
                steam_engine::availability::Unavailable::CODE,
                reason.reason(),
            )),
            SteamFacts::Absent => Err(RpcFailure::new(
                "UnknownProvider",
                "Steam is not installed on this device.",
            )),
        }
    }
}

#[cfg(test)]
mod engine_downloads_tests {
    use super::EngineDownloads;
    use std::{cell::Cell, path::Path};

    /// #654: the Steam card's presence moves when an engine download
    /// finishes, and the artifact list is read once per Steam package.
    #[test]
    fn a_finished_engine_download_changes_the_marks_without_a_new_read() {
        let root = tempfile::tempdir().unwrap();
        let artifact = crate::plugin::ArtifactRecord {
            id: "@korri:steam/engine".into(),
            version: "v1".into(),
            files: vec![],
            unpack: None,
            title: None,
        };
        let downloads = EngineDownloads::default();
        let reads = Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            Some((root.path().to_owned(), vec![artifact.clone()]))
        };
        let package = Path::new("/nix/store/steam-a");
        assert_eq!(downloads.marks(package, read), "0");
        std::fs::create_dir_all(crate::acquisition::placement::ready_path(
            root.path(),
            &artifact,
        ))
        .unwrap();
        assert_eq!(downloads.marks(package, read), "1");
        assert_eq!(reads.get(), 1);
        downloads.marks(Path::new("/nix/store/steam-b"), read);
        assert_eq!(reads.get(), 2, "another package is read again");
    }
}

/// After an engine install: rescan, then wait up to 60 s for discovery to
/// publish the appmanifest's game (its provider release and location).
fn steam_imported(
    context: acquisition::GameContext,
    provider: String,
) -> steam_engine::store::Imported {
    Arc::new(move |app| {
        context.discovery.rescan();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            if let Some(game) =
                acquisition::discovered_provider_game(&context, &provider, &app.to_string())
            {
                return Some(game);
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    })
}

/// The Steam app id of a library game that the engine installed in the
/// person's engine folder (its appmanifest is there), whichever runner is
/// chosen for it now.
fn steam_engine_app(
    state: &AppState,
    game_id: &str,
) -> Option<(String, steam_engine::protocol::AppId)> {
    let ServerMode::Host(host) = &state.mode else {
        return None;
    };
    let (root, registry) = state.acquisition_context().ok()?;
    let (snapshot, _) = config::settings::runner_choice_snapshot(root).ok()?;
    let route =
        config::resolver::resolve_linux_route(root, &snapshot, &registry, game_id, None).ok()?;
    let target = route.provider_target?;
    if !steam_engine::is_steam_plugin(&target.provider) {
        return None;
    }
    let app = steam_engine::provider::appid(&target.provider_ref)?;
    let account = saves::account_root(root, &host.launch_person().ok()?).ok()?;
    account
        .join(steam_engine::folder::NAME)
        .join(format!("steam/steamapps/appmanifest_{app}.acf"))
        .is_file()
        .then_some((target.provider, app))
}

impl surface::steam_account::SteamEngineAccess for SteamEngineFacts {
    fn facts(&self) -> surface::steam_account::SteamFacts {
        use surface::steam_account::SteamFacts;
        let ServerMode::Host(host) = &self.state.mode else {
            return SteamFacts::Absent;
        };
        let Ok((root, registry)) = self.state.acquisition_context() else {
            return SteamFacts::Absent;
        };
        let Some(plugin) = steam_engine::steam_plugin(&registry) else {
            return SteamFacts::Absent;
        };
        let runner_id = steam_engine::engine_runner(&plugin);
        if registry.native_runner(&runner_id).is_err() {
            return SteamFacts::Absent;
        }
        if registry
            .installed_file(&runner_id, steam_engine::HOST_FILE)
            .is_err()
        {
            return SteamFacts::Unavailable(steam_engine::availability::Unavailable::HostMissing);
        }
        let Ok(person) = host.launch_person() else {
            return SteamFacts::Absent;
        };
        let Ok(account_root) = saves::account_root(root, &person) else {
            return SteamFacts::Absent;
        };
        let artifacts = acquisition::launch_artifacts(root, &registry, &runner_id);
        if let Err(failure) = &artifacts {
            eprintln!(
                "korrid steam engine: {runner_id} artifacts unreadable: {}",
                failure.message
            );
        }
        let Ok(artifacts) = artifacts else {
            return SteamFacts::Unavailable(
                steam_engine::availability::Unavailable::PackageNotDownloaded,
            );
        };
        // The same title a launch passes, so the host's state matches its plan.
        let title = config::snapshot::ConfigSnapshotCoordinator::new(root)
            .reload()
            .snapshot;
        match steam_engine::launch_plan(
            &registry,
            &runner_id,
            &artifacts,
            &account_root,
            steam_engine::device_title(&title).as_deref(),
        ) {
            Ok(plan) => match steam_engine::health().current(&plan) {
                // What a host reported for these very files, while it holds.
                Some(reason) => SteamFacts::Unavailable(reason),
                None => SteamFacts::Ready {
                    plan,
                    runner: host::SystemdLaunchUnitBackend::steam_engine_jobs(),
                },
            },
            Err(reason) => {
                eprintln!("korrid steam engine: {runner_id} cannot run here: {reason}");
                SteamFacts::Unavailable(
                    steam_engine::availability::Unavailable::PackageNotDownloaded,
                )
            }
        }
    }

    fn take_conflict(&self, game_id: &str) -> bool {
        let ServerMode::Host(host) = &self.state.mode else {
            return false;
        };
        let conflicts = steam_engine::conflicts(self.state.private_state_root());
        // Called every 250 ms: no disk read (the person) unless one is fresh.
        if !conflicts.any_fresh(game_id) {
            return false;
        }
        let Ok(person) = host.launch_person() else {
            return false;
        };
        conflicts.take_fresh(&person, game_id)
    }

    fn cloud_question(&self) -> Option<steam_engine::sessions::CloudQuestion> {
        steam_engine::started_sessions()?.cloud_question()
    }

    fn answer_cloud(
        &self,
        launch_id: &str,
        appid: u32,
        answer: steam_engine::protocol::Answer,
    ) -> Result<(), String> {
        steam_engine::started_sessions()
            .ok_or("no Steam engine session on this device")?
            .answer(launch_id, appid, answer)
    }

    fn presence(&self) -> String {
        plugin_installation::read()
            .ok()
            .and_then(|packages| {
                packages
                    .into_iter()
                    .find(|package| steam_engine::is_steam_plugin(&package.id))
            })
            .map(|package| {
                let downloads = self.downloads.marks(&package.package, || {
                    let (root, registry) = self.state.acquisition_context().ok()?;
                    let artifacts = steam_engine::steam_plugin(&registry)
                        .and_then(|plugin| {
                            registry
                                .artifacts_for_runner(&steam_engine::engine_runner(&plugin))
                                .ok()
                        })
                        .map(|artifacts| artifacts.into_iter().cloned().collect())
                        .unwrap_or_default();
                    Some((root.to_owned(), artifacts))
                });
                // The engine state moves when a host reports one, or when
                // the files it was found on change, and its downloads move
                // when one finishes: read the account again.
                format!(
                    "{}|{}|{}|{downloads}",
                    package.package.display(),
                    package.files.contains_key(steam_engine::HOST_FILE),
                    steam_engine::health().generation()
                )
            })
            .unwrap_or_default()
    }

    fn use_client_runner(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            let ServerMode::Host(host) = &self.state.mode else {
                return Err("this device runs no games".into());
            };
            let (root, registry) = self
                .state
                .acquisition_context()
                .map_err(|failure| failure.message)?;
            let plugin = steam_engine::steam_plugin(&registry)
                .ok_or("no Steam plugin with an engine runner is enabled")?;
            let client = steam_engine::client_runner(&plugin);
            // The client runner is the same plugin's: enabled with it. What it
            // needs to run is queued now; Valve's client itself comes on its
            // first start, as it always does.
            registry
                .native_runner(&client)
                .map_err(|error| error.to_string())?;
            let missing: Vec<String> = registry
                .artifacts_for_runner(&client)
                .map_err(|error| error.to_string())?
                .into_iter()
                .filter(|artifact| !acquisition::placement::is_ready_artifact(root, artifact))
                .map(|artifact| artifact.id.clone())
                .collect();
            if !missing.is_empty() {
                self.state
                    .acquisition
                    .start(root, self.state.private_state_root(), &registry, &missing)
                    .map_err(|failure| failure.message)?;
            }
            // Korri's runner selection at system scope: the system `steam`.
            let revisions = config::settings::runner_choice_revisions(root)
                .map_err(|error| error.to_string())?;
            host.launch_settings_set(launch_settings::LaunchSetRequest {
                place: launch_settings::LaunchPlace {
                    layer: launch_settings::LaunchLayer::System(steam_engine::SYSTEM_ID.into()),
                    scope: launch_settings::LaunchRunnerScope::Any,
                },
                path: launch_settings::LaunchPath::Runner,
                value: Some(serde_json::Value::String(client)),
                clear: false,
                expected_revision: revisions.device,
                holder: None,
            })
            .await
            .map(|_| ())
            .map_err(|failure| failure.message)
        })
    }

    fn runs_on_engine(&self, game_id: &str, runner_id: Option<&str>) -> bool {
        let Ok((root, registry)) = self.state.acquisition_context() else {
            return false;
        };
        let Ok((snapshot, _)) = config::settings::runner_choice_snapshot(root) else {
            return false;
        };
        config::resolver::resolve_linux_route(root, &snapshot, &registry, game_id, runner_id)
            .is_ok_and(|route| steam_engine::is_engine_runner(&route.runner_id))
    }

    fn engine_artifacts(&self) -> Vec<String> {
        let Ok((_, registry)) = self.state.acquisition_context() else {
            return Vec::new();
        };
        steam_engine::steam_plugin(&registry)
            .and_then(|plugin| {
                registry
                    .artifacts_for_runner(&steam_engine::engine_runner(&plugin))
                    .ok()
                    .map(|artifacts| artifacts.into_iter().map(|a| a.id.clone()).collect())
            })
            .unwrap_or_default()
    }
}

/// The native surface host for one surface host router. It reaches korrid the
/// way a surface host call does: the same typed requests, under the same capability and
/// permission, handed to `dispatch` in process.
fn surface_hub_for(
    surface_host: &AppState,
    controllers: Arc<surface::controllers::Controllers>,
) -> Arc<surface::SurfaceHub> {
    let base = surface_host.clone();
    let send: surface::korrid::Send_ = Arc::new(move |request| {
        let state = base.clone();
        Box::pin(async move {
            if let Some(access) = &state.surface_host_access {
                if !access.permits(&request) {
                    return Err(surface::korrid::Refusal::Denied);
                }
            }
            let authorization = authorization::AuthorizationContext::LocalSurfaceHost;
            dispatch(&state, &authorization, request)
                .await
                .map_err(|_| surface::korrid::Refusal::Denied)
        })
    });
    let base = surface_host.clone();
    let steps: surface::korrid::LaunchStepsResolver = Arc::new(move |game_id, runner_id| {
        let state = base.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let (root, registry) = state.acquisition_context().ok()?;
                let (snapshot, _) = config::settings::runner_choice_snapshot(root).ok()?;
                let route = config::resolver::resolve_linux_route(
                    root,
                    &snapshot,
                    &registry,
                    &game_id,
                    runner_id.as_deref(),
                )
                .ok()?;
                Some(
                    registry
                        .native_runner(&route.runner_id)
                        .ok()?
                        .steps
                        .clone()
                        .unwrap_or_default(),
                )
            })
            .await
            .ok()
            .flatten()
        })
    });
    let steam_engine: Arc<dyn surface::steam_account::SteamEngineAccess> =
        Arc::new(SteamEngineFacts {
            state: surface_host.clone(),
            downloads: EngineDownloads::default(),
        });
    let network = surface_host.network.clone();
    let korrid = surface::korrid::Korrid::new(send)
        .with_idle_power(surface_host.idle_power.clone())
        .with_session_changes({
            let (changed, receiver) = tokio::sync::watch::channel(());
            let mut sources = Vec::new();
            match &surface_host.mode {
                ServerMode::Host(runtime) => {
                    sources.extend(runtime.session_changes());
                    if let Some(remote) = &surface_host.remote {
                        sources.push(remote.session_changes());
                    }
                }
                ServerMode::Brain(brain) => sources.push(brain.upstream.session_changes()),
            }
            for mut source in sources {
                let changed = changed.clone();
                tokio::spawn(async move {
                    while source.changed().await.is_ok() {
                        changed.send_replace(());
                    }
                });
            }
            Some(Arc::new(move || receiver.clone()) as surface::korrid::Changes)
        })
        .with_network_changes(Arc::new(move || network.changes()))
        .with_onboarding_changes(Arc::new(onboarding::changes));
    // ADR 0094: korrid reads the battery itself on Linux. The Android app's
    // battery comes from its viewer's snapshot (surface/viewer.rs).
    #[cfg(target_os = "linux")]
    let korrid = korrid.with_battery(Arc::new(battery::device));
    surface::SurfaceHub::new(
        korrid
            .with_steam_engine(steam_engine)
            .with_plugin_accounts(Arc::new(PluginAccountFacts {
                state: surface_host.clone(),
            }))
            .with_installs(Arc::new(InstallFacts {
                state: surface_host.clone(),
            }))
            .with_save_changes(match &surface_host.mode {
                ServerMode::Host(host) => match host.save_status_changes() {
                    Ok(changes) => Some(changes),
                    Err(error) => {
                        eprintln!(
                            "korrid: save status observation unavailable: {}",
                            error.message
                        );
                        None
                    }
                },
                ServerMode::Brain(_) => None,
            })
            .with_launch_steps(steps)
            .with_viewer(match &surface_host.mode {
                ServerMode::Brain(brain) => Some(brain.upstream.local_viewer()),
                ServerMode::Host(_) => surface_host
                    .remote
                    .as_ref()
                    .map(|remote| remote.local_viewer()),
            }),
        surface_host.private_state_root().to_path_buf(),
        surface_host.overlay_intent.subscribe(),
        controllers,
    )
}

async fn rpc(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<RpcRequest>,
) -> Result<Json<RpcResponse>, StatusCode> {
    if let Some(access) = &state.surface_host_access {
        access.authorize(&headers, &request)?;
    }
    let authorization = match state.rpc_surface {
        RpcSurface::Lan => authorization::AuthorizationContext::LocalSurfaceHost,
        RpcSurface::LocalControl => authorization::AuthorizationContext::LocalUnixControl,
    };
    dispatch(&state, &authorization, request)
        .await
        .map(Json)
        .map_err(|_| StatusCode::FORBIDDEN)
}

/// The surface host's object route (#129): `app.game-assets.object` answers
/// the bytes of an image an asset assignment names. It is the local twin of
/// the peer's object routes (`saves/peer/object_route.rs`): the same tagged
/// request and the same authority as `/rpc` (`SurfaceHostAccess::authorize`),
/// with bytes for an answer and no new envelope. `SurfaceGame.coverArtUrl`
/// names the image; the capability travels in the `Authorization` header.
/// An image this device does not hold is a peer's (ADR 0094,
/// `peer_game_asset`).
async fn game_asset_object(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<RpcRequest>,
) -> Result<axum::response::Response, StatusCode> {
    use axum::response::IntoResponse;
    let access = state
        .surface_host_access
        .as_ref()
        .ok_or(StatusCode::NOT_FOUND)?;
    access.authorize(&headers, &request)?;
    let RpcRequest::GameAssetObject(request) = request else {
        return Err(StatusCode::BAD_REQUEST);
    };
    let repository = game_assets::GameAssetRepository::new(state.private_state_root());
    let asset_id = request.asset_id.clone();
    let local = tokio::task::spawn_blocking(move || repository.assigned_asset(&asset_id))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let asset = match local {
        Some(asset) => asset,
        None => peer_game_asset(&state, request.asset_id).await?,
    };
    Ok((
        [
            (header::CONTENT_TYPE, asset.content_type),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        asset.bytes,
    )
        .into_response())
}

/// ADR 0094: an image this device does not hold, from the peer art cache. On
/// a miss, korrid reads it from a reachable peer whose latest catalog listed
/// it, and the cache keeps it. An image that is not cached and whose peers
/// are all offline is not found; the surface then falls back as it does for
/// a game with no art.
async fn peer_game_asset(
    state: &AppState,
    asset_id: String,
) -> Result<game_assets::AssignedAsset, StatusCode> {
    state
        .peer_art
        .as_ref()
        .ok_or(StatusCode::NOT_FOUND)?
        .asset(&asset_id)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)
}

fn default_local_storage_root() -> PathBuf {
    std::env::var_os("KORRI_LOCAL_STORAGE_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("korri"))
}

fn default_private_state_root() -> PathBuf {
    std::env::var_os("KORRID_PRIVATE_STATE_ROOT")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_STATE_HOME")
                .map(PathBuf::from)
                .map(|root| root.join("korri"))
        })
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|root| root.join(".local/state/korri"))
        })
        .unwrap_or_else(|| std::env::temp_dir().join("korri-state"))
}

/// Build the localhost router protected by a per-server bearer capability.
/// The exact surface host origin is the only origin allowed to send it.
pub fn router_with_capability(rpc_capability: &str, allowed_origin: &str) -> Router {
    router_with_capability_and_roots(
        rpc_capability,
        allowed_origin,
        default_local_storage_root(),
        default_private_state_root(),
    )
}

pub fn router_with_capability_and_roots(
    rpc_capability: &str,
    allowed_origin: &str,
    local_storage_root: impl AsRef<Path>,
    private_state_root: impl AsRef<Path>,
) -> Router {
    router_with_capability_and_federation(
        rpc_capability,
        allowed_origin,
        local_storage_root,
        private_state_root,
        None,
        None,
    )
}

pub fn router_with_capability_and_federation(
    rpc_capability: &str,
    allowed_origin: &str,
    local_storage_root: impl AsRef<Path>,
    private_state_root: impl AsRef<Path>,
    resources: Option<FederationResources>,
    wake: Option<DiscoveryControl>,
) -> Router {
    let local_storage_root = local_storage_root.as_ref().to_owned();
    let config_snapshot = config::snapshot::ConfigSnapshotCoordinator::new(&local_storage_root);
    router_with_capability_local_root_provision_and_grants(
        rpc_capability,
        allowed_origin,
        local_storage_root,
        private_state_root,
        plugin_policy::RegistrySource::Installed,
        config_snapshot,
        discovery::FolderSelectionGrantStore::default(),
        None,
        resources,
        wake,
    )
}

pub fn router_with_capability_and_local_root(
    rpc_capability: &str,
    allowed_origin: &str,
    local_storage_root: impl AsRef<Path>,
) -> Router {
    let local_storage_root = local_storage_root.as_ref().to_owned();
    let config_snapshot = config::snapshot::ConfigSnapshotCoordinator::new(&local_storage_root);
    router_with_capability_local_root_and_provision(
        rpc_capability,
        allowed_origin,
        local_storage_root,
        default_private_state_root(),
        plugin_policy::RegistrySource::Installed,
        config_snapshot,
    )
}

/// Test router with an explicitly selected plugin registry.
#[cfg(test)]
fn test_router_with_capability_and_local_root(
    rpc_capability: &str,
    allowed_origin: &str,
    local_storage_root: impl AsRef<Path>,
) -> Router {
    let local_storage_root = local_storage_root.as_ref().to_owned();
    let config_snapshot = config::snapshot::ConfigSnapshotCoordinator::new(&local_storage_root);
    router_with_capability_local_root_and_provision(
        rpc_capability,
        allowed_origin,
        local_storage_root.clone(),
        local_storage_root.join(".private-test"),
        plugin_policy::RegistrySource::Selected(Arc::new(crate::plugin_test_fixtures::installed(
            &local_storage_root,
        ))),
        config_snapshot,
    )
}

fn router_with_capability_local_root_and_provision(
    rpc_capability: &str,
    allowed_origin: &str,
    local_storage_root: impl AsRef<Path>,
    private_state_root: impl AsRef<Path>,
    registry_source: plugin_policy::RegistrySource,
    config_snapshot: config::snapshot::ConfigSnapshotCoordinator,
) -> Router {
    router_with_capability_local_root_provision_and_grants(
        rpc_capability,
        allowed_origin,
        local_storage_root,
        private_state_root,
        registry_source,
        config_snapshot,
        discovery::FolderSelectionGrantStore::default(),
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn router_with_capability_local_root_provision_and_grants(
    rpc_capability: &str,
    allowed_origin: &str,
    local_storage_root: impl AsRef<Path>,
    private_state_root: impl AsRef<Path>,
    registry_source: plugin_policy::RegistrySource,
    config_snapshot: config::snapshot::ConfigSnapshotCoordinator,
    folder_selection_grants: discovery::FolderSelectionGrantStore,
    configured_upstream: Option<upstreams::UpstreamRegistry>,
    resources: Option<FederationResources>,
    federation_wake: Option<DiscoveryControl>,
) -> Router {
    let private_state_root = private_state_root.as_ref().to_owned();
    #[cfg(not(test))]
    let resources = resources.or_else(|| {
        Some(FederationResources::open(&private_state_root).expect("open federation authority"))
    });
    let transport = resources.clone();
    let (state, _) = brain_app_state(
        rpc_capability,
        allowed_origin,
        local_storage_root,
        &private_state_root,
        registry_source,
        config_snapshot,
        folder_selection_grants,
        configured_upstream,
        resources,
        federation_wake,
    );
    let reach = transport.and_then(|resources| {
        let peer = peer_rpc::PeerRpcServer::with_shared_authority(
            state.clone(),
            &private_state_root,
            resources.credentials,
            resources.authorization,
        )
        .expect("load brain peer authority");
        federation::reach::start(&private_state_root, resources.directory, peer.iroh_router())
    });
    surface_host_router_from_state(state).layer(axum::Extension(reach))
}

#[allow(clippy::too_many_arguments)]
fn brain_app_state(
    rpc_capability: &str,
    allowed_origin: &str,
    local_storage_root: impl AsRef<Path>,
    private_state_root: impl AsRef<Path>,
    registry_source: plugin_policy::RegistrySource,
    config_snapshot: config::snapshot::ConfigSnapshotCoordinator,
    folder_selection_grants: discovery::FolderSelectionGrantStore,
    configured_upstream: Option<upstreams::UpstreamRegistry>,
    resources: Option<FederationResources>,
    federation_wake: Option<DiscoveryControl>,
) -> (AppState, ()) {
    let local_storage_root = local_storage_root.as_ref().to_owned();
    let private_state_root = private_state_root.as_ref().to_owned();
    let settings_write_lock = Arc::new(Mutex::new(()));
    #[cfg(not(test))]
    let resources = resources.or_else(|| {
        Some(FederationResources::open(&private_state_root).expect("open federation authority"))
    });
    let discovery = discovery::DiscoveryLifecycleCoordinator::new_with_registry_source(
        &local_storage_root,
        &private_state_root,
        settings_write_lock.clone(),
        folder_selection_grants.clone(),
        registry_source.clone(),
    );
    let upstream = configured_upstream.unwrap_or_else(|| {
        if let Some(resources) = &resources {
            upstreams::UpstreamRegistry::from_env_or_file(
                &local_storage_root.join("upstreams.json"),
                resources.credentials.clone(),
            )
            .with_federation(resources.directory.clone())
        } else {
            #[cfg(test)]
            {
                upstreams::UpstreamRegistry::from_env_or_file_for_tests(
                    &local_storage_root.join("upstreams.json"),
                )
            }
            #[cfg(not(test))]
            {
                unreachable!("production federation composed above")
            }
        }
    });
    let local_owner_public_key = brain_owner_public_key(&private_state_root);
    let peer_art = peer_art::PeerArt::open(&private_state_root).map(|art| match &resources {
        Some(resources) => art.with_resources(resources),
        None => art,
    });
    let surface_host_access =
        SurfaceHostAccess::new(rpc_capability, allowed_origin, SurfaceHostPermission::Full);
    let state = AppState {
        idle_power: Arc::default(),
        person_names: stream_play::person_name::device::PersonNames::default(),
        netplay_holder: Arc::new(netplay::holder::Holder::default()),
        netplay_receiver: netplay::receiver::Receiver::default(),
        invites: invites::device::Invites::default(),
        session_selection: Arc::new(tokio::sync::Mutex::new(())),
        remote: None,
        saves: None,
        acquisition: acquisition::AcquisitionCoordinator::default(),
        network: network::NetworkService::default(),
        federation: resources.map(|resources| resources.directory),
        federation_wake,
        identity_switch: None,
        owner_binding: None,
        join: None,
        plugin_admin: plugin_repositories::PluginAdminSocket::from_env(),
        mode: ServerMode::Brain(BrainRuntime {
            upstream,
            local_storage_root,
            private_state_root,
            local_owner_public_key,
            registry_source,
            config_snapshot,
            discovery,
            settings_write_lock,
        }),
        surface_host_access: Some(surface_host_access),
        rpc_surface: RpcSurface::Lan,
        overlay_intent: Arc::new(overlay_intent::OverlayIntent::default()),
        surfaces: None,
        peer_art,
    };
    state.recover_acquisition();
    (state, ())
}

fn surface_host_router_from_state(state: AppState) -> Router {
    // Embedded shells watch the same hub over the same authenticated socket
    // as Linux. Keep the empty input source alive with this router; Android
    // supplies its touch input at the shell edge, not through native input.
    let surfaces: surface::SurfaceSlot = Arc::default();
    let (watch, source) = surface_host_input::router_with_surfaces(
        state
            .surface_host_access
            .clone()
            .expect("shell token authority"),
        Arc::clone(&surfaces),
        surface_host_input::SurfaceHostInputLimits::default(),
    );
    surface_host_router_with_surfaces(state, Some(surfaces))
        .merge(watch)
        .layer(axum::Extension(Arc::new(source)))
}

fn surface_host_router_with_surfaces(
    mut state: AppState,
    slot: Option<surface::SurfaceSlot>,
) -> Router {
    if state.surfaces.is_none() {
        // Without a native-input router there are no controllers to report.
        let controllers = slot
            .as_ref()
            .map(|link| Arc::clone(&link.controllers))
            .unwrap_or_default();
        let hub = surface_hub_for(&state, controllers);
        if let Some(link) = slot {
            let _ = link.hub.set(Arc::clone(&hub));
        }
        state.surfaces = Some(hub);
    }
    let access = state
        .surface_host_access
        .as_ref()
        .expect("shell router requires token authority");
    let allowed_origins = tower_http::cors::AllowOrigin::list(access.allowed_origins().to_vec());
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(allowed_origins)
        .allow_methods([Method::POST])
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION]);
    Router::new()
        .route("/rpc", post(rpc))
        .route("/game-assets-object", post(game_asset_object))
        .layer(cors)
        .with_state(state)
}

/// Build the LAN-facing native host router.
/// Production accepts only signed and encrypted peer RPC on `/peer-rpc`.
pub fn host_router(config_path: impl AsRef<Path>) -> Router {
    #[cfg(test)]
    {
        host_routers_with_in_memory_units(config_path).0
    }
    #[cfg(not(test))]
    {
        host_router_with_storage(config_path, None::<PathBuf>)
    }
}

pub fn host_router_with_storage(
    config_path: impl AsRef<Path>,
    storage_root: Option<impl Into<PathBuf>>,
) -> Router {
    #[cfg(test)]
    {
        let private = tempfile::tempdir().expect("private host state").keep();
        let runtime = host::HostRuntime::from_paths_with_backend(
            config_path.as_ref(),
            storage_root.map(Into::into),
            private,
            Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
        );
        runtime.claim_save_owner();
        plain_host_routers(runtime).0
    }
    #[cfg(not(test))]
    {
        host_routers_with_storage_and_private(
            config_path,
            storage_root,
            PathBuf::from("korri-state"),
            None,
        )
        .0
    }
}

/// Build network and private-control routers over one shared device runtime.
/// Optional surface host authority enables the same `/rpc` handler used by
/// the embedded brain, alongside encrypted `/peer-rpc` on the existing router.
/// It does not grant the surface host the private-control socket's authority.
pub fn host_routers_with_storage_and_private(
    config_path: impl AsRef<Path>,
    storage_root: Option<impl Into<PathBuf>>,
    private_state_root: impl Into<PathBuf>,
    surface_host_access: Option<SurfaceHostAccess>,
) -> (Router, Router) {
    let private_state_root = private_state_root.into();
    let resources =
        FederationResources::open(&private_state_root).expect("open federation authority");
    let (lan, local, _, _) = host_routers_with_federation(
        config_path,
        storage_root,
        private_state_root,
        resources,
        surface_host_access,
    );
    (lan, local)
}

pub async fn require_loopback(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let local = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|peer| peer.0.ip().to_canonical().is_loopback());
    if !local {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

/// Build the same routers over federation resources the caller already owns,
/// so one process shares a single directory, credentials and authorization
/// with its discovery coordinator.
pub fn host_routers_with_federation(
    config_path: impl AsRef<Path>,
    storage_root: Option<impl Into<PathBuf>>,
    private_state_root: impl Into<PathBuf>,
    resources: FederationResources,
    surface_host_access: Option<SurfaceHostAccess>,
) -> (Router, Router, Router, host::HostRuntime) {
    let private_state_root = private_state_root.into();
    let surfaces: surface::SurfaceSlot = Arc::default();
    let native = surface_host_access.clone().map(|access| {
        surface_host_input::router_with_surfaces(
            access,
            Arc::clone(&surfaces),
            surface_host_input::SurfaceHostInputLimits {
                devices: korri_input_contract::MAX_PHYSICAL_SOURCES + 16,
                queued_events: 1024,
                ..surface_host_input::SurfaceHostInputLimits::default()
            },
        )
    });
    let (native_router, native_source) = match native {
        Some((router, source)) => (
            Some(router.layer(axum::middleware::from_fn(require_loopback))),
            Some(Arc::new(source)),
        ),
        None => (None, None),
    };
    let runtime = host::HostRuntime::from_paths_with_native_input(
        config_path.as_ref(),
        storage_root.map(Into::into),
        private_state_root.clone(),
        native_source,
    );
    // A device that freezes its shell keeps observing its own session, so a
    // game that ends while the shell cannot poll still thaws it.
    let (lan, local, cli) = secure_host_routers_with_federation(
        runtime.clone(),
        &private_state_root,
        resources,
        surface_host_access,
        native_router,
        Some(surfaces),
    );
    runtime.spawn_shell_watch();
    (lan, local, cli, runtime)
}

/// The routers of korrid's federation fixture (feature `fixture`, #434 D10):
/// `host_routers_with_federation` with no surface host, over a host whose
/// game units live in memory. It launches its game as a real host does, with
/// no systemd unit, and runs nothing. Never in a shipped korrid.
#[cfg(feature = "fixture")]
pub fn fixture_host_routers_with_federation(
    config_path: impl AsRef<Path>,
    storage_root: impl Into<PathBuf>,
    private_state_root: impl Into<PathBuf>,
    resources: FederationResources,
) -> (Router, Router, Router, host::HostRuntime) {
    let private_state_root = private_state_root.into();
    let runtime = host::HostRuntime::from_paths_with_fixture_units(
        config_path.as_ref(),
        Some(storage_root.into()),
        private_state_root.clone(),
    );
    let (lan, local, cli) = secure_host_routers_with_federation(
        runtime.clone(),
        &private_state_root,
        resources,
        None,
        None,
        Some(Arc::default()),
    );
    runtime.spawn_shell_watch();
    (lan, local, cli, runtime)
}

/// The last step of the holder's `app.session.viewer.resize` (#476): the
/// patch 0046 request on Sunshine's certificate-control socket, through
/// korrid's own adapter, configured from the environment as a holder's is.
/// The holder reads the client certificate from the caller's grant; the
/// federation fixture takes it from a viewer that paired by PIN (feature
/// `fixture`). Never in a shipped korrid.
#[cfg(feature = "fixture")]
pub fn fixture_resize_stream(
    host_uuid: &str,
    client_certificate: &str,
    display: launcher::plugin_launch::PluginDisplay,
) -> Result<live_display::ViewerResize, RpcFailure> {
    use host::moonlight_certificate::MoonlightCertificateAdapter as _;
    host::moonlight_certificate::production_adapter().resize(
        host_uuid,
        client_certificate,
        &display,
    )
}

#[cfg(test)]
fn host_routers_with_in_memory_units(config_path: impl AsRef<Path>) -> (Router, Router) {
    let private = tempfile::tempdir().expect("private host state").keep();
    let runtime = host::HostRuntime::from_paths_with_backend(
        config_path.as_ref(),
        None,
        private,
        Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
    );
    runtime.claim_save_owner();
    plain_host_routers(runtime)
}

#[cfg(test)]
fn host_router_with_in_memory_units(config_path: impl AsRef<Path>) -> Router {
    host_routers_with_in_memory_units(config_path).0
}

#[cfg(test)]
fn secure_host_router_with_in_memory_units_at(
    config_path: impl AsRef<Path>,
    private_state_root: &Path,
    now: u64,
) -> Router {
    let runtime = host::HostRuntime::from_paths_with_backend(
        config_path.as_ref(),
        None,
        private_state_root.to_owned(),
        Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
    );
    let (lan, _) = app_states(runtime);
    peer_rpc::PeerRpcServer::new_at(lan, private_state_root, now)
        .expect("load or create peer RPC identity")
        .router(None)
}

fn app_states(runtime: host::HostRuntime) -> (AppState, AppState) {
    app_states_with(runtime, acquisition::AcquisitionCoordinator::default())
}

fn app_states_with(
    runtime: host::HostRuntime,
    acquisition: acquisition::AcquisitionCoordinator,
) -> (AppState, AppState) {
    // ADR 0017: one korrid finds, downloads and launches on its library.
    let runtime = runtime.with_library_discovery();
    let peer_art = peer_art::PeerArt::open(runtime.private_state_root());
    let overlay_intent = Arc::new(overlay_intent::OverlayIntent::default());
    let network = network::NetworkService::default();
    let lan = AppState {
        idle_power: Arc::default(),
        person_names: stream_play::person_name::device::PersonNames::default(),
        netplay_holder: Arc::new(netplay::holder::Holder::default()),
        netplay_receiver: netplay::receiver::Receiver::default(),
        invites: invites::device::Invites::default(),
        session_selection: Arc::new(tokio::sync::Mutex::new(())),
        remote: None,
        saves: None,
        acquisition: acquisition.clone(),
        network: network.clone(),
        federation: None,
        federation_wake: None,
        identity_switch: None,
        owner_binding: None,
        join: None,
        plugin_admin: plugin_repositories::PluginAdminSocket::from_env(),
        mode: ServerMode::Host(runtime.clone()),
        surface_host_access: None,
        rpc_surface: RpcSurface::Lan,
        overlay_intent: overlay_intent.clone(),
        surfaces: None,
        peer_art: peer_art.clone(),
    };
    let local = AppState {
        idle_power: lan.idle_power.clone(),
        person_names: lan.person_names.clone(),
        netplay_holder: lan.netplay_holder.clone(),
        netplay_receiver: lan.netplay_receiver.clone(),
        invites: lan.invites.clone(),
        session_selection: lan.session_selection.clone(),
        remote: None,
        saves: None,
        acquisition,
        network,
        federation: None,
        federation_wake: None,
        identity_switch: None,
        owner_binding: None,
        join: None,
        plugin_admin: plugin_repositories::PluginAdminSocket::from_env(),
        mode: ServerMode::Host(runtime),
        surface_host_access: None,
        rpc_surface: RpcSurface::LocalControl,
        overlay_intent,
        surfaces: None,
        peer_art,
    };
    lan.recover_acquisition();
    (lan, local)
}

#[cfg(test)]
fn plain_host_routers(runtime: host::HostRuntime) -> (Router, Router) {
    let (lan, local) = app_states(runtime);
    (
        Router::new().route("/rpc", post(rpc)).with_state(lan),
        Router::new().route("/rpc", post(rpc)).with_state(local),
    )
}

#[cfg(test)]
pub(crate) fn plain_host_routers_for_tests(runtime: host::HostRuntime) -> (Router, Router) {
    plain_host_routers(runtime)
}

/// Give the surface host its own `/rpc` router over the LAN state, carrying the
/// surface host's capability and origin without the private-control authority.
fn surface_host_router_for(
    lan: &AppState,
    surface_host_access: Option<SurfaceHostAccess>,
    surfaces: Option<surface::SurfaceSlot>,
) -> Option<Router> {
    surface_host_access.map(|access| {
        let mut surface_host = lan.clone();
        surface_host.surface_host_access = Some(access);
        surface_host_router_with_surfaces(surface_host, surfaces)
            .layer(axum::middleware::from_fn(require_loopback))
    })
}

#[cfg(test)]
fn secure_host_routers(
    runtime: host::HostRuntime,
    private_state_root: &Path,
    surface_host_access: Option<SurfaceHostAccess>,
) -> (Router, Router) {
    secure_host_routers_with_acquisition(
        runtime,
        private_state_root,
        surface_host_access,
        acquisition::AcquisitionCoordinator::default(),
    )
}

/// Tests reach a loopback provider site through the acquisition engine's
/// test DNS answers; production composes the default coordinator.
#[cfg(test)]
fn secure_host_routers_with_acquisition(
    runtime: host::HostRuntime,
    private_state_root: &Path,
    surface_host_access: Option<SurfaceHostAccess>,
    acquisition: acquisition::AcquisitionCoordinator,
) -> (Router, Router) {
    let (lan, local) = app_states_with(runtime, acquisition);
    let shell = surface_host_router_for(&lan, surface_host_access, None);
    let peer = peer_rpc::PeerRpcServer::new(lan, private_state_root)
        .expect("load or create peer RPC identity");
    (
        peer.router(shell),
        Router::new().route("/rpc", post(rpc)).with_state(local),
    )
}

fn secure_host_routers_with_federation(
    runtime: host::HostRuntime,
    private_state_root: &Path,
    resources: FederationResources,
    surface_host_access: Option<SurfaceHostAccess>,
    native_router: Option<Router>,
    surfaces: Option<surface::SurfaceSlot>,
) -> (Router, Router, Router) {
    let private_input = runtime.private_input_router();
    let (mut lan, mut local) = app_states(runtime.clone());
    let peers = stream_play::device::registry(&runtime, &resources);
    lan.remote = Some(peers.clone());
    local.remote = Some(peers.clone());
    let watch_surfaces = surfaces.clone();
    drop(stream_play::device::spawn_watch(peers, move |failure| {
        if let Some(hub) = watch_surfaces.as_ref().and_then(|slot| slot.hub.get()) {
            hub.session_failed(failure);
        }
    }));
    let sessions = runtime.clone();
    let save_peer = Arc::new(
        saves::peer::SavePeerService::new(
            Arc::new(saves::store::NativeSaveStore::new(private_state_root)),
            resources.credentials.clone(),
            resources.directory.clone(),
            private_state_root.to_owned(),
            Arc::new(move |person, game| sessions.save_in_use(person, game)),
        )
        .expect("save peer service"),
    );
    runtime.configure_save_peer(save_peer.clone(), resources.directory.clone());
    lan.saves = Some(save_peer.clone());
    local.saves = Some(save_peer);

    let identity_switch = std::env::var_os("KORRID_LOCAL_SIGNER_SOCKET").map(|socket| {
        Arc::new(identity_switch::IdentitySwitchCoordinator::new(
            private_state_root.to_owned(),
            PathBuf::from(socket),
            resources.clone(),
        ))
    });
    lan.federation = Some(resources.directory.clone());
    local.federation = Some(resources.directory.clone());
    lan.peer_art = lan
        .peer_art
        .take()
        .map(|art| art.with_resources(&resources));
    local.peer_art = lan.peer_art.clone();
    let join = join::JoinCoordinator::new(join::JoinContext {
        credentials: resources.credentials.clone(),
        directory: Some(resources.directory.clone()),
        private_state_root: private_state_root.to_owned(),
        relays: relay::RelayList::from_linux_environment(
            std::env::var("KORRID_RELAYS").ok().as_deref(),
        )
        .ok()
        .flatten(),
        transport: Arc::new(relay::WebSocketRelayTransport::new()),
        clock: Arc::new(peer_rpc::unix_time),
        timing: join::JoinTiming::default(),
        joined: Arc::new(schedule_identity_restart),
        switch: identity_switch.clone(),
    });
    lan.join = Some(join.clone());
    local.join = Some(join);
    invites::device::spawn_watch(lan.clone());
    stream_play::person_name::device::spawn_publish(lan.clone());
    lan.identity_switch = identity_switch.clone();
    local.identity_switch = identity_switch;
    #[cfg(target_os = "linux")]
    idle_power::start(lan.clone());
    let slot = surfaces.clone();
    let shell = surface_host_router_for(&lan, surface_host_access, surfaces).map(|router| {
        match native_router {
            Some(native) => router.merge(native),
            None => router,
        }
    });
    // korri#603: the person socket reads the surface model too, so a device
    // with no shell can sign in to an account from a terminal. It shares the
    // shell's hub when there is one. A device with no shell gets its own,
    // which starts nothing until the first call asks for a model.
    let mut person = lan.clone();
    person.surfaces = Some(match slot.as_ref().and_then(|link| link.hub.get()) {
        Some(hub) => Arc::clone(hub),
        None => {
            let controllers = slot
                .as_ref()
                .map(|link| Arc::clone(&link.controllers))
                .unwrap_or_default();
            let hub = surface_hub_for(&person, controllers);
            if let Some(link) = &slot {
                let _ = link.hub.set(Arc::clone(&hub));
            }
            hub
        }
    });
    let cli = cli::router(person, resources.clone());
    // Only the peer-only router receives QUIC traffic.
    let peer = peer_rpc::PeerRpcServer::with_shared_authority(
        lan,
        private_state_root,
        resources.credentials.clone(),
        resources.authorization.clone(),
    )
    .expect("load peer replay authority");
    let reach = federation::reach::start(
        private_state_root,
        resources.directory,
        peer.clone().iroh_router(),
    );
    let local = Router::new().route("/rpc", post(rpc)).with_state(local);
    let local = match private_input {
        Some(input) => local.merge(input),
        None => local,
    };
    (
        peer.router(shell).layer(axum::Extension(reach.clone())),
        local.layer(axum::Extension(reach.clone())),
        cli.layer(axum::Extension(reach)),
    )
}

/// Generate an unguessable capability for one server lifetime.
pub fn generate_rpc_capability() -> String {
    let bytes: [u8; 32] = rand::random();
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/** Create the identity korrid carries through one prepared launch. */
pub fn generate_launch_id() -> String {
    let bytes: [u8; 16] = rand::random();
    hex::encode(bytes)
}

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("korrid server is already running")]
    AlreadyRunning,
    #[error("korrid server is not running")]
    NotRunning,
    #[error("failed to start korrid server: {details}")]
    StartFailed { details: String },
}

struct ServerHandle {
    port: u16,
    rpc_capability: String,
    private_state_root: PathBuf,
    federation: FederationResources,
    federation_wake: DiscoveryControl,
    owner_binding: Option<owner_binding::OwnerBindingCoordinator>,
    stop: oneshot::Sender<()>,
    thread: JoinHandle<()>,
}

static SERVER: OnceLock<Mutex<Option<ServerHandle>>> = OnceLock::new();

fn server_slot() -> &'static Mutex<Option<ServerHandle>> {
    SERVER.get_or_init(|| Mutex::new(None))
}

/// One in-process edge producer using the existing native input source.
pub type EmbeddedNativeInput = Box<
    dyn FnOnce(Arc<surface_host_input::SurfaceHostInputSource>) -> tokio::task::JoinHandle<()>
        + Send,
>;

/// Effects and public product configuration supplied by the embedding host.
#[derive(Default)]
pub struct EmbeddedPlatform {
    pub relays: Option<relay::RelayList>,
    /// Optional edge producer, started on korrid's runtime with its existing
    /// native source. Startup aborts and joins the returned task on shutdown.
    /// None retains the empty input baseline (including Android/JNI).
    pub native_input: Option<EmbeddedNativeInput>,
    pub owner_binding: Option<owner_binding::OwnerBindingCoordinator>,
    pub(crate) viewer: Option<Arc<dyn linux_viewer::LinuxStreamViewer>>,
    #[cfg(target_os = "android")]
    pub(crate) network_changes: Option<android_network_change::Reader>,
}

/// Start an embedded brain for the native local shell. Derive its canonical
/// HTTP origin from the still-open listener, as in the Linux composition.
pub fn start_local_shell_server(
    local_storage_root: &str,
    private_state_root: &str,
    platform: EmbeddedPlatform,
) -> Result<u16, ServerError> {
    start_local_server_for_platform(
        local_storage_root,
        private_state_root,
        embedded_registry_source(),
        platform,
    )
}

fn embedded_registry_source() -> plugin_policy::RegistrySource {
    // ADR 0054: the Android app installs plugins into its own storage and
    // reads them from there (plugin_installation::read).
    if nixfree_install::android_store().is_some() {
        return plugin_policy::RegistrySource::Installed;
    }
    // Other embedded entrypoints use an explicit empty selection, never the
    // standalone Linux installed registry.
    plugin_policy::RegistrySource::Selected(Arc::new(
        plugin::PluginRegistry::new(Vec::new(), Vec::new())
            .expect("an empty plugin selection is valid"),
    ))
}

fn start_local_server_for_platform(
    local_storage_root: &str,
    private_state_root: &str,
    registry_source: plugin_policy::RegistrySource,
    platform: EmbeddedPlatform,
) -> Result<u16, ServerError> {
    let mut slot = server_slot().lock().expect("server mutex poisoned");
    if slot.is_some() {
        return Err(ServerError::AlreadyRunning);
    }

    let listener =
        StdTcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).map_err(|error| {
            ServerError::StartFailed {
                details: error.to_string(),
            }
        })?;
    listener
        .set_nonblocking(true)
        .map_err(|error| ServerError::StartFailed {
            details: error.to_string(),
        })?;
    let port = listener
        .local_addr()
        .map_err(|error| ServerError::StartFailed {
            details: error.to_string(),
        })?
        .port();
    let rpc_capability = generate_rpc_capability();
    let server_capability = rpc_capability.clone();
    let server_folder_selection_grants = discovery::FolderSelectionGrantStore::default();
    let allowed_origin = format!("http://127.0.0.1:{port}");
    let local_storage_root = local_storage_root.to_owned();
    let private_state_root = private_state_root.to_owned();
    let handle_private_state_root = PathBuf::from(&private_state_root);
    let moonlight_config_snapshot =
        config::snapshot::ConfigSnapshotCoordinator::new(&local_storage_root);
    let server_config_snapshot = moonlight_config_snapshot.clone();
    let server_registry_source = registry_source.clone();
    let federation =
        FederationResources::open(Path::new(&private_state_root)).map_err(|error| {
            ServerError::StartFailed {
                details: error.to_string(),
            }
        })?;
    let upstream = upstreams::UpstreamRegistry::from_env_or_file(
        &Path::new(&local_storage_root).join("upstreams.json"),
        federation.credentials.clone(),
    )
    .with_federation(federation.directory.clone());
    let has_viewer = platform.viewer.is_some();
    let upstream = match platform.viewer {
        Some(viewer) => upstream.with_linux_viewer(viewer),
        None => upstream,
    };
    let server_federation = federation.clone();
    let relay_config = moonlight_config_snapshot.clone();
    let product_relays = platform.relays;
    let native_input = platform.native_input;
    #[cfg(target_os = "android")]
    let network_changes = platform.network_changes;
    let owner_binding = platform.owner_binding;
    let server_owner_binding = owner_binding.clone();
    let (federation_wake, discovery) = Discovery::new(
        federation.directory.clone(),
        federation.credentials.clone(),
        Arc::new(move || {
            let mut inputs = DiscoveryInputs::query_only(&relay_config)?;
            // Like the Linux product's KORRID_RELAYS, this is supplied by the
            // product composition, not copied into or migrated through user data.
            if let Some(relays) = &product_relays {
                inputs.relays = Some(relays.clone());
            }
            Ok(inputs)
        }),
        Arc::new(relay::WebSocketRelayTransport::new()),
        DiscoveryTiming::default(),
        Arc::new(peer_rpc::unix_time),
    )
    .start();
    let server_federation_wake = federation_wake.clone();
    let server_upstream = upstream.clone();
    // As on Linux, a selected streamed session is polled so that its end stops the
    // exact viewer, even while the shell is paused behind it.
    let watched_upstream = has_viewer.then(|| upstream.clone());
    let (stop, stopped) = oneshot::channel();
    let thread = std::thread::Builder::new()
        .name("korrid".into())
        .spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("create Tokio runtime");
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener)
                    .expect("convert localhost listener");
                let shutdown_discovery = server_federation_wake.clone();
                let peer_resources = server_federation.clone();
                let (mut app_state, ()) = brain_app_state(
                    &server_capability,
                    &allowed_origin,
                    &local_storage_root,
                    &private_state_root,
                    server_registry_source.clone(),
                    server_config_snapshot,
                    server_folder_selection_grants,
                    Some(server_upstream),
                    Some(server_federation),
                    Some(server_federation_wake.clone()),
                );
                app_state.owner_binding = server_owner_binding;
                // The native shell watches models on the existing authenticated
                // root socket. Share one hub with /rpc, even when this platform
                // has no producer of physical input events.
                let surfaces: surface::SurfaceSlot = Arc::default();
                let (surface_socket, input_source) = surface_host_input::router_with_surfaces(
                    app_state
                        .surface_host_access
                        .clone()
                        .expect("embedded surface authority"),
                    Arc::clone(&surfaces),
                    surface_host_input::SurfaceHostInputLimits::default(),
                );
                let input_source = Arc::new(input_source);
                let input_task = native_input.map(|start| start(Arc::clone(&input_source)));
                let peer = peer_rpc::PeerRpcServer::with_shared_authority(
                    app_state.clone(),
                    Path::new(&private_state_root),
                    peer_resources.credentials.clone(),
                    peer_resources.authorization,
                )
                .expect("load embedded peer authority");
                let reach = federation::reach::start(
                    Path::new(&private_state_root),
                    peer_resources.directory.clone(),
                    peer.iroh_router(),
                );
                #[cfg(target_os = "android")]
                let network_changes = network_changes
                    .map(|reader| tokio::spawn(reader.run(peer_resources.directory)));
                let watch_surfaces = Arc::clone(&surfaces);
                let server = axum::serve(
                    surface_host_input::low_latency_listener(listener),
                    surface_host_router_with_surfaces(app_state, Some(surfaces))
                        .merge(surface_socket)
                        .layer(axum::Extension(reach)),
                )
                .with_graceful_shutdown(async move {
                    let _ = stopped.await;
                    // Keep existing RPC draining, but do not wait for it to
                    // cancel a blocked relay operation.
                    shutdown_discovery.cancel();
                });
                // Both tasks live inside this runtime and are joined before it exits.
                let discovery = tokio::spawn(discovery);
                let watch = watched_upstream.map(|peers| {
                    stream_play::device::spawn_watch(peers, move |failure| {
                        if let Some(hub) = watch_surfaces.hub.get() {
                            hub.session_failed(failure);
                        }
                    })
                });
                let result = server.await;
                #[cfg(target_os = "android")]
                if let Some(task) = network_changes {
                    task.abort();
                    let _ = task.await;
                }
                if let Some(task) = input_task {
                    task.abort();
                    let _ = task.await;
                }
                // Producer cleanup runs before the native source is retired.
                drop(input_source);
                if let Some(watch) = watch {
                    watch.abort();
                    let _ = watch.await;
                }
                server_federation_wake.cancel();
                discovery.await.expect("join relay discovery");
                result.expect("serve korrid");
            });
        })
        .map_err(|error| ServerError::StartFailed {
            details: error.to_string(),
        })?;

    *slot = Some(ServerHandle {
        port,
        rpc_capability,
        private_state_root: handle_private_state_root,
        federation,
        federation_wake,
        owner_binding,
        stop,
        thread,
    });
    Ok(port)
}

pub fn stop_local_server() -> Result<(), ServerError> {
    let handle = server_slot()
        .lock()
        .expect("server mutex poisoned")
        .take()
        .ok_or(ServerError::NotRunning)?;
    let _ = handle.stop.send(());
    handle.thread.join().map_err(|_| ServerError::StartFailed {
        details: "server thread panicked".into(),
    })?;
    Ok(())
}

fn running_private_state_root() -> Result<PathBuf, ServerError> {
    server_slot()
        .lock()
        .expect("server mutex poisoned")
        .as_ref()
        .map(|handle| handle.private_state_root.clone())
        .ok_or(ServerError::NotRunning)
}

pub fn local_identity_status_json() -> Result<String, ServerError> {
    let root = running_private_state_root()?;
    let identity = identity::DeviceIdentity::load_or_create(&root).map_err(|error| {
        ServerError::StartFailed {
            details: error.to_string(),
        }
    })?;
    serde_json::to_string(identity.state()).map_err(|error| ServerError::StartFailed {
        details: error.to_string(),
    })
}

pub fn local_owner_binding_template(created_at: u64) -> Result<String, ServerError> {
    let root = running_private_state_root()?;
    let identity = identity::DeviceIdentity::load_or_create(&root).map_err(|error| {
        ServerError::StartFailed {
            details: error.to_string(),
        }
    })?;
    identity
        .owner_statement_template(identity::OwnerStatementStatus::Owned, created_at)
        .map_err(|error| ServerError::StartFailed {
            details: error.to_string(),
        })
}

pub fn apply_local_owner_binding(
    unsigned_template_json: &str,
    expected_owner_public_key: &str,
    signed_event_json: &str,
) -> Result<String, ServerError> {
    let (root, credentials, wake) = {
        let slot = server_slot().lock().expect("server mutex poisoned");
        let server = slot.as_ref().ok_or(ServerError::NotRunning)?;
        (
            server.private_state_root.clone(),
            server.federation.credentials.clone(),
            server.federation_wake.clone(),
        )
    };
    let mut identity = identity::DeviceIdentity::load_or_create(&root).map_err(|error| {
        ServerError::StartFailed {
            details: error.to_string(),
        }
    })?;
    identity
        .apply_signed_owner_binding(
            unsigned_template_json,
            expected_owner_public_key,
            signed_event_json,
        )
        .map_err(|error| ServerError::StartFailed {
            details: error.to_string(),
        })?;
    // Persist first, then replace inside the original credentials mutex. Existing
    // clients and discovery see the binding without rotating surface host authority.
    credentials
        .reload_identity(&root)
        .map_err(|error| ServerError::StartFailed {
            details: error.to_string(),
        })?;
    wake.wake().map_err(|error| ServerError::StartFailed {
        details: error.to_string(),
    })?;
    serde_json::to_string(identity.state()).map_err(|error| ServerError::StartFailed {
        details: error.to_string(),
    })
}

fn running_owner_binding() -> Result<owner_binding::OwnerBindingCoordinator, ServerError> {
    server_slot()
        .lock()
        .expect("server mutex poisoned")
        .as_ref()
        .ok_or(ServerError::NotRunning)?
        .owner_binding
        .clone()
        .ok_or_else(|| ServerError::StartFailed {
            details: "Native signer is unavailable".into(),
        })
}

pub fn update_local_owner_signer(generation: u64, snapshot: &str) -> Result<u64, ServerError> {
    running_owner_binding()?
        .update(generation, snapshot)
        .map_err(|details| ServerError::StartFailed { details })
}

pub fn take_local_owner_binding_request(generation: u64) -> Result<Option<String>, ServerError> {
    Ok(running_owner_binding()?.take_request(generation))
}

pub fn detach_local_owner_signer(generation: u64) -> Result<(), ServerError> {
    running_owner_binding()?.detach(generation);
    Ok(())
}

pub fn local_server_port() -> Option<u16> {
    server_slot()
        .lock()
        .expect("server mutex poisoned")
        .as_ref()
        .map(|server| server.port)
}

pub fn local_server_capability() -> Option<String> {
    server_slot()
        .lock()
        .expect("server mutex poisoned")
        .as_ref()
        .map(|server| server.rpc_capability.clone())
}

pub mod android_local;

pub mod android_plugin_admin;
#[cfg(any(test, target_os = "android"))]
mod android_storage;
#[cfg(test)]
mod controller_count_tests;
pub mod dev_plugins;
mod file_changes;
pub mod host;
pub mod launcher;
pub mod nixfree_install;
pub mod plugin;
pub mod plugin_discovery;
pub mod plugin_installation;
pub mod plugin_policy;
mod plugin_references;
#[cfg(test)]
mod plugin_repositories_tests;
/// Real plugin declarations used as test data. Shipped with the library so
/// that integration tests can build the same registry a unit test builds.
pub mod plugin_test_fixtures;
mod runner_platform;
pub mod script;
pub mod upstream;
pub mod upstream_native;
pub mod upstreams;

#[cfg(test)]
mod embedded_tests;
#[cfg(test)]
mod embedded_watch_tests;
#[cfg(test)]
mod peer_art_tests;
#[cfg(test)]
mod peer_catalog_tests;

#[cfg(test)]
mod tests {
    mod peer_list {
        include!("peer_list_tests.rs");
    }
    mod federation_lifecycle {
        include!("federation/lifecycle_tests.rs");
    }
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::{header, Request, StatusCode},
    };
    use nostr::{
        event::{EventBuilder, FinalizeEvent, Kind, Tag},
        key::Keys,
        types::Timestamp,
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn native_surface_host_route_refuses_non_loopback_and_missing_socket_provenance() {
        for (peer, expected) in [
            (None, StatusCode::FORBIDDEN),
            (Some("192.0.2.1:1234"), StatusCode::FORBIDDEN),
            (Some("127.0.0.1:1234"), StatusCode::OK),
            (Some("[::1]:1234"), StatusCode::OK),
            (Some("[::ffff:127.0.0.1]:1234"), StatusCode::OK),
            (Some("[::ffff:192.0.2.1]:1234"), StatusCode::FORBIDDEN),
        ] {
            let app = Router::new()
                .route("/", axum::routing::get(|| async { StatusCode::OK }))
                .layer(axum::middleware::from_fn(require_loopback));
            let mut request = Request::builder().uri("/").body(Body::empty()).unwrap();
            if let Some(peer) = peer {
                request.extensions_mut().insert(axum::extract::ConnectInfo(
                    peer.parse::<std::net::SocketAddr>().unwrap(),
                ));
            }
            assert_eq!(app.oneshot(request).await.unwrap().status(), expected);
        }
    }

    #[tokio::test]
    async fn shell_rpc_is_unreachable_from_non_loopback_even_with_the_capability() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"test\"\ngames = []\n").unwrap();
        let runtime = host::HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
        );
        let (app, _) = secure_host_routers(
            runtime,
            &root.path().join("private"),
            Some(SurfaceHostAccess::new(
                "right-token",
                "http://shell.test",
                SurfaceHostPermission::Full,
            )),
        );
        for (peer, expected) in [
            ("192.0.2.1:1234", StatusCode::FORBIDDEN),
            ("[2001:db8::1]:1234", StatusCode::FORBIDDEN),
            ("127.0.0.1:1234", StatusCode::OK),
        ] {
            let request = Request::builder()
                .method("POST")
                .uri("/rpc")
                .extension(axum::extract::ConnectInfo(
                    peer.parse::<std::net::SocketAddr>().unwrap(),
                ))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, "Bearer right-token")
                .body(Body::from(r#"{"_tag":"system.health","payload":{}}"#))
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                expected,
                "{peer}"
            );
            let preflight = Request::builder()
                .method("OPTIONS")
                .uri("/rpc")
                .extension(axum::extract::ConnectInfo(
                    peer.parse::<std::net::SocketAddr>().unwrap(),
                ))
                .header(header::ORIGIN, "http://shell.test")
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(preflight).await.unwrap().status(),
                expected,
                "preflight {peer}"
            );
        }
    }

    const PNG_1X1: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 250, 207, 0, 0, 2, 7,
        1, 2, 154, 28, 49, 113, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    /// The embedded server is a process singleton, so the tests that start it
    /// must not overlap. Poisoning is irrelevant here: the guard only orders
    /// them, so a panicking test still hands the next one a usable lock.
    static EMBEDDED_SERVER_TEST_LOCK: Mutex<()> = Mutex::new(());

    pub(super) fn embedded_server_guard() -> std::sync::MutexGuard<'static, ()> {
        EMBEDDED_SERVER_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_wl4_plugin_config(root: &Path) {
        config::test_fixtures::gba(root);
    }

    fn control(interaction: SessionControlInteraction) -> SessionControl {
        SessionControl {
            id: "control".into(),
            label: "Control".into(),
            description: None,
            enabled: true,
            disabled_reason: None,
            destructive: false,
            dismiss_on_success: false,
            interaction,
        }
    }

    fn invocation(value: Option<SessionControlValue>) -> SessionControlInvokeRequest {
        SessionControlInvokeRequest {
            launch_id: "current".into(),
            control_id: "control".into(),
            value,
        }
    }

    fn assert_invalid_range(interaction: SessionControlInteraction, submitted: f64) {
        assert_eq!(
            validate_session_control_invocation(
                "current",
                &invocation(Some(SessionControlValue::Range(submitted))),
                &control(interaction),
            )
            .expect_err("range invocation must be rejected")
            .reason,
            SessionControlFailureReason::InvalidValue
        );
    }

    #[test]
    fn session_control_values_are_validated_before_effect_resolution() {
        assert!(validate_session_control_invocation(
            "current",
            &invocation(None),
            &control(SessionControlInteraction::Command),
        )
        .is_ok());
        assert!(validate_session_control_invocation(
            "current",
            &invocation(Some(SessionControlValue::Toggle(true))),
            &control(SessionControlInteraction::Toggle {
                value: false,
                true_label: "On".into(),
                false_label: "Off".into(),
            }),
        )
        .is_ok());
        assert!(validate_session_control_invocation(
            "current",
            &invocation(Some(SessionControlValue::Choice("direct".into()))),
            &control(SessionControlInteraction::Choice {
                value: "trackpad".into(),
                options: vec![
                    SessionControlChoice {
                        value: "trackpad".into(),
                        label: "Trackpad".into(),
                    },
                    SessionControlChoice {
                        value: "direct".into(),
                        label: "Direct".into(),
                    },
                ],
            }),
        )
        .is_ok());
        assert!(validate_session_control_invocation(
            "current",
            &invocation(Some(SessionControlValue::Range(55.0))),
            &control(SessionControlInteraction::Range {
                value: 50.0,
                min: 0.0,
                max: 100.0,
                step: 5.0,
            }),
        )
        .is_ok());
    }

    #[test]
    fn range_validation_rejects_large_step_off_grid_values() {
        assert_invalid_range(
            SessionControlInteraction::Range {
                value: 0.0,
                min: 0.0,
                max: 2_000_000_000_000.0,
                step: 1_000_000_000_000.0,
            },
            1.0,
        );
    }

    #[test]
    fn range_validation_bounds_grid_tolerance_for_translated_large_ranges() {
        let min = 1_000_000_000_000_000.0;
        let interaction = SessionControlInteraction::Range {
            value: min,
            min,
            max: min + 10.0,
            step: 1.0,
        };

        assert_invalid_range(interaction.clone(), min + 0.5);
        for submitted in [min, min + 1.0, min + 10.0] {
            assert!(validate_session_control_invocation(
                "current",
                &invocation(Some(SessionControlValue::Range(submitted))),
                &control(interaction.clone()),
            )
            .is_ok());
        }
    }

    #[test]
    fn range_validation_rejects_steps_that_cannot_advance_from_min() {
        let min = 1_000_000_000_000_000.0;
        assert_invalid_range(
            SessionControlInteraction::Range {
                value: min,
                min,
                max: min + 10.0,
                step: 0.01,
            },
            min,
        );
    }

    #[test]
    fn range_validation_rejects_malformed_metadata_and_values() {
        let malformed = [
            SessionControlInteraction::Range {
                value: f64::NAN,
                min: 0.0,
                max: 10.0,
                step: 1.0,
            },
            SessionControlInteraction::Range {
                value: 5.0,
                min: f64::NEG_INFINITY,
                max: 10.0,
                step: 1.0,
            },
            SessionControlInteraction::Range {
                value: 5.0,
                min: 0.0,
                max: f64::INFINITY,
                step: 1.0,
            },
            SessionControlInteraction::Range {
                value: 5.0,
                min: 0.0,
                max: 10.0,
                step: f64::NAN,
            },
            SessionControlInteraction::Range {
                value: 5.0,
                min: 0.0,
                max: 10.0,
                step: 0.0,
            },
            SessionControlInteraction::Range {
                value: 5.0,
                min: 0.0,
                max: 10.0,
                step: -1.0,
            },
            SessionControlInteraction::Range {
                value: 5.0,
                min: 10.0,
                max: 0.0,
                step: 1.0,
            },
            SessionControlInteraction::Range {
                value: 11.0,
                min: 0.0,
                max: 10.0,
                step: 1.0,
            },
            SessionControlInteraction::Range {
                value: 5.5,
                min: 0.0,
                max: 10.0,
                step: 1.0,
            },
        ];
        for interaction in malformed {
            assert_invalid_range(interaction, 5.0);
        }

        let valid_metadata = SessionControlInteraction::Range {
            value: 5.0,
            min: 0.0,
            max: 10.0,
            step: 1.0,
        };
        for submitted in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY, 5.5] {
            assert_invalid_range(valid_metadata.clone(), submitted);
        }
    }

    #[test]
    fn range_validation_preserves_exact_endpoints_and_decimal_steps() {
        let endpoint_range = control(SessionControlInteraction::Range {
            value: 10.0,
            min: 0.0,
            max: 10.0,
            step: 3.0,
        });
        for submitted in [0.0, 10.0] {
            assert!(validate_session_control_invocation(
                "current",
                &invocation(Some(SessionControlValue::Range(submitted))),
                &endpoint_range,
            )
            .is_ok());
        }

        assert!(validate_session_control_invocation(
            "current",
            &invocation(Some(SessionControlValue::Range(0.3))),
            &control(SessionControlInteraction::Range {
                value: 0.2,
                min: 0.0,
                max: 1.0,
                step: 0.1,
            }),
        )
        .is_ok());
    }

    #[test]
    fn malformed_disabled_and_stale_session_invocations_are_rejected() {
        let invalid_cases = [
            (
                control(SessionControlInteraction::Command),
                invocation(Some(SessionControlValue::Toggle(true))),
                SessionControlFailureReason::InvalidValue,
            ),
            (
                control(SessionControlInteraction::Choice {
                    value: "trackpad".into(),
                    options: vec![SessionControlChoice {
                        value: "trackpad".into(),
                        label: "Trackpad".into(),
                    }],
                }),
                invocation(Some(SessionControlValue::Choice("outside".into()))),
                SessionControlFailureReason::InvalidValue,
            ),
            (
                control(SessionControlInteraction::Range {
                    value: 50.0,
                    min: 0.0,
                    max: 100.0,
                    step: 5.0,
                }),
                invocation(Some(SessionControlValue::Range(101.0))),
                SessionControlFailureReason::InvalidValue,
            ),
            (
                control(SessionControlInteraction::Range {
                    value: 50.0,
                    min: 0.0,
                    max: 100.0,
                    step: 5.0,
                }),
                invocation(Some(SessionControlValue::Range(52.0))),
                SessionControlFailureReason::InvalidValue,
            ),
        ];
        for (control, request, reason) in invalid_cases {
            assert_eq!(
                validate_session_control_invocation("current", &request, &control)
                    .expect_err("invocation must be rejected")
                    .reason,
                reason
            );
        }

        let mut disabled = control(SessionControlInteraction::Command);
        disabled.enabled = false;
        disabled.disabled_reason = Some("No live executor".into());
        assert_eq!(
            validate_session_control_invocation("current", &invocation(None), &disabled)
                .unwrap_err()
                .reason,
            SessionControlFailureReason::Disabled
        );

        let mut stale = invocation(None);
        stale.launch_id = "old".into();
        assert_eq!(
            validate_session_control_invocation(
                "current",
                &stale,
                &control(SessionControlInteraction::Command),
            )
            .unwrap_err()
            .reason,
            SessionControlFailureReason::StaleSession
        );
    }

    #[test]
    fn status_with_active_session_maps_to_ok_with_details() {
        let outcome = session_status_outcome(Ok(upstream::UpstreamSessionStatus::SessionStatus {
            active: Some(upstream::UpstreamActiveSession {
                steps: None,
                initial_handoff: None,
                netplay: None,
                person_public_key: None,
                stream_players: Vec::new(),
                launch_id: "l1".into(),
                host: Some("aka".into()),
                game_id: Some("g1".into()),
                title: Some("Skate 3".into()),
                phase: Some("running".into()),
            }),
        }));
        let SessionStatusOutcome::Ok(status) = outcome else {
            panic!("expected Ok");
        };
        let active = status.active.expect("active session");
        assert_eq!(active.host.as_deref(), Some("aka"));
        assert_eq!(active.game_id.as_deref(), Some("g1"));
        assert_eq!(active.title.as_deref(), Some("Skate 3"));
        assert_eq!(active.phase.as_deref(), Some("running"));
    }

    #[test]
    fn host_focus_failure_publishes_the_retained_shell_phase() {
        let outcome =
            host_session_status_outcome(Ok(host::control::HostSessionStatus::FocusFailed {
                launch_id: "launch-a".into(),
                game_id: Some("wario".into()),
            }));
        let SessionStatusOutcome::Ok(status) = outcome else {
            panic!("expected Ok");
        };
        let active = status.active.expect("active session");
        assert_eq!(active.launch_id, "launch-a");
        assert_eq!(active.phase.as_deref(), Some("focus-failed"));
    }

    #[test]
    fn restart_shell_focus_reconstructs_exact_intent_for_surface_poll() {
        let intent = overlay_intent::OverlayIntent::default();
        restore_recovered_overlay_intent(&intent, Some("a".into()));
        let outcome = correlate_overlay_status(
            &intent,
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(ActiveSession {
                    netplay: None,
                    person_public_key: None,
                    stream_players: Vec::new(),
                    launch_id: "a".into(),
                    host: None,
                    game_id: Some("one".into()),
                    title: None,
                    phase: Some("focus-failed".into()),
                    steps: None,
                    initial_handoff: None,
                    focus_ownership: None,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            }),
        );
        let SessionStatusOutcome::Ok(status) = outcome else {
            panic!("expected status");
        };
        assert_eq!(status.overlay.expect("recovered overlay").launch_id, "a");

        let existing = overlay_intent::OverlayIntent::default();
        *existing.lock().unwrap() = Some("a".into());
        restore_recovered_overlay_intent(&existing, Some("b".into()));
        assert_eq!(existing.lock().unwrap().as_deref(), Some("a"));
    }

    #[test]
    fn overlay_intent_never_retargets_after_a_exits_or_is_replaced_by_b() {
        let session = |launch_id: &str| ActiveSession {
            netplay: None,
            person_public_key: None,
            stream_players: Vec::new(),
            steps: None,
            initial_handoff: None,
            focus_ownership: None,
            launch_id: launch_id.into(),
            host: None,
            game_id: Some(launch_id.into()),
            title: None,
            phase: Some("frozen".into()),
        };

        let replaced_intent = overlay_intent::OverlayIntent::default();
        *replaced_intent.lock().unwrap() = Some("a".into());
        let replaced = correlate_overlay_status(
            &replaced_intent,
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(session("b")),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            }),
        );
        let SessionStatusOutcome::Ok(replaced) = replaced else {
            panic!("expected status");
        };
        assert!(replaced.overlay.is_none());
        assert_eq!(*replaced_intent.lock().unwrap(), None);

        let exited_intent = overlay_intent::OverlayIntent::default();
        *exited_intent.lock().unwrap() = Some("a".into());
        let exited = correlate_overlay_status(
            &exited_intent,
            SessionStatusOutcome::Err(RpcFailure::new("SessionCompleted", "a exited")),
        );
        assert!(matches!(exited, SessionStatusOutcome::Err(_)));
        assert_eq!(*exited_intent.lock().unwrap(), None);

        // Native peer completion is translated into Ok with no active
        // session before the brain correlates its process-local Home intent.
        let absent_intent = overlay_intent::OverlayIntent::default();
        *absent_intent.lock().unwrap() = Some("a".into());
        let changes = absent_intent.subscribe();
        let absent = correlate_overlay_status(
            &absent_intent,
            session_status_outcome(Ok(upstream::UpstreamSessionStatus::SessionStatus {
                active: None,
            })),
        );
        let SessionStatusOutcome::Ok(absent) = absent else {
            panic!("expected status");
        };
        assert!(absent.active.is_none());
        assert!(absent.overlay.is_none());
        assert_eq!(*absent_intent.lock().unwrap(), None);
        assert!(changes.has_changed().unwrap());

        let remote_replaced_intent = overlay_intent::OverlayIntent::default();
        *remote_replaced_intent.lock().unwrap() = Some("a".into());
        let remote_replaced = correlate_overlay_status(
            &remote_replaced_intent,
            session_status_outcome(Err(upstreams::UpstreamError::SelectedRemoteSessionReplaced)),
        );
        assert!(matches!(remote_replaced, SessionStatusOutcome::Err(_)));
        assert_eq!(*remote_replaced_intent.lock().unwrap(), None);
    }

    #[test]
    fn host_and_brain_stop_keep_overlay_intent_until_exact_completion_is_authoritative() {
        let host_pending =
            host_session_stop_outcome(Ok(host::control::HostSessionStop::AlreadyStopping {
                launch_id: "a".into(),
            }));
        let host_unavailable = host_session_stop_outcome(Err(RpcFailure::new(
            "HostUnavailable",
            "host is unavailable",
        )));
        let brain_pending = session_stop_outcome(Ok(upstream::UpstreamSessionStop::StopPending {
            launch_id: Some("a".into()),
        }));
        let brain_confirmation =
            session_stop_outcome(Ok(upstream::UpstreamSessionStop::ConfirmationRequired {
                action: Some("stop-session".into()),
            }));
        let brain_unavailable =
            session_stop_outcome(Ok(upstream::UpstreamSessionStop::HostUnavailable {}));

        for retryable_or_refused in [
            host_pending,
            host_unavailable,
            brain_pending,
            brain_confirmation,
            brain_unavailable,
        ] {
            let intent = overlay_intent::OverlayIntent::default();
            *intent.lock().unwrap() = Some("a".into());
            reconcile_stop_overlay_intent(&intent, Some("a"), &retryable_or_refused);
            assert_eq!(intent.lock().unwrap().as_deref(), Some("a"));
        }

        for stopped_or_absent in [
            host_session_stop_outcome(Ok(host::control::HostSessionStop::Completed {
                launch_id: "a".into(),
            })),
            host_session_stop_outcome(Ok(host::control::HostSessionStop::NoActive)),
            session_stop_outcome(Ok(upstream::UpstreamSessionStop::NothingToStop {})),
            session_stop_outcome(Err(upstreams::UpstreamError::StaleLaunchIdentity)),
            session_stop_outcome(Err(upstreams::UpstreamError::SelectedRemoteSessionReplaced)),
        ] {
            let intent = overlay_intent::OverlayIntent::default();
            *intent.lock().unwrap() = Some("a".into());
            reconcile_stop_overlay_intent(&intent, Some("a"), &stopped_or_absent);
            assert_eq!(*intent.lock().unwrap(), None);
        }

        let unrelated = overlay_intent::OverlayIntent::default();
        *unrelated.lock().unwrap() = Some("a".into());
        reconcile_stop_overlay_intent(
            &unrelated,
            Some("b"),
            &SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended,
            }),
        );
        assert_eq!(unrelated.lock().unwrap().as_deref(), Some("a"));
    }

    #[test]
    fn pending_exact_stop_hides_the_overlay_without_discarding_its_intent() {
        let intent = overlay_intent::OverlayIntent::default();
        *intent.lock().unwrap() = Some("a".into());
        let stopping = correlate_overlay_status(
            &intent,
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(ActiveSession {
                    netplay: None,
                    person_public_key: None,
                    stream_players: Vec::new(),
                    launch_id: "a".into(),
                    host: None,
                    game_id: Some("one".into()),
                    title: None,
                    phase: Some("stopping".into()),
                    steps: None,
                    initial_handoff: None,
                    focus_ownership: None,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            }),
        );
        let SessionStatusOutcome::Ok(stopping) = stopping else {
            panic!("expected status");
        };
        assert!(stopping.overlay.is_none());
        assert_eq!(intent.lock().unwrap().as_deref(), Some("a"));

        let frozen_again = correlate_overlay_status(
            &intent,
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: Some(ActiveSession {
                    netplay: None,
                    person_public_key: None,
                    stream_players: Vec::new(),
                    launch_id: "a".into(),
                    host: None,
                    game_id: Some("one".into()),
                    title: None,
                    phase: Some("frozen".into()),
                    steps: None,
                    initial_handoff: None,
                    focus_ownership: None,
                }),
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            }),
        );
        let SessionStatusOutcome::Ok(frozen_again) = frozen_again else {
            panic!("expected status");
        };
        assert_eq!(
            frozen_again
                .overlay
                .expect("retained exact overlay")
                .launch_id,
            "a"
        );
    }

    #[test]
    fn failed_exact_focus_keeps_overlay_intent_but_successful_return_clears_it() {
        assert!(!thaw_invalidates_overlay_intent(
            &SessionTransitionOutcome::Err(RpcFailure::new(
                "HostFocusFailed",
                "no unique exact-launch window could be focused"
            ),)
        ));
        assert!(!thaw_invalidates_overlay_intent(
            &SessionTransitionOutcome::Err(RpcFailure::new("HostFreezerFailed", "thaw refused"),)
        ));
        assert!(thaw_invalidates_overlay_intent(&session_freeze_outcome(
            Err(upstreams::UpstreamError::SelectedRemoteSessionReplaced,)
        )));
        assert!(thaw_invalidates_overlay_intent(
            &SessionTransitionOutcome::Ok(SessionTransitionResult {
                launch_id: "a".into(),
                state: SessionFreezerState::Running,
                changed: true,
            },)
        ));
    }

    #[test]
    fn android_overlay_intent_keeps_the_exact_running_launch_while_linux_does_not() {
        for live_overlay in [false, true] {
            let intent = overlay_intent::OverlayIntent::default();
            *intent.lock().unwrap() = Some("a".into());
            let status: SessionStatus = serde_json::from_value(serde_json::json!({
                "active": {"launchId": "a", "phase": "running"}
            }))
            .unwrap();
            let SessionStatusOutcome::Ok(status) = correlate_overlay_status_for(
                &intent,
                SessionStatusOutcome::Ok(status),
                live_overlay,
            ) else {
                panic!("expected status")
            };
            assert_eq!(status.overlay.is_some(), live_overlay);
            assert_eq!(intent.lock().unwrap().is_some(), live_overlay);
        }
    }

    #[test]
    fn overlay_intent_publishes_only_the_same_frozen_or_focus_failed_launch() {
        for phase in ["frozen", "focus-failed"] {
            let intent = overlay_intent::OverlayIntent::default();
            *intent.lock().unwrap() = Some("a".into());
            let active = ActiveSession {
                netplay: None,
                person_public_key: None,
                stream_players: Vec::new(),
                steps: None,
                initial_handoff: None,
                focus_ownership: None,
                launch_id: "a".into(),
                host: None,
                game_id: Some("one".into()),
                title: None,
                phase: Some(phase.into()),
            };
            let outcome = correlate_overlay_status(
                &intent,
                SessionStatusOutcome::Ok(SessionStatus {
                    netplay: None,
                    stream_play_launch_id: None,
                    stream_play_ended: None,
                    active: Some(active.clone()),
                    pending_launches: None,
                    observation_failure: None,
                    overlay: None,
                }),
            );
            let SessionStatusOutcome::Ok(status) = outcome else {
                panic!("expected status");
            };
            let overlay = status.overlay.expect("matching overlay");
            assert_eq!(overlay.launch_id, active.launch_id);
            assert_eq!(overlay.phase, active.phase);
            assert_eq!(intent.lock().unwrap().as_deref(), Some("a"));
        }
    }

    #[test]
    fn status_without_active_session_maps_to_nothing_playing() {
        let outcome = session_status_outcome(Ok(upstream::UpstreamSessionStatus::SessionStatus {
            active: None,
        }));
        assert!(matches!(
            outcome,
            SessionStatusOutcome::Ok(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: None,
                overlay: None,
                pending_launches: None,
                observation_failure: None
            })
        ));
    }

    #[test]
    fn absent_optional_fields_are_omitted_from_the_wire() {
        assert_eq!(
            serde_json::to_value(SessionStatus {
                netplay: None,
                stream_play_launch_id: None,
                stream_play_ended: None,
                active: None,
                pending_launches: None,
                observation_failure: None,
                overlay: None,
            })
            .unwrap(),
            serde_json::json!({})
        );
        assert_eq!(
            serde_json::to_value(ActiveSession {
                netplay: None,
                person_public_key: None,
                stream_players: Vec::new(),
                steps: None,
                initial_handoff: None,
                focus_ownership: None,
                launch_id: "l1".into(),
                host: None,
                game_id: None,
                title: None,
                phase: None,
            })
            .unwrap(),
            serde_json::json!({ "launchId": "l1" })
        );
        assert_eq!(
            serde_json::to_value(SessionEndRequest {
                force: None,
                expected_launch_id: None,
            })
            .unwrap(),
            serde_json::json!({})
        );
    }

    async fn rpc_body(app: Router, body: &str) -> serde_json::Value {
        rpc_body_authorized(app, body, None).await
    }

    async fn unix_rpc_body(path: PathBuf, body: &str) -> serde_json::Value {
        use std::io::{Read, Write};

        let body = body.to_owned();
        let response = tokio::task::spawn_blocking(move || {
            let mut stream = std::os::unix::net::UnixStream::connect(path).unwrap();
            write!(
                stream,
                "POST /rpc HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            let mut response = Vec::new();
            stream.read_to_end(&mut response).unwrap();
            response
        })
        .await
        .unwrap();
        let payload = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .map(|position| &response[position + 4..])
            .expect("HTTP response body");
        serde_json::from_slice(payload).unwrap()
    }

    async fn tcp_rpc_body(address: std::net::SocketAddr, body: &str) -> serde_json::Value {
        reqwest::Client::new()
            .post(format!("http://{address}/rpc"))
            .header(header::CONTENT_TYPE.as_str(), "application/json")
            .body(body.to_owned())
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn rpc_body_authorized(
        app: Router,
        body: &str,
        capability: Option<&str>,
    ) -> serde_json::Value {
        let mut request = Request::builder()
            .method("POST")
            .uri("/rpc")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(capability) = capability {
            request = request.header(header::AUTHORIZATION, format!("Bearer {capability}"));
        }
        let response = app
            .oneshot(request.body(Body::from(body.to_owned())).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn discovery_test_router(
        readable: &Path,
        private: &Path,
        grants: discovery::FolderSelectionGrantStore,
    ) -> Router {
        discovery_test_router_with_publication_lock(readable, private, grants).0
    }

    /// The discovery test router and the publication lock its discovery
    /// worker takes for every scan.
    fn discovery_test_router_with_publication_lock(
        readable: &Path,
        private: &Path,
        grants: discovery::FolderSelectionGrantStore,
    ) -> (Router, Arc<Mutex<()>>) {
        let (state, ()) = brain_app_state(
            "right-token",
            "https://shell.example",
            readable,
            private,
            plugin_policy::RegistrySource::Selected(Arc::new(
                crate::plugin_test_fixtures::installed(readable),
            )),
            config::snapshot::ConfigSnapshotCoordinator::new(readable),
            grants,
            None,
            None,
            None,
        );
        let ServerMode::Brain(brain) = &state.mode else {
            unreachable!("brain_app_state composes brain mode")
        };
        let publication = brain.settings_write_lock.clone();
        (surface_host_router_from_state(state), publication)
    }

    /// Holds discovery's publication lock on its own thread. A scan that
    /// starts meanwhile waits for the lock, so discovery stays in `Scanning`
    /// until `release`. Without it the worker can pass to `Enriching`, or
    /// finish, before a reply takes its snapshot. The holder lets go by
    /// itself after ten seconds, so a request that waits on the lock fails
    /// the test instead of hanging it.
    struct HeldPublicationLock {
        release: std::sync::mpsc::Sender<()>,
        holder: std::thread::JoinHandle<bool>,
    }

    impl HeldPublicationLock {
        fn hold(lock: Arc<Mutex<()>>) -> Self {
            let (held, is_held) = std::sync::mpsc::channel();
            let (release, released) = std::sync::mpsc::channel::<()>();
            let holder = std::thread::spawn(move || {
                let _guard = lock.lock().expect("discovery write lock poisoned");
                held.send(()).expect("test waits for the lock");
                released
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .is_ok()
            });
            is_held.recv().expect("lock holder started");
            Self { release, holder }
        }

        /// Lets waiting scans go on. False when the holder had already let
        /// go by itself.
        fn release(self) -> bool {
            let _ = self.release.send(());
            self.holder.join().expect("lock holder panicked")
        }
    }

    async fn wait_for_discovery_idle(app: Router) -> serde_json::Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let body = rpc_body_authorized(
                app.clone(),
                r#"{"_tag":"app.library.folders.snapshot","payload":{}}"#,
                Some("right-token"),
            )
            .await;
            let tag = body["outcome"]["payload"]["state"]["_tag"].as_str();
            if tag == Some("Idle") || tag == Some("Problem") {
                return body;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "discovery did not settle: {body}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[tokio::test]
    async fn discovery_rpc_brain_only_methods_round_trip_through_http() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"test\"\n").unwrap();
        let app = host_router(&config);
        for (tag, payload) in [
            ("app.library.folders.snapshot", serde_json::json!({})),
            (
                "app.library.folders.add",
                serde_json::json!({"receipt":"opaque", "system":"gb"}),
            ),
            (
                "app.library.folders.change",
                serde_json::json!({"folder":"gb", "system":"gbc"}),
            ),
            (
                "app.library.folders.remove",
                serde_json::json!({"folder":"gb"}),
            ),
            ("app.library.folders.rescan", serde_json::json!({})),
            ("app.attention.list", serde_json::json!({})),
            (
                "app.attention.assign",
                serde_json::json!({"item":"1234", "system":"gb"}),
            ),
            ("app.attention.ignore", serde_json::json!({"item":"1234"})),
        ] {
            let body = rpc_body(
                app.clone(),
                &serde_json::json!({"_tag": tag, "payload":payload}).to_string(),
            )
            .await;
            assert_eq!(body["_tag"], tag);
            assert_eq!(body["outcome"]["_tag"], "Err");
            assert_eq!(body["outcome"]["payload"]["code"], "OperationUnsupported");
        }
    }

    #[tokio::test]
    async fn discovery_rpc_non_owner_cannot_pair_change_or_unpair_or_consume_receipt() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let games = tempfile::tempdir().unwrap();
        let grants = discovery::FolderSelectionGrantStore::default();
        let receipt = grants.issue_approved_path(games.path()).unwrap().token;
        let (state, _) = brain_app_state(
            "right-token",
            "https://shell.example",
            readable.path(),
            private.path(),
            plugin_policy::RegistrySource::Selected(Arc::new(
                crate::plugin_test_fixtures::installed(readable.path()),
            )),
            config::snapshot::ConfigSnapshotCoordinator::new(readable.path()),
            grants.clone(),
            None,
            None,
            None,
        );
        for request in [
            RpcRequest::LibraryFolderAdd(LibraryFolderAddRequest {
                receipt: receipt.clone(),
                system: "gba".into(),
            }),
            RpcRequest::LibraryFolderChange(LibraryFolderChangeRequest {
                folder: "gba".into(),
                system: "gb".into(),
            }),
            RpcRequest::LibraryFolderRemove(LibraryFolderRemoveRequest {
                folder: "gba".into(),
            }),
        ] {
            let response = dispatch(
                &state,
                &authorization::AuthorizationContext::TrustReconciliation,
                request,
            )
            .await
            .unwrap();
            let body = serde_json::to_value(response).unwrap();
            assert_eq!(body["outcome"]["payload"]["code"], "NotOwner");
        }
        assert!(grants.consume(&receipt).is_ok());
    }

    #[test]
    fn discovery_rpc_round_trips_and_rejects_removed_calls() {
        for (tag, payload) in [
            ("app.library.folders.snapshot", serde_json::json!({})),
            (
                "app.library.folders.add",
                serde_json::json!({"receipt":"opaque", "system":"gb"}),
            ),
            (
                "app.library.folders.change",
                serde_json::json!({"folder":"gb", "system":"gbc"}),
            ),
            (
                "app.library.folders.remove",
                serde_json::json!({"folder":"gb"}),
            ),
            ("app.library.folders.rescan", serde_json::json!({})),
            ("app.attention.list", serde_json::json!({})),
            (
                "app.attention.assign",
                serde_json::json!({"item":"1234", "system":"gb"}),
            ),
            ("app.attention.ignore", serde_json::json!({"item":"1234"})),
        ] {
            let wire = serde_json::json!({"_tag":tag, "payload":payload});
            let request: RpcRequest = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(request).unwrap(), wire);
        }
        for removed in [
            "app.discovery.registerReceipt",
            "app.discovery.removeLocation",
        ] {
            assert!(serde_json::from_value::<RpcRequest>(
                serde_json::json!({"_tag":removed, "payload":{}})
            )
            .is_err());
        }
        let response = RpcResponse::LibraryFoldersSnapshot(LibraryFoldersSnapshotOutcome::Ok(
            LibraryFoldersSnapshot {
                generation: "g1".into(),
                state: LibraryFoldersState::Idle {},
                folders: vec![LibraryFolder {
                    id: "gb".into(),
                    label: "Game Boy".into(),
                    system: "gb".into(),
                    status: LibraryFolderStatus::Ready {},
                }],
                attention: 1,
                diagnostics: vec![],
            },
        ));
        let wire = serde_json::to_value(response).unwrap();
        assert_eq!(
            wire["outcome"]["payload"]["folders"][0]["status"]["_tag"],
            "Ready"
        );
        assert_eq!(wire["outcome"]["payload"]["attention"], 1);
        assert!(wire["outcome"]["payload"].get("locations").is_none());
        let _: RpcResponse = serde_json::from_value(wire).unwrap();
    }

    #[test]
    fn discovery_owner_gate_refuses_mutation_and_attention_outcome_is_tagged() {
        assert!(require_discovery_owner(true).is_ok());
        assert_eq!(require_discovery_owner(false).unwrap_err().code, "NotOwner");
        let outcome = AttentionOutcome::Ok(AttentionList {
            items: vec![AttentionItem {
                id: "0123456789abcdef".into(),
                kind: "overlap".into(),
                source: "gb".into(),
                path: None,
                candidates: vec![],
                message: "source overlaps".into(),
            }],
        });
        let wire = serde_json::to_value(outcome).unwrap();
        assert_eq!(wire["_tag"], "Ok");
        assert!(wire["payload"]["items"][0].get("path").is_none());
        let _: AttentionOutcome = serde_json::from_value(wire).unwrap();
    }

    #[tokio::test]
    async fn discovery_pair_reaches_idle_with_visible_game() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("game.gba"), b"rom").unwrap();
        let grants = discovery::FolderSelectionGrantStore::default();
        let receipt = grants.issue_approved_path(folder.path()).unwrap().token;
        let (app, publication) =
            discovery_test_router_with_publication_lock(readable.path(), private.path(), grants);
        // The startup rescan settles first; the add's scan then waits on the
        // held lock, so the reply shows it scanning.
        wait_for_discovery_idle(app.clone()).await;
        let publication = HeldPublicationLock::hold(publication);

        let body = rpc_body_authorized(
            app.clone(),
            &serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt": receipt,"system":"gba"}}).to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(body["outcome"]["_tag"], "Ok");
        assert_eq!(body["outcome"]["payload"]["state"]["_tag"], "Scanning");
        assert!(
            publication.release(),
            "the add reply must not wait for the publication lock"
        );

        let idle = wait_for_discovery_idle(app.clone()).await;
        assert_eq!(idle["outcome"]["payload"]["state"]["_tag"], "Idle");
        assert_eq!(
            idle["outcome"]["payload"]["folders"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let games = rpc_body_authorized(
            app,
            r#"{"_tag":"app.local-games.list","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(games["outcome"]["payload"]["games"][0]["title"], "game");
        assert_eq!(
            games["outcome"]["payload"]["games"][0]["id"]
                .as_str()
                .unwrap()
                .len(),
            "game".len()
        );
    }

    #[tokio::test]
    async fn local_games_rpc_projects_current_discovery_cover_asset_identity_only() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("game.gba"), b"rom").unwrap();
        let grants = discovery::FolderSelectionGrantStore::default();
        let receipt = grants.issue_approved_path(folder.path()).unwrap().token;
        let app = discovery_test_router(readable.path(), private.path(), grants);
        rpc_body_authorized(
            app.clone(),
            &serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt": receipt,"system":"gba"}}).to_string(),
            Some("right-token"),
        )
        .await;
        wait_for_discovery_idle(app.clone()).await;
        let game = discovery::reconcile::artwork_games(
            readable.path(),
            private.path(),
            &plugin_test_fixtures::installed(readable.path()),
        )
        .unwrap()
        .pop()
        .unwrap();
        // The cover is the game's square-ish picture.
        let assignment = game_assets::GameAssetRepository::new(private.path())
            .replace(
                game_assets::AssetOwnerIdentity {
                    playable_id: game.playable_id,
                    release_id: game.release_id,
                    release_fingerprint: game.release_fingerprint,
                    rom_identity: game.rom_identity,
                },
                "@korri:steamgriddb",
                korri_surface_treaty::SurfaceMediaKind::Picture,
                vec![game_assets::AssetCandidate {
                    bytes: game_assets::test_image(
                        256,
                        256,
                        image::ImageFormat::Png,
                        false,
                        [200, 60, 40],
                    ),
                    declared_width: Some(256),
                    declared_height: Some(256),
                    source_id: Some("20".into()),
                    source_url: None,
                }],
            )
            .unwrap()
            .stored
            .remove(0);

        let games = rpc_body_authorized(
            app.clone(),
            r#"{"_tag":"app.local-games.list","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(
            games["outcome"]["payload"]["games"][0]["coverAssetId"],
            assignment.asset_id
        );

        let edited = std::fs::read_to_string(readable.path().join("catalog/library.yaml"))
            .unwrap()
            .replace("title: game", "title: Player Edited");
        crate::config::test_fixtures::write(readable.path().join("catalog/library.yaml"), edited)
            .unwrap();
        let stale = rpc_body_authorized(
            app,
            r#"{"_tag":"app.local-games.list","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert!(stale["outcome"]["payload"]["games"][0]
            .as_object()
            .unwrap()
            .get("coverAssetId")
            .is_none());
    }

    /// One request on the surface host's object route: its status, content
    /// type and body.
    async fn asset_object(
        app: Router,
        request: serde_json::Value,
        authorization: Option<&str>,
        origin: Option<&str>,
    ) -> (StatusCode, Option<String>, Vec<u8>) {
        let body = request.to_string();
        let mut request = Request::builder()
            .method("POST")
            .uri("/game-assets-object")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(authorization) = authorization {
            request = request.header(header::AUTHORIZATION, authorization);
        }
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        let response = app
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, content_type, body.to_vec())
    }

    fn asset_request(asset_id: &str) -> serde_json::Value {
        serde_json::json!({"_tag": "app.game-assets.object", "payload": {"assetId": asset_id}})
    }

    #[tokio::test]
    async fn game_asset_object_answers_an_assigned_cover_to_the_capability_holder_only() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let app = discovery_test_router(
            readable.path(),
            private.path(),
            discovery::FolderSelectionGrantStore::default(),
        );
        let assignment = game_assets::GameAssetRepository::new(private.path())
            .replace(
                game_assets::AssetOwnerIdentity {
                    playable_id: "wl4".into(),
                    release_id: "gba".into(),
                    release_fingerprint: "sha256:item".into(),
                    rom_identity: "sha256:rom".into(),
                },
                "@korri:steamgriddb",
                korri_surface_treaty::SurfaceMediaKind::Icon,
                vec![game_assets::AssetCandidate {
                    bytes: PNG_1X1.to_vec(),
                    declared_width: Some(1),
                    declared_height: Some(1),
                    source_id: Some("20".into()),
                    source_url: None,
                }],
            )
            .unwrap()
            .stored
            .remove(0);
        let wanted = asset_request(&assignment.asset_id);

        let (status, content_type, body) = asset_object(
            app.clone(),
            wanted.clone(),
            Some("Bearer right-token"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(content_type.as_deref(), Some("image/png"));
        assert_eq!(body, PNG_1X1);

        // The same authority as `/rpc`: the shell's own origin is allowed,
        // any other origin is not, and the bearer must be exact.
        let (status, _, _) = asset_object(
            app.clone(),
            wanted.clone(),
            Some("Bearer right-token"),
            Some("https://shell.example"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, body) = asset_object(
            app.clone(),
            wanted.clone(),
            Some("Bearer right-token"),
            Some("https://page.example"),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.is_empty());
        for authorization in [None, Some("Bearer wrong-token"), Some("right-token")] {
            let (status, _, body) =
                asset_object(app.clone(), wanted.clone(), authorization, None).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{authorization:?}");
            assert!(body.is_empty());
        }

        // The capability never opens anything but an assigned image.
        for asset_id in [
            format!("{}.png", "b".repeat(64)),
            "assignments.json".to_owned(),
            "../assignments.json".to_owned(),
            "../../@korri:steamgriddb/credential".to_owned(),
            String::new(),
        ] {
            let (status, _, body) = asset_object(
                app.clone(),
                asset_request(&asset_id),
                Some("Bearer right-token"),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{asset_id}");
            assert!(body.is_empty(), "{asset_id}");
        }

        // The object route answers objects only, and `/rpc` never answers one.
        let (status, _, _) = asset_object(
            app.clone(),
            serde_json::json!({"_tag": "system.health", "payload": {}}),
            Some("Bearer right-token"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let on_rpc = Request::builder()
            .method("POST")
            .uri("/rpc")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, "Bearer right-token")
            .body(Body::from(wanted.to_string()))
            .unwrap();
        assert_eq!(
            app.oneshot(on_rpc).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
    }

    /// ADR 0065: the object request serves an image that any assignment
    /// names, whatever its kind and plugin.
    #[tokio::test]
    async fn game_asset_object_answers_an_assigned_image_of_every_kind() {
        use image::ImageFormat;
        use korri_surface_treaty::SurfaceMediaKind;
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let app = discovery_test_router(
            readable.path(),
            private.path(),
            discovery::FolderSelectionGrantStore::default(),
        );
        let repository = game_assets::GameAssetRepository::new(private.path());
        for (plugin, kind, bytes, content_type) in [
            (
                "@korri:steamgriddb",
                SurfaceMediaKind::Picture,
                game_assets::test_image(600, 900, ImageFormat::Jpeg, false, [20, 90, 200]),
                "image/jpeg",
            ),
            (
                "@korri:igdb",
                SurfaceMediaKind::Picture,
                game_assets::test_image(1920, 620, ImageFormat::WebP, false, [30, 160, 90]),
                "image/webp",
            ),
            (
                "@korri:steamgriddb",
                SurfaceMediaKind::Logo,
                game_assets::test_image(40, 13, ImageFormat::Png, true, [240, 200, 40]),
                "image/png",
            ),
            (
                "@korri:igdb",
                SurfaceMediaKind::Icon,
                game_assets::test_image(8, 8, ImageFormat::Png, true, [200, 60, 40]),
                "image/png",
            ),
        ] {
            let assignment = repository
                .replace(
                    game_assets::AssetOwnerIdentity {
                        playable_id: "wl4".into(),
                        release_id: "gba".into(),
                        release_fingerprint: "sha256:item".into(),
                        rom_identity: "sha256:rom".into(),
                    },
                    plugin,
                    kind,
                    vec![game_assets::AssetCandidate {
                        bytes: bytes.clone(),
                        declared_width: None,
                        declared_height: None,
                        source_id: None,
                        source_url: None,
                    }],
                )
                .unwrap()
                .stored
                .remove(0);
            let role = (plugin, kind);
            let (status, answered_type, body) = asset_object(
                app.clone(),
                asset_request(&assignment.asset_id),
                Some("Bearer right-token"),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{role:?}");
            assert_eq!(answered_type.as_deref(), Some(content_type), "{role:?}");
            assert_eq!(body, bytes, "{role:?}");
        }
    }

    #[tokio::test]
    async fn discovery_rejects_unknown_expired_and_replayed_receipts() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let grants = discovery::FolderSelectionGrantStore::new(std::time::Duration::from_millis(1));
        let replay = grants.issue_approved_path(folder.path()).unwrap().token;
        let expired = grants.issue_approved_path(folder.path()).unwrap().token;
        std::thread::sleep(std::time::Duration::from_millis(5));
        let app = discovery_test_router(readable.path(), private.path(), grants);

        for (receipt, code) in [
            (expired, "FolderSelectionReceiptExpired"),
            ("missing".to_owned(), "FolderSelectionReceiptUnknown"),
        ] {
            let body = rpc_body_authorized(
                app.clone(),
                &serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt": receipt,"system":"gba"}}).to_string(),
                Some("right-token"),
            )
            .await;
            assert_eq!(body["outcome"]["_tag"], "Err");
            assert_eq!(body["outcome"]["payload"]["code"], code);
        }

        let restarted = discovery::FolderSelectionGrantStore::default();
        let restarted_app = discovery_test_router(readable.path(), private.path(), restarted);
        let body = rpc_body_authorized(
            restarted_app,
            &serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt": replay,"system":"gba"}}).to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(
            body["outcome"]["payload"]["code"],
            "FolderSelectionReceiptUnknown"
        );
    }

    #[tokio::test]
    async fn steam_startup_and_rescan_publish_installs_through_library_rpc() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let packages = tempfile::tempdir().unwrap();
        let steamapps = readable.path().join("users/f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9/steam/steamapps");
        std::fs::create_dir_all(&steamapps).unwrap();
        let manifest = |appid: &str, name: &str| {
            format!(
                "\"AppState\" {{ \"appid\" \"{appid}\" \"name\" \"{name}\" \"StateFlags\" \"4\" }}"
            )
        };
        std::fs::write(
            steamapps.join("appmanifest_401710.acf"),
            manifest("401710", "Flinthook"),
        )
        .unwrap();
        let app = router_with_capability_local_root_provision_and_grants(
            "right-token",
            "https://shell.example",
            readable.path(),
            private.path(),
            plugin_policy::RegistrySource::Selected(Arc::new(crate::plugin_test_fixtures::steam(
                packages.path(),
            ))),
            config::snapshot::ConfigSnapshotCoordinator::new(readable.path()),
            discovery::FolderSelectionGrantStore::default(),
            None,
            None,
            None,
        );
        let idle = wait_for_discovery_idle(app.clone()).await;
        assert_eq!(idle["outcome"]["payload"]["state"]["_tag"], "Idle");
        assert!(idle["outcome"]["payload"]["folders"]
            .as_array()
            .unwrap()
            .is_empty());
        let list = r#"{"_tag":"app.local-games.list","payload":{}}"#;
        let games = rpc_body_authorized(app.clone(), list, Some("right-token")).await;
        assert_eq!(
            games["outcome"]["payload"]["games"][0]["title"],
            "Flinthook"
        );
        std::fs::write(
            steamapps.join("appmanifest_360740.acf"),
            manifest("360740", "Downwell"),
        )
        .unwrap();
        rpc_body_authorized(
            app.clone(),
            r#"{"_tag":"app.library.folders.rescan","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        wait_for_discovery_idle(app.clone()).await;
        let games = rpc_body_authorized(app.clone(), list, Some("right-token")).await;
        assert_eq!(
            games["outcome"]["payload"]["games"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        std::fs::remove_file(steamapps.join("appmanifest_401710.acf")).unwrap();
        rpc_body_authorized(
            app.clone(),
            r#"{"_tag":"app.library.folders.rescan","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        wait_for_discovery_idle(app.clone()).await;
        let games = rpc_body_authorized(app, list, Some("right-token")).await;
        assert_eq!(
            games["outcome"]["payload"]["games"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(games["outcome"]["payload"]["games"][0]["title"], "Downwell");
        assert!(
            std::fs::read_to_string(readable.path().join("catalog/library.yaml"))
                .unwrap()
                .contains("Flinthook")
        );
    }

    #[tokio::test]
    async fn discovery_rescan_coalesces_while_catalog_stays_readable() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("one.gba"), b"one").unwrap();
        let grants = discovery::FolderSelectionGrantStore::default();
        let receipt = grants.issue_approved_path(folder.path()).unwrap().token;
        let (app, publication) =
            discovery_test_router_with_publication_lock(readable.path(), private.path(), grants);
        // The startup rescan settles first; the add's scan then waits on the
        // held lock, so the rescan and the catalog read both arrive during it.
        wait_for_discovery_idle(app.clone()).await;
        let publication = HeldPublicationLock::hold(publication);
        rpc_body_authorized(
            app.clone(),
            &serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt": receipt,"system":"gba"}}).to_string(),
            Some("right-token"),
        )
        .await;
        let during = rpc_body_authorized(
            app.clone(),
            r#"{"_tag":"app.library.folders.rescan","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(during["outcome"]["payload"]["state"]["_tag"], "Scanning");
        let games = rpc_body_authorized(
            app.clone(),
            r#"{"_tag":"app.local-games.list","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(games["outcome"]["_tag"], "Ok");
        assert!(
            publication.release(),
            "the rescan reply and the catalog read must not wait for the publication lock"
        );
        let idle = wait_for_discovery_idle(app).await;
        assert_eq!(idle["outcome"]["payload"]["state"]["_tag"], "Idle");
    }

    #[tokio::test]
    async fn discovery_invalid_pair_is_refused_without_erasing_catalog() {
        let readable = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let good = tempfile::tempdir().unwrap();
        std::fs::write(good.path().join("good.gba"), b"good").unwrap();
        let bad = tempfile::tempdir().unwrap();
        let grants = discovery::FolderSelectionGrantStore::default();
        let good_receipt = grants.issue_approved_path(good.path()).unwrap().token;
        let bad_receipt = grants.issue_approved_path(bad.path()).unwrap().token;
        let app = discovery_test_router(readable.path(), private.path(), grants);
        rpc_body_authorized(
            app.clone(),
            &serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt": good_receipt,"system":"gba"}}).to_string(),
            Some("right-token"),
        )
        .await;
        wait_for_discovery_idle(app.clone()).await;
        drop(bad);
        let refused = rpc_body_authorized(
            app.clone(),
            &serde_json::json!({"_tag":"app.library.folders.add","payload":{"receipt": bad_receipt,"system":"gba"}}).to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(
            refused["outcome"]["payload"]["code"],
            "FolderSelectionInvalid"
        );
        let idle = wait_for_discovery_idle(app.clone()).await;
        assert_eq!(idle["outcome"]["payload"]["state"]["_tag"], "Idle");
        let games = rpc_body_authorized(
            app,
            r#"{"_tag":"app.local-games.list","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(games["outcome"]["payload"]["games"][0]["title"], "good");
        assert_eq!(
            games["outcome"]["payload"]["games"][0]["id"]
                .as_str()
                .unwrap()
                .len(),
            "good".len()
        );
    }

    #[tokio::test]
    async fn host_catalog_serves_configured_games_with_the_host_label() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            r#"
label = "zao"

[[games]]
id = "neverball"
title = "Neverball"
command = ["neverball"]
"#,
        )
        .unwrap();

        let body = rpc_body(
            host_router(&config),
            r#"{"_tag":"app.catalog.snapshot","payload":{}}"#,
        )
        .await;
        assert_eq!(body["outcome"]["_tag"], "Ok");
        assert_eq!(body["outcome"]["payload"]["games"][0]["id"], "neverball");
        assert_eq!(body["outcome"]["payload"]["games"][0]["host"], "zao");
        let source = &body["outcome"]["payload"]["games"][0]["source"];
        assert_eq!(source["label"], "zao");
        assert_eq!(source["isLocal"], true);
        assert_eq!(source["devicePublicKey"].as_str().unwrap().len(), 64);
    }

    #[tokio::test]
    async fn host_catalog_keeps_serving_a_tagged_error_for_an_invalid_config() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("missing.toml");
        let app = host_router(&config);

        for _ in 0..2 {
            let body = rpc_body(
                app.clone(),
                r#"{"_tag":"app.catalog.snapshot","payload":{}}"#,
            )
            .await;
            assert_eq!(body["outcome"]["_tag"], "Err");
            assert_eq!(body["outcome"]["payload"]["code"], "HostConfigInvalid");
            assert!(body["outcome"]["payload"]["message"]
                .as_str()
                .unwrap()
                .contains("missing.toml"));
        }
    }

    #[tokio::test]
    async fn host_catalog_accepts_an_empty_games_list() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"zao\"\n").unwrap();

        let body = rpc_body(
            host_router(&config),
            r#"{"_tag":"app.catalog.snapshot","payload":{}}"#,
        )
        .await;
        assert_eq!(body["outcome"]["_tag"], "Ok");
        assert_eq!(body["outcome"]["payload"]["games"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn brain_router_loads_and_routes_the_storage_root_upstream_config() {
        let root = tempfile::tempdir().unwrap();
        let host_config = root.path().join("host.toml");
        std::fs::write(
            &host_config,
            r#"
label = "zao"
[[games]]
id = "neverball"
title = "Neverball"
command = ["sh", "-c", "sleep 1"]
"#,
        )
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let host = host_router_with_in_memory_units(&host_config);
        tokio::spawn(async move { axum::serve(listener, host).await.unwrap() });
        std::fs::write(
            root.path().join("upstreams.json"),
            format!(
                r#"[{{"label":"zao","kind":"native","baseUrl":"http://{address}","devicePublicKey":"{}","moonlightAddress":"zao:47989"}}]"#,
                "11".repeat(32)
            ),
        )
        .unwrap();
        let brain = router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );

        let catalog = rpc_body_authorized(
            brain.clone(),
            r#"{"_tag":"app.catalog.snapshot","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(catalog["outcome"]["payload"]["games"][0]["host"], "zao");
        let prepared = rpc_body_authorized(
            brain.clone(),
            r#"{"_tag":"app.session.prepare","payload":{"gameId":"neverball","host":"zao"}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        let launch_id = prepared["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap()
            .to_owned();

        let stale = rpc_body_authorized(
            brain.clone(),
            r#"{"_tag":"app.session.end","payload":{"expectedLaunchId":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(stale["outcome"]["payload"]["code"], "StaleLaunchIdentity");
        let status = rpc_body_authorized(
            brain.clone(),
            r#"{"_tag":"app.session.status","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(
            status["outcome"]["payload"]["active"]["launchId"],
            launch_id
        );

        let stopped = rpc_body_authorized(
            brain,
            &serde_json::json!({
                "_tag": "app.session.end",
                "payload": { "expectedLaunchId": launch_id }
            })
            .to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(stopped["outcome"]["_tag"], "Ok");
    }

    fn host_device_key(private_state_root: &Path) -> String {
        identity::DeviceIdentity::load_or_create(private_state_root)
            .unwrap()
            .device_public_key()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn holder_resizes_only_the_callers_own_stream_through_its_certificate_grant() {
        use live_display::{SessionViewerResizeRequest, ViewerResize};
        const PEER: &str = "2222222222222222222222222222222222222222222222222222222222222222";
        const OTHER: &str = "3333333333333333333333333333333333333333333333333333333333333333";
        const PEM: &str = "-----BEGIN CERTIFICATE-----\nviewer\n-----END CERTIFICATE-----\n";
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            "label = \"zao\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n",
        )
        .unwrap();
        let private = root.path().join("private");
        let adapter = RecordingMoonlightCertificates::matching("sunshine-host");
        let runtime = host::HostRuntime::from_paths_with_backends(
            &config,
            None,
            private.clone(),
            Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
            adapter.clone(),
        );
        runtime.claim_save_owner();
        let launch = runtime
            .clone()
            .for_starting_device(Some(PEER.into()))
            .prepare("one", None, None)
            .await
            .unwrap()
            .session
            .launch_id;
        let portrait = launcher::plugin_launch::PluginDisplay {
            width: 720,
            height: 1280,
        };
        let ask = |peer: &str, launch: &str| {
            let runtime = runtime.clone();
            let request = SessionViewerResizeRequest {
                expected_launch_id: launch.into(),
                display: portrait.clone(),
            };
            let peer = peer.to_owned();
            async move { runtime.viewer_resize(peer, request).await }
        };
        // A viewer that the holder never provisioned (paired with a PIN) has
        // no grant: its stream cannot be found, and Sunshine is not asked.
        assert_eq!(ask(PEER, &launch).await.unwrap(), ViewerResize::Unavailable);
        assert!(adapter.calls().is_empty());

        let authority = authorization::Authorization::load(&private).unwrap();
        for device in [PEER, OTHER] {
            authority
                .record_certificate(
                    &authorization::Principal::OwnerDevice {
                        device_public_key: device.into(),
                        owner_statement: "statement".into(),
                        owner_public_key: "owner".into(),
                    },
                    "sunshine-host",
                    PEM,
                )
                .unwrap();
        }
        assert_eq!(ask(PEER, &launch).await.unwrap(), ViewerResize::Applied);
        assert_eq!(
            adapter.calls(),
            vec![format!("resize:sunshine-host:{PEM}:720x1280")]
        );
        // The exact launch, and only a participant of it, even with a grant.
        assert_eq!(
            ask(PEER, &"0".repeat(32)).await.unwrap_err().code,
            "StaleSession"
        );
        assert_eq!(
            ask(OTHER, &launch).await.unwrap_err().code,
            "NotStreamParticipant"
        );
        assert_eq!(adapter.calls().len(), 1);

        // The encoder's own answers, and the channel's failures as the viewer
        // reads them. A failure that proves nothing about the encoder (no
        // answer read, or an answer that korrid cannot read) is an error,
        // never a refusal: the encoder may still change, so the viewer must
        // confirm its size.
        let failure = |code: &str| RpcFailure::new(code, "failed");
        for (answer, expected) in [
            (Ok(ViewerResize::Refused), Ok(ViewerResize::Refused)),
            (Ok(ViewerResize::Unavailable), Ok(ViewerResize::Unavailable)),
            (
                Err(failure("StreamCertificateControlUnavailable")),
                Ok(ViewerResize::Unavailable),
            ),
            (
                Err(failure("StreamCertificateControlInvalid")),
                Ok(ViewerResize::Unavailable),
            ),
            (Err(failure("HostMismatch")), Ok(ViewerResize::Unavailable)),
            (
                Err(failure("StreamCertificateControlStateIntegrityFailed")),
                Ok(ViewerResize::Unavailable),
            ),
            (
                Err(failure("StreamCertificateControlTimeout")),
                Err("StreamCertificateControlTimeout"),
            ),
            (
                Err(failure("StreamCertificateControlFailed")),
                Err("StreamCertificateControlFailed"),
            ),
            (
                Err(failure("StreamCertificateControlProtocol")),
                Err("StreamCertificateControlProtocol"),
            ),
        ] {
            adapter.answer_resizes_with(answer.clone());
            assert_eq!(
                ask(PEER, &launch).await.map_err(|failure| failure.code),
                expected.map_err(String::from),
                "{answer:?}"
            );
        }
        // Busy: the request never reached Sunshine, so the encoder kept its size.
        let held = runtime.hold_certificate_controls();
        let sent = adapter.calls().len();
        assert_eq!(ask(PEER, &launch).await.unwrap(), ViewerResize::Refused);
        assert_eq!(adapter.calls().len(), sent);
        drop(held);
    }

    #[tokio::test]
    async fn host_source_status_answers_only_for_its_own_device_key() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"zao\"\n").unwrap();
        let private = root.path().join("private");
        let enabled = RecordingMoonlightCertificates::matching("sunshine-host");
        let runtime = host::HostRuntime::from_paths_with_backends(
            &config,
            None,
            private.clone(),
            Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
            enabled.clone(),
        );
        let own_key = host_device_key(&private);
        let (lan, local) = plain_host_routers(runtime);

        for app in [lan.clone(), local] {
            let body = rpc_body(
                app,
                &serde_json::json!({
                    "_tag": "app.source.status",
                    "payload": { "devicePublicKey": own_key }
                })
                .to_string(),
            )
            .await;
            assert_eq!(body["_tag"], "app.source.status");
            assert_eq!(body["outcome"]["_tag"], "Ok");
            assert_eq!(body["outcome"]["payload"]["catalog"], "available");
            assert_eq!(body["outcome"]["payload"]["streamControl"], "enabled");
        }
        // The probe is the only certificate call, and it mutates nothing.
        assert_eq!(enabled.calls(), vec!["available", "available"]);
        assert!(enabled.exact_revocations().is_empty());

        let foreign = rpc_body(
            lan,
            &serde_json::json!({
                "_tag": "app.source.status",
                "payload": { "devicePublicKey": "ab".repeat(32) }
            })
            .to_string(),
        )
        .await;
        assert_eq!(foreign["outcome"]["_tag"], "Err");
        assert_eq!(
            foreign["outcome"]["payload"]["code"],
            "SourceDeviceMismatch"
        );
        // A foreign key is refused before any probe.
        assert_eq!(enabled.calls().len(), 2);
    }

    #[tokio::test]
    async fn host_source_status_reports_unavailable_catalog_and_disabled_stream_control() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"zao\"\nthis is not toml\n").unwrap();
        let private = root.path().join("private");
        let disabled = Arc::new(ChangingMoonlightCertificates::default());
        let runtime = host::HostRuntime::from_paths_with_backends(
            &config,
            None,
            private.clone(),
            Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
            disabled.clone(),
        );
        let own_key = host_device_key(&private);
        let (lan, _) = plain_host_routers(runtime);

        let body = rpc_body(
            lan,
            &serde_json::json!({
                "_tag": "app.source.status",
                "payload": { "devicePublicKey": own_key }
            })
            .to_string(),
        )
        .await;
        assert_eq!(body["outcome"]["_tag"], "Ok");
        assert_eq!(body["outcome"]["payload"]["catalog"], "unavailable");
        assert_eq!(body["outcome"]["payload"]["streamControl"], "disabled");
        assert_eq!(
            disabled.calls.lock().unwrap().as_slice(),
            &["available".to_owned()]
        );
    }

    #[tokio::test]
    async fn brain_source_status_fails_closed_for_an_unconfigured_device_key() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
        crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
            .unwrap();
        let brain = router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );
        let body = rpc_body_authorized(
            brain,
            &serde_json::json!({
                "_tag": "app.source.status",
                "payload": { "devicePublicKey": "ab".repeat(32) }
            })
            .to_string(),
            Some("right-token"),
        )
        .await;
        // The brain routes to the registry; with no configured peer of that
        // key it fails closed with the registry's typed code and no call.
        assert_eq!(body["outcome"]["_tag"], "Err");
        assert_eq!(body["outcome"]["payload"]["code"], "SourcePeerNotFound");
    }

    #[tokio::test]
    async fn home_overlay_intent_for_a_cannot_retarget_frozen_replacement_b() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            r#"
label = "zao"
[[games]]
id = "one"
title = "One"
command = ["game-one"]
[[games]]
id = "two"
title = "Two"
command = ["game-two"]
"#,
        )
        .unwrap();
        let (lan, local) = host_routers_with_in_memory_units(&config);
        let prepared_a = rpc_body(
            lan.clone(),
            &serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"one"}})
                .to_string(),
        )
        .await;
        let launch_a = prepared_a["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap()
            .to_owned();
        let frozen_a = rpc_body(
            local.clone(),
            &serde_json::json!({
                "_tag":"app.session.leave",
                "payload":{"expectedLaunchId":launch_a.clone()}
            })
            .to_string(),
        )
        .await;
        assert_eq!(frozen_a["outcome"]["_tag"], "Ok");
        let stopped_a = rpc_body(
            local,
            &serde_json::json!({
                "_tag":"app.session.end",
                "payload":{"expectedLaunchId":launch_a}
            })
            .to_string(),
        )
        .await;
        assert_eq!(stopped_a["outcome"]["payload"]["phase"], "ended");

        let prepared_b = rpc_body(
            lan.clone(),
            &serde_json::json!({"_tag":"app.session.prepare","payload":{"gameId":"two"}})
                .to_string(),
        )
        .await;
        let launch_b = prepared_b["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap()
            .to_owned();
        let frozen_b = rpc_body(
            lan.clone(),
            &serde_json::json!({
                "_tag":"app.session.leave",
                "payload":{"expectedLaunchId":launch_b.clone()}
            })
            .to_string(),
        )
        .await;
        assert_eq!(frozen_b["outcome"]["_tag"], "Ok");
        let status = rpc_body(
            lan,
            &serde_json::json!({"_tag":"app.session.status","payload":{}}).to_string(),
        )
        .await;
        assert_eq!(status["outcome"]["payload"]["active"]["launchId"], launch_b);
        assert_eq!(status["outcome"]["payload"]["active"]["phase"], "frozen");
        assert!(status["outcome"]["payload"].get("overlay").is_none());
    }

    #[tokio::test]
    async fn host_return_without_compositor_authority_fails_closed_and_keeps_handoff() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            r#"
label = "zao"
[[games]]
id = "one"
title = "One"
command = ["game-one"]
"#,
        )
        .unwrap();
        let (lan, local) = host_routers_with_in_memory_units(&config);
        let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tcp_address = tcp_listener.local_addr().unwrap();
        let socket_path = root.path().join("control.sock");
        let unix_listener = tokio::net::UnixListener::bind(&socket_path).unwrap();
        let lan_server = tokio::spawn(async move { axum::serve(tcp_listener, lan).await.unwrap() });
        let local_server =
            tokio::spawn(async move { axum::serve(unix_listener, local).await.unwrap() });

        let prepared = tcp_rpc_body(
            tcp_address,
            r#"{"_tag":"app.session.prepare","payload":{"gameId":"one"}}"#,
        )
        .await;
        let launch_id = prepared["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap()
            .to_owned();

        let stale = tcp_rpc_body(
            tcp_address,
            r#"{"_tag":"app.session.leave","payload":{"expectedLaunchId":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
        )
        .await;
        assert_eq!(stale["outcome"]["payload"]["code"], "StaleLaunchIdentity");
        assert!(stale.to_string().find(&launch_id).is_none());

        let frozen = tcp_rpc_body(
            tcp_address,
            &serde_json::json!({
                "_tag": "app.session.leave",
                "payload": { "expectedLaunchId": launch_id }
            })
            .to_string(),
        )
        .await;
        assert_eq!(frozen["_tag"], "app.session.leave");
        assert_eq!(frozen["outcome"]["_tag"], "Ok");
        assert_eq!(frozen["outcome"]["payload"]["launchId"], launch_id);
        assert_eq!(frozen["outcome"]["payload"]["state"], "frozen");
        assert_eq!(frozen["outcome"]["payload"]["changed"], true);

        let status =
            tcp_rpc_body(tcp_address, r#"{"_tag":"app.session.status","payload":{}}"#).await;
        assert_eq!(status["outcome"]["payload"]["active"]["phase"], "frozen");
        assert_eq!(
            status["outcome"]["payload"]["active"]["launchId"],
            launch_id
        );
        assert!(status["outcome"]["payload"].get("overlay").is_none());

        let again = unix_rpc_body(
            socket_path.clone(),
            &serde_json::json!({
                "_tag": "app.session.leave",
                "payload": { "expectedLaunchId": launch_id }
            })
            .to_string(),
        )
        .await;
        assert_eq!(again["outcome"]["payload"]["changed"], false);
        assert_eq!(again["outcome"]["payload"]["state"], "frozen");
        let handed_off =
            tcp_rpc_body(tcp_address, r#"{"_tag":"app.session.status","payload":{}}"#).await;
        assert_eq!(
            handed_off["outcome"]["payload"]["overlay"]["launchId"],
            launch_id
        );
        assert_eq!(
            handed_off["outcome"]["payload"]["overlay"]["phase"],
            "frozen"
        );

        let thawed = unix_rpc_body(
            socket_path.clone(),
            &serde_json::json!({
                "_tag": "app.session.resume",
                "payload": { "expectedLaunchId": launch_id }
            })
            .to_string(),
        )
        .await;
        assert_eq!(thawed["_tag"], "app.session.resume");
        assert_eq!(thawed["outcome"]["_tag"], "Err");
        assert_eq!(thawed["outcome"]["payload"]["code"], "HostFocusFailed");
        assert_eq!(
            thawed["outcome"]["payload"]["message"],
            "compositor focus authority is not configured"
        );
        let focus_failed =
            tcp_rpc_body(tcp_address, r#"{"_tag":"app.session.status","payload":{}}"#).await;
        assert_eq!(
            focus_failed["outcome"]["payload"]["active"]["phase"],
            "focus-failed"
        );
        assert_eq!(
            focus_failed["outcome"]["payload"]["overlay"]["launchId"],
            launch_id
        );

        // Stop works from the frozen state and does not need a thaw first.
        let refrozen = tcp_rpc_body(
            tcp_address,
            &serde_json::json!({
                "_tag": "app.session.leave",
                "payload": { "expectedLaunchId": launch_id }
            })
            .to_string(),
        )
        .await;
        assert_eq!(refrozen["outcome"]["payload"]["state"], "frozen");
        let stopped = unix_rpc_body(
            socket_path,
            &serde_json::json!({
                "_tag": "app.session.end",
                "payload": { "expectedLaunchId": launch_id }
            })
            .to_string(),
        )
        .await;
        assert_eq!(stopped["outcome"]["payload"]["phase"], "ended");
        let gone = tcp_rpc_body(
            tcp_address,
            &serde_json::json!({
                "_tag": "app.session.resume",
                "payload": { "expectedLaunchId": launch_id }
            })
            .to_string(),
        )
        .await;
        assert_eq!(gone["outcome"]["payload"]["code"], "NoActiveSession");
        lan_server.abort();
        local_server.abort();
    }

    #[tokio::test]
    async fn local_exact_stop_rpc_acknowledges_pending_then_observes_failed_unit_completion() {
        use korri_inputd::korrid_client::{ExactStopOutcome, KorridClient, SessionStatus};
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            "label = \"zao\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game-one\"]\n",
        )
        .unwrap();
        let backend = Arc::new(host::control::InMemoryLaunchUnitBackend::default());
        backend.configure_stop(false, false, None);
        let runtime = host::HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            backend.clone(),
        );
        runtime.claim_save_owner();
        let (lan, local) = plain_host_routers(runtime);
        let launch = rpc_body(
            lan,
            r#"{"_tag":"app.session.prepare","payload":{"gameId":"one"}}"#,
        )
        .await;
        let id = launch["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap();
        let socket = root.path().join("control.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, local).await.unwrap() });
        let client = KorridClient::new(socket);
        // The real local HTTP/RPC dispatch acknowledges before the configured
        // unit completes, inside inputd's ordinary 750 ms mutation budget.
        assert_eq!(
            client.stop_active_exact().await.unwrap(),
            ExactStopOutcome::AlreadyStopping
        );
        assert_eq!(
            client.status().await.unwrap(),
            SessionStatus::Stopping {
                launch_id: id.into()
            }
        );
        // Model systemd's eventual failed-unit observation separately from
        // acknowledging its stop job. The VM covers the real timeout/SIGKILL.
        backend.configure_stop(true, false, None);
        backend.fail_live(137);
        assert_eq!(client.status().await.unwrap(), SessionStatus::Completed);
        assert_eq!(client.status().await.unwrap(), SessionStatus::Completed);
        assert_eq!(
            client.stop_active_exact().await.unwrap(),
            ExactStopOutcome::Completed
        );
        server.abort();
    }

    #[tokio::test]
    async fn local_end_resolves_only_failed_or_absent_blocked_journal_units() {
        for (failed, exact) in [(false, false), (true, false), (false, true), (true, true)] {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("host.toml");
            std::fs::write(&config, "label = \"zao\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game-one\"]\n").unwrap();
            let backend = Arc::new(host::control::InMemoryLaunchUnitBackend::default());
            let runtime = host::HostRuntime::from_paths_with_backend(
                &config,
                None,
                root.path().join("private"),
                backend.clone(),
            );
            runtime.claim_save_owner();
            let (lan, local) = plain_host_routers(runtime);
            let launch = rpc_body(
                lan.clone(),
                r#"{"_tag":"app.session.prepare","payload":{"gameId":"one"}}"#,
            )
            .await;
            let id = launch["outcome"]["payload"]["session"]["launchId"]
                .as_str()
                .unwrap()
                .to_owned();
            if failed {
                backend.fail_live(1);
            } else {
                backend.set_state_unavailable(true);
            }
            let status = rpc_body(
                local.clone(),
                r#"{"_tag":"app.session.status","payload":{}}"#,
            )
            .await;
            assert_eq!(
                status["outcome"]["payload"]["code"],
                if failed {
                    "HostLaunchFailed"
                } else {
                    "HostRecoveryBlocked"
                }
            );
            assert!(status["outcome"]["payload"]["message"]
                .as_str()
                .unwrap()
                .contains(&id));
            let lan_end = rpc_body(lan.clone(), r#"{"_tag":"app.session.end","payload":{}}"#).await;
            assert_eq!(
                lan_end["outcome"]["payload"]["code"],
                "ExpectedLaunchIdRequired"
            );
            if !failed {
                let refused =
                    rpc_body(local.clone(), r#"{"_tag":"app.session.end","payload":{}}"#).await;
                assert_eq!(refused["outcome"]["payload"]["code"], "HostRecoveryBlocked");
                assert!(refused["outcome"]["payload"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("absence cannot be proven"));
                backend.set_state_unavailable(false);
                let live_refused =
                    rpc_body(local.clone(), r#"{"_tag":"app.session.end","payload":{}}"#).await;
                assert_eq!(
                    live_refused["outcome"]["payload"]["code"],
                    "HostRecoveryBlocked"
                );
                backend.complete_live();
            }
            let request = serde_json::json!({
                "_tag": "app.session.end",
                "payload": if exact { serde_json::json!({"expectedLaunchId": id}) } else { serde_json::json!({}) },
            });
            let ended = rpc_body(local, &request.to_string()).await;
            assert_eq!(ended["outcome"]["payload"]["phase"], "ended", "{ended}");
        }
    }

    #[tokio::test]
    async fn private_and_lan_host_control_require_exact_stop_identity() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            r#"
label = "zao"
[[games]]
id = "one"
title = "One"
command = ["game-one"]
[[games]]
id = "two"
title = "Two"
command = ["game-two"]
"#,
        )
        .unwrap();
        let (lan, local) = host_routers_with_in_memory_units(&config);
        let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tcp_address = tcp_listener.local_addr().unwrap();
        let socket_path = root.path().join("control.sock");
        let unix_listener = tokio::net::UnixListener::bind(&socket_path).unwrap();
        let lan_server = tokio::spawn(async move { axum::serve(tcp_listener, lan).await.unwrap() });
        let local_server =
            tokio::spawn(async move { axum::serve(unix_listener, local).await.unwrap() });

        let prepared = tcp_rpc_body(
            tcp_address,
            r#"{"_tag":"app.session.prepare","payload":{"gameId":"one"}}"#,
        )
        .await;
        let first = prepared["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap()
            .to_owned();

        let lan_status =
            tcp_rpc_body(tcp_address, r#"{"_tag":"app.session.status","payload":{}}"#).await;
        assert_eq!(
            lan_status["outcome"]["payload"]["active"]["launchId"],
            first
        );
        assert_eq!(lan_status["outcome"]["payload"]["active"]["gameId"], "one");
        let status = unix_rpc_body(
            socket_path.clone(),
            r#"{"_tag":"app.session.status","payload":{}}"#,
        )
        .await;
        assert_eq!(status["outcome"]["payload"]["active"]["launchId"], first);
        assert_eq!(status["outcome"]["payload"]["active"]["phase"], "running");

        let lan_stop =
            tcp_rpc_body(tcp_address, r#"{"_tag":"app.session.end","payload":{}}"#).await;
        assert_eq!(
            lan_stop["outcome"]["payload"]["code"],
            "ExpectedLaunchIdRequired"
        );
        assert!(lan_stop.to_string().find(&first).is_none());

        let still_active = unix_rpc_body(
            socket_path.clone(),
            r#"{"_tag":"app.session.status","payload":{}}"#,
        )
        .await;
        assert_eq!(
            still_active["outcome"]["payload"]["active"]["launchId"],
            first
        );

        let missing_identity = unix_rpc_body(
            socket_path.clone(),
            r#"{"_tag":"app.session.end","payload":{}}"#,
        )
        .await;
        assert_eq!(
            missing_identity["outcome"]["payload"]["code"],
            "ExpectedLaunchIdRequired"
        );
        let stale = unix_rpc_body(
            socket_path.clone(),
            r#"{"_tag":"app.session.end","payload":{"expectedLaunchId":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
        )
        .await;
        assert_eq!(stale["outcome"]["payload"]["code"], "StaleLaunchIdentity");

        let stopped = unix_rpc_body(
            socket_path.clone(),
            &serde_json::json!({
                "_tag": "app.session.end",
                "payload": { "expectedLaunchId": first }
            })
            .to_string(),
        )
        .await;
        assert_eq!(stopped["outcome"]["payload"]["phase"], "ended");
        let replacement = tcp_rpc_body(
            tcp_address,
            r#"{"_tag":"app.session.prepare","payload":{"gameId":"two"}}"#,
        )
        .await;
        let second = replacement["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap();
        assert_ne!(second, first);
        let old_stop = unix_rpc_body(
            socket_path,
            &serde_json::json!({
                "_tag": "app.session.end",
                "payload": { "expectedLaunchId": first }
            })
            .to_string(),
        )
        .await;
        assert_eq!(
            old_stop["outcome"]["payload"]["code"],
            "StaleLaunchIdentity"
        );
        lan_server.abort();
        local_server.abort();
    }

    #[tokio::test]
    async fn local_games_rpc_lists_wario_land_from_the_device_brain() {
        let root = tempfile::tempdir().unwrap();
        write_wl4_plugin_config(root.path());
        std::fs::create_dir(root.path().join("roms")).unwrap();
        std::fs::write(root.path().join("roms/wl4.gba"), b"rom").unwrap();
        let app = test_router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rpc")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer right-token")
                    .body(Body::from(
                        r#"{"_tag":"app.local-games.list","payload":{}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("app.local-games.list"));
        assert!(body.contains("Wario Land 4"));
    }

    #[tokio::test]
    async fn settings_rpc_round_trips_a_conflict_safe_device_name_write() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("device.yaml"), "host:\n  title: old\n").unwrap();
        crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
            .unwrap();
        let app = test_router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );

        let before = rpc_body_authorized(
            app.clone(),
            r#"{"_tag":"system.settings.snapshot","payload":{}}"#,
            Some("right-token"),
        )
        .await;
        assert_eq!(before["outcome"]["payload"]["deviceName"], "old");
        assert_eq!(
            before["outcome"]["payload"]["plugins"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let revision = before["outcome"]["payload"]["revision"].as_str().unwrap();
        let request = serde_json::json!({
            "_tag": "system.settings.update",
            "payload": {
                "expectedRevision": revision,
                "settingId": "device-name",
                "value": "usu"
            }
        })
        .to_string();
        let updated = rpc_body_authorized(app.clone(), &request, Some("right-token")).await;

        assert_eq!(updated["outcome"]["_tag"], "Ok");
        assert_eq!(updated["outcome"]["payload"]["deviceName"], "usu");
        assert!(std::fs::read_to_string(root.path().join("device.yaml"))
            .unwrap()
            .contains("title: usu"));

        let updated_revision = updated["outcome"]["payload"]["revision"].as_str().unwrap();
        std::fs::write(root.path().join("device.yaml"), "host:\n  title: outside\n").unwrap();
        let stale_request = serde_json::json!({
            "_tag": "system.settings.update",
            "payload": {
                "expectedRevision": updated_revision,
                "settingId": "device-name",
                "value": "overwritten"
            }
        })
        .to_string();
        let conflict = rpc_body_authorized(app, &stale_request, Some("right-token")).await;

        assert_eq!(conflict["outcome"]["_tag"], "Err");
        assert_eq!(conflict["outcome"]["payload"]["code"], "SettingsConflict");
        assert!(std::fs::read_to_string(root.path().join("device.yaml"))
            .unwrap()
            .contains("title: outside"));
    }

    #[cfg(unix)]
    #[cfg(unix)]
    #[tokio::test]
    async fn rpc_rejects_missing_or_wrong_capability() {
        let app = router_with_capability("right-token", "https://shell.example");
        for authorization in [None, Some("Bearer wrong-token")] {
            let mut request = Request::builder()
                .method("POST")
                .uri("/rpc")
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(value) = authorization {
                request = request.header(header::AUTHORIZATION, value);
            }
            let response = app
                .clone()
                .oneshot(
                    request
                        .body(Body::from(r#"{"_tag":"system.health","payload":{}}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
    }

    #[tokio::test]
    async fn rpc_accepts_the_capability_and_exact_shell_origin() {
        let app = router_with_capability("right-token", "https://shell.example");
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rpc")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, "Bearer right-token")
                    .header(header::ORIGIN, "https://shell.example")
                    .body(Body::from(r#"{"_tag":"system.health","payload":{}}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "https://shell.example"
        );
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("system.health"));
    }

    #[tokio::test]
    async fn cors_allows_authorized_preflight_only_for_the_exact_origin() {
        let app = router_with_capability("right-token", "https://shell.example");
        let allowed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/rpc")
                    .header(header::ORIGIN, "https://shell.example")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .header(
                        header::ACCESS_CONTROL_REQUEST_HEADERS,
                        "content-type,authorization",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(allowed.status(), StatusCode::OK);
        assert_eq!(
            allowed
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .unwrap(),
            "https://shell.example"
        );
        assert!(allowed
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_HEADERS)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("authorization"));

        let foreign = app
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/rpc")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .header(
                        header::ACCESS_CONTROL_REQUEST_HEADERS,
                        "content-type,authorization",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(
            foreign
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|value| value.to_str().ok()),
            Some("https://evil.example")
        );
    }

    #[test]
    fn status_daemon_variants_map_to_distinct_failure_codes() {
        let not_configured = session_status_outcome(Ok(
            upstream::UpstreamSessionStatus::SessiondNotConfigured {},
        ));
        let SessionStatusOutcome::Err(failure) = not_configured else {
            panic!("expected Err");
        };
        assert_eq!(failure.code, "SessiondNotConfigured");

        let unavailable =
            session_status_outcome(Ok(upstream::UpstreamSessionStatus::HostUnavailable {}));
        let SessionStatusOutcome::Err(failure) = unavailable else {
            panic!("expected Err");
        };
        assert_eq!(failure.code, "HostUnavailable");

        let replaced =
            session_status_outcome(Err(upstreams::UpstreamError::SelectedRemoteSessionReplaced));
        let SessionStatusOutcome::Err(failure) = replaced else {
            panic!("expected Err");
        };
        assert_eq!(failure.code, "SelectedRemoteSessionReplaced");
    }

    #[test]
    fn stop_variants_map_to_stopped_and_pending_phases() {
        let stopped = session_stop_outcome(Ok(upstream::UpstreamSessionStop::Stopped {
            launch_id: Some("l1".into()),
        }));
        assert!(matches!(
            stopped,
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended
            })
        ));

        let pending = session_stop_outcome(Ok(upstream::UpstreamSessionStop::StopPending {
            launch_id: None,
        }));
        assert!(matches!(
            pending,
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Pending
            })
        ));

        let nothing = session_stop_outcome(Ok(upstream::UpstreamSessionStop::NothingToStop {}));
        assert!(matches!(
            nothing,
            SessionEndOutcome::Ok(SessionEndResult {
                phase: SessionEndPhase::Ended
            })
        ));

        let confirmation =
            session_stop_outcome(Ok(upstream::UpstreamSessionStop::ConfirmationRequired {
                action: Some("stop-session".into()),
            }));
        let SessionEndOutcome::Err(failure) = confirmation else {
            panic!("expected Err");
        };
        assert_eq!(failure.code, "ConfirmationRequired");
    }
    pub(super) struct RecordingMoonlightCertificates {
        expected_host_uuid: String,
        calls: Mutex<Vec<String>>,
        exact_revocations: Mutex<Vec<(String, String)>>,
        resize_answer: Mutex<Result<live_display::ViewerResize, RpcFailure>>,
    }

    impl RecordingMoonlightCertificates {
        pub(super) fn matching(expected_host_uuid: &str) -> Arc<Self> {
            Arc::new(Self {
                expected_host_uuid: expected_host_uuid.into(),
                calls: Mutex::new(Vec::new()),
                exact_revocations: Mutex::new(Vec::new()),
                resize_answer: Mutex::new(Ok(live_display::ViewerResize::Applied)),
            })
        }

        fn answer_resizes_with(&self, answer: Result<live_display::ViewerResize, RpcFailure>) {
            *self.resize_answer.lock().unwrap() = answer;
        }

        pub(super) fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn exact_revocations(&self) -> Vec<(String, String)> {
            self.exact_revocations.lock().unwrap().clone()
        }
    }

    impl host::moonlight_certificate::MoonlightCertificateAdapter for RecordingMoonlightCertificates {
        fn available(&self) -> bool {
            self.calls.lock().unwrap().push("available".into());
            true
        }

        fn attest(&self, host_uuid: &str) -> Result<bool, RpcFailure> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("attest:{host_uuid}"));
            Ok(host_uuid == self.expected_host_uuid)
        }

        fn provision(
            &self,
            host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<MoonlightCertificateProvisioned, RpcFailure> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("provision:{host_uuid}"));
            if host_uuid != self.expected_host_uuid {
                return Err(RpcFailure::new(
                    "HostMismatch",
                    "Sunshine host UUID does not match",
                ));
            }
            Ok(MoonlightCertificateProvisioned {
                server_certificate:
                    "-----BEGIN CERTIFICATE-----\nserver\n-----END CERTIFICATE-----\n".into(),
            })
        }

        fn revoke(&self, host_uuid: &str, client_certificate: &str) -> Result<bool, RpcFailure> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("revoke:{host_uuid}"));
            self.exact_revocations
                .lock()
                .unwrap()
                .push((host_uuid.into(), client_certificate.into()));
            Ok(host_uuid == self.expected_host_uuid)
        }

        fn resize(
            &self,
            host_uuid: &str,
            client_certificate: &str,
            display: &launcher::plugin_launch::PluginDisplay,
        ) -> Result<live_display::ViewerResize, RpcFailure> {
            self.calls.lock().unwrap().push(format!(
                "resize:{host_uuid}:{client_certificate}:{}x{}",
                display.width, display.height
            ));
            self.resize_answer.lock().unwrap().clone()
        }
    }

    /// An owner device with no usable Sunshine certificate control.
    struct FailingMoonlightCertificates;

    impl host::moonlight_certificate::MoonlightCertificateAdapter for FailingMoonlightCertificates {
        fn available(&self) -> bool {
            false
        }

        fn attest(&self, _host_uuid: &str) -> Result<bool, RpcFailure> {
            Err(RpcFailure::new(
                "StreamCertificateControlFailed",
                "Stream certificate control request failed",
            ))
        }

        fn provision(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<MoonlightCertificateProvisioned, RpcFailure> {
            panic!("a peer without certificate control must never be provisioned")
        }

        fn revoke(&self, _host_uuid: &str, _client_certificate: &str) -> Result<bool, RpcFailure> {
            panic!("a peer without certificate control must never be revoked")
        }

        fn resize(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
            _display: &launcher::plugin_launch::PluginDisplay,
        ) -> Result<live_display::ViewerResize, RpcFailure> {
            panic!("a peer without certificate control must never be resized")
        }
    }

    #[derive(Default)]
    struct ChangingMoonlightCertificates {
        calls: Mutex<Vec<String>>,
    }

    impl host::moonlight_certificate::MoonlightCertificateAdapter for ChangingMoonlightCertificates {
        fn available(&self) -> bool {
            self.calls.lock().unwrap().push("available".into());
            false
        }

        fn attest(&self, host_uuid: &str) -> Result<bool, RpcFailure> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("attest:{host_uuid}"));
            Ok(true)
        }

        fn provision(
            &self,
            host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<MoonlightCertificateProvisioned, RpcFailure> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("provision:{host_uuid}"));
            Err(RpcFailure::new(
                "HostMismatch",
                "peer-controlled host mismatch text",
            ))
        }

        fn revoke(&self, host_uuid: &str, _client_certificate: &str) -> Result<bool, RpcFailure> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("revoke:{host_uuid}"));
            Err(RpcFailure::new(
                "HostMismatch",
                "peer-controlled host mismatch text",
            ))
        }

        fn resize(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
            _display: &launcher::plugin_launch::PluginDisplay,
        ) -> Result<live_display::ViewerResize, RpcFailure> {
            unreachable!("no resize in the certificate-control tests")
        }
    }

    fn host_routers_with_certificate_adapter(
        config_path: &Path,
        adapter: Arc<dyn host::moonlight_certificate::MoonlightCertificateAdapter>,
    ) -> (Router, Router) {
        let private = tempfile::tempdir().expect("private host state").keep();
        let runtime = host::HostRuntime::from_paths_with_backends(
            config_path,
            None,
            private,
            Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
            adapter,
        );
        runtime.claim_save_owner();
        plain_host_routers(runtime)
    }

    pub(super) fn secure_host_router_with_certificate_adapter_at(
        config_path: &Path,
        private_state_root: &Path,
        adapter: Arc<dyn host::moonlight_certificate::MoonlightCertificateAdapter>,
        now: u64,
    ) -> Router {
        secure_host_peer_server_with_certificate_adapter_at(
            config_path,
            private_state_root,
            adapter,
            now,
        )
        .router(None)
    }

    pub(super) fn secure_host_peer_server_with_certificate_adapter_at(
        config_path: &Path,
        private_state_root: &Path,
        adapter: Arc<dyn host::moonlight_certificate::MoonlightCertificateAdapter>,
        now: u64,
    ) -> peer_rpc::PeerRpcServer {
        let runtime = host::HostRuntime::from_paths_with_backends(
            config_path,
            None,
            private_state_root.to_owned(),
            Arc::new(host::control::InMemoryLaunchUnitBackend::default()),
            adapter,
        );
        let (lan, _) = app_states(runtime);
        peer_rpc::PeerRpcServer::new_at(lan, private_state_root, now)
            .expect("load or create peer RPC identity")
    }

    async fn serve_router(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    const TEST_CLIENT_PEM: &str =
        "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n";

    fn owner_revocation(owner: &Keys, device_public_key: &str, created_at: u64) -> String {
        EventBuilder::new(Kind::Custom(30_078), "")
            .tags([
                Tag::parse(["d", &format!("org.korri.device-owner:{device_public_key}")]).unwrap(),
                Tag::parse(["device", device_public_key]).unwrap(),
                Tag::parse(["status", "revoked"]).unwrap(),
            ])
            .custom_created_at(Timestamp::from(created_at))
            .finalize(owner)
            .unwrap()
            .as_json()
    }

    fn stream_pass(
        owner: &Keys,
        device_public_key: &str,
        created_at: u64,
        expires_at: u64,
    ) -> String {
        EventBuilder::new(Kind::Custom(authorization::PERSON_PASS_EVENT_KIND), "")
            .tags([
                Tag::parse(["d", &format!("org.korri.person-pass:{}", "11".repeat(32))]).unwrap(),
                Tag::parse(["device", device_public_key]).unwrap(),
                Tag::parse(["tier", "guest"]).unwrap(),
                Tag::parse(["expires", &expires_at.to_string()]).unwrap(),
                Tag::parse(["scope", authorization::STREAM_LAUNCH_SCOPE]).unwrap(),
            ])
            .custom_created_at(Timestamp::from(created_at))
            .finalize(owner)
            .unwrap()
            .as_json()
    }

    fn pass_revocation(owner: &Keys, pass_event_id: &str, created_at: u64) -> String {
        EventBuilder::new(Kind::Custom(5), "")
            .tags([
                Tag::parse(["e", pass_event_id]).unwrap(),
                Tag::parse(["k", &authorization::PERSON_PASS_EVENT_KIND.to_string()]).unwrap(),
            ])
            .custom_created_at(Timestamp::from(created_at))
            .finalize(owner)
            .unwrap()
            .as_json()
    }

    #[tokio::test]
    async fn secure_peer_catalog_uses_the_requesting_principals_person_key() {
        const HOST: &str = "0000000000000000000000000000000000000000000000000000000000000005";
        const OWNER_CLIENT: &str =
            "0000000000000000000000000000000000000000000000000000000000000006";
        const GUEST_CLIENT: &str =
            "0000000000000000000000000000000000000000000000000000000000000007";
        const NOW: u64 = 1_700_000_000;
        let owner = Keys::generate();
        let guest_owner = Keys::generate();
        let owner_secret = owner.secret_key().to_secret_hex();
        let guest_owner_secret = guest_owner.secret_key().to_secret_hex();
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            "label = \"zao\"\n[[games]]\nid = \"wario\"\ntitle = \"Wario Land 4\"\ncommand = [\"game\"]\n",
        )
        .unwrap();
        let host_private = tempfile::tempdir().unwrap();
        let owner_private = tempfile::tempdir().unwrap();
        let guest_private = tempfile::tempdir().unwrap();
        let host_identity = peer_rpc::test_owned_identity(host_private.path(), HOST, &owner_secret);
        let host_key = host_identity.device_public_key().unwrap().to_owned();
        let store = host::play_log::PlayLogStore::new(host_private.path());
        for (person, duration) in [(owner.public_key().to_hex(), 20.0), ("11".repeat(32), 45.0)] {
            store
                .record(
                    &host::play_log::PlayHistoryKey {
                        user_id: person,
                        game_id: "wario".into(),
                    },
                    host::play_log::PlayEntry {
                        occurred_at: "2026-09-04T10:00:00.000Z".into(),
                        duration_seconds: duration,
                        release_id: None,
                    },
                )
                .unwrap();
        }
        let server = serve_router(secure_host_router_with_certificate_adapter_at(
            &config,
            host_private.path(),
            RecordingMoonlightCertificates::matching("sunshine-host"),
            NOW,
        ))
        .await;

        let owner_credentials =
            peer_rpc::test_owned_credentials(owner_private.path(), OWNER_CLIENT, &owner_secret);
        let owner_catalog = upstream_native::NativeClient::new_secure_at(
            server.clone(),
            host_key.clone(),
            owner_credentials,
            NOW,
            "11".repeat(32),
            "22".repeat(32),
        )
        .catalog_snapshot()
        .await
        .unwrap();
        assert_eq!(
            owner_catalog.games[0]
                .play_stats
                .as_ref()
                .unwrap()
                .total_playtime_seconds,
            20.0
        );

        let guest_credentials = peer_rpc::test_owned_credentials(
            guest_private.path(),
            GUEST_CLIENT,
            &guest_owner_secret,
        );
        let guest_key = guest_credentials.public_key().unwrap();
        let guest_credentials = guest_credentials.with_person_pass(Some(stream_pass(
            &owner,
            &guest_key,
            NOW,
            NOW + 60,
        )));
        let guest_catalog = upstream_native::NativeClient::new_secure_at(
            server,
            host_key,
            guest_credentials,
            NOW,
            "33".repeat(32),
            "44".repeat(32),
        )
        .catalog_snapshot()
        .await
        .unwrap();
        assert_eq!(
            guest_catalog.games[0]
                .play_stats
                .as_ref()
                .unwrap()
                .total_playtime_seconds,
            45.0
        );
    }

    /// A brain forwards catalog reads to its peers as its own device, so
    /// every peer answers with the brain owner's play history. Only a caller
    /// proven to be that owner may receive it. A guest that holds a pass from
    /// the same owner is still a different person and must never see the
    /// owner's statistics through the brain hop.

    #[tokio::test]
    async fn same_owner_provisions_immediately_and_unauthorized_calls_have_no_effects() {
        const OTHER_OWNER: &str =
            "0000000000000000000000000000000000000000000000000000000000000004";
        const HOST: &str = "0000000000000000000000000000000000000000000000000000000000000005";
        const CLIENT: &str = "0000000000000000000000000000000000000000000000000000000000000006";
        let owner = Keys::generate();
        let owner_secret = owner.secret_key().to_secret_hex();
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"zao\"\n").unwrap();
        let host_private = tempfile::tempdir().unwrap();
        let client_private = tempfile::tempdir().unwrap();
        let host_identity = peer_rpc::test_owned_identity(host_private.path(), HOST, &owner_secret);
        let host_key = host_identity.device_public_key().unwrap().to_owned();
        let credentials =
            peer_rpc::test_owned_credentials(client_private.path(), CLIENT, &owner_secret);
        let client_key = credentials.public_key().unwrap();
        let adapter = RecordingMoonlightCertificates::matching("sunshine-host");
        const NOW: u64 = 1_700_000_000;
        let server = serve_router(secure_host_router_with_certificate_adapter_at(
            &config,
            host_private.path(),
            adapter.clone(),
            NOW,
        ))
        .await;
        upstream_native::NativeClient::new_secure_at(
            server.clone(),
            host_key.clone(),
            credentials,
            NOW,
            "11".repeat(32),
            "22".repeat(32),
        )
        .moonlight_certificate_provision("sunshine-host", TEST_CLIENT_PEM)
        .await
        .unwrap();
        assert_eq!(adapter.calls(), vec!["provision:sunshine-host"]);

        let replay_entries_before =
            std::fs::read_dir(host_private.path().join("identity/security-replay"))
                .unwrap()
                .count();
        let grant_before = std::fs::read(
            host_private
                .path()
                .join("identity/peer-certificates")
                .join(&client_key),
        )
        .unwrap();
        std::fs::remove_file(client_private.path().join("identity/owner.event.json")).unwrap();
        let different_owner =
            peer_rpc::test_owned_credentials(client_private.path(), CLIENT, OTHER_OWNER);
        let denied = upstream_native::NativeClient::new_secure_at(
            server,
            host_key,
            different_owner,
            NOW,
            "33".repeat(32),
            "44".repeat(32),
        )
        .moonlight_certificate_provision("sunshine-host", TEST_CLIENT_PEM)
        .await
        .unwrap_err();
        assert!(matches!(
            denied,
            upstreams::UpstreamError::MoonlightCertificatePeerUnavailable
        ));
        assert_eq!(adapter.calls(), vec!["provision:sunshine-host"]);
        assert_eq!(
            std::fs::read_dir(host_private.path().join("identity/security-replay"))
                .unwrap()
                .count(),
            replay_entries_before
        );
        assert_eq!(
            std::fs::read(
                host_private
                    .path()
                    .join("identity/peer-certificates")
                    .join(&client_key),
            )
            .unwrap(),
            grant_before
        );
        assert_eq!(
            std::fs::read_dir(
                host_private
                    .path()
                    .join("identity/authorization-revocations"),
            )
            .unwrap()
            .count(),
            0
        );
    }

    #[tokio::test]
    async fn owner_and_pass_revocations_reconcile_the_exact_sunshine_certificate() {
        const HOST: &str = "0000000000000000000000000000000000000000000000000000000000000005";
        const CLIENT: &str = "0000000000000000000000000000000000000000000000000000000000000006";
        const RELAYER: &str = "0000000000000000000000000000000000000000000000000000000000000007";
        let owner = Keys::generate();
        let owner_secret = owner.secret_key().to_secret_hex();
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"zao\"\n").unwrap();
        let host_private = tempfile::tempdir().unwrap();
        let client_private = tempfile::tempdir().unwrap();
        let relayer_private = tempfile::tempdir().unwrap();
        let host_identity = peer_rpc::test_owned_identity(host_private.path(), HOST, &owner_secret);
        let host_key = host_identity.device_public_key().unwrap().to_owned();
        let client_credentials =
            peer_rpc::test_owned_credentials(client_private.path(), CLIENT, &owner_secret);
        let client_key = client_credentials.public_key().unwrap();
        let relayer =
            peer_rpc::test_owned_credentials(relayer_private.path(), RELAYER, &owner_secret);
        let adapter = RecordingMoonlightCertificates::matching("sunshine-host");
        const NOW: u64 = 1_700_000_000;
        let server = serve_router(secure_host_router_with_certificate_adapter_at(
            &config,
            host_private.path(),
            adapter.clone(),
            NOW,
        ))
        .await;
        upstream_native::NativeClient::new_secure_at(
            server.clone(),
            host_key.clone(),
            client_credentials,
            NOW,
            "11".repeat(32),
            "22".repeat(32),
        )
        .moonlight_certificate_provision("sunshine-host", TEST_CLIENT_PEM)
        .await
        .unwrap();
        let relayer =
            relayer.with_revocations(vec![owner_revocation(&owner, &client_key, NOW + 1)]);
        upstream_native::NativeClient::new_secure_at(
            server,
            host_key,
            relayer,
            NOW,
            "33".repeat(32),
            "44".repeat(32),
        )
        .catalog_snapshot()
        .await
        .unwrap();
        assert_eq!(
            adapter.exact_revocations(),
            vec![("sunshine-host".into(), TEST_CLIENT_PEM.into())]
        );
    }

    #[tokio::test]
    async fn guest_stream_pass_provisions_and_expiry_reconciles_before_restart_launch() {
        const HOST: &str = "0000000000000000000000000000000000000000000000000000000000000005";
        const GUEST: &str = "0000000000000000000000000000000000000000000000000000000000000006";
        const RELAYER: &str = "0000000000000000000000000000000000000000000000000000000000000007";
        let owner = Keys::generate();
        let guest_owner = Keys::generate();
        let owner_secret = owner.secret_key().to_secret_hex();
        let guest_owner_secret = guest_owner.secret_key().to_secret_hex();
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(
            &config,
            "label = \"zao\"\n[[games]]\nid = \"neverball\"\ntitle = \"Neverball\"\ncommand = [\"neverball\"]\n",
        )
        .unwrap();
        let host_private = tempfile::tempdir().unwrap();
        let guest_private = tempfile::tempdir().unwrap();
        let relayer_private = tempfile::tempdir().unwrap();
        let host_identity = peer_rpc::test_owned_identity(host_private.path(), HOST, &owner_secret);
        let host_key = host_identity.device_public_key().unwrap().to_owned();
        let guest_credentials =
            peer_rpc::test_owned_credentials(guest_private.path(), GUEST, &guest_owner_secret);
        let guest_key = guest_credentials.public_key().unwrap();
        let pass = stream_pass(&owner, &guest_key, 1_700_000_000, 1_700_000_060);
        let guest_credentials = guest_credentials.with_person_pass(Some(pass));
        let adapter = RecordingMoonlightCertificates::matching("sunshine-host");
        let server = serve_router(secure_host_router_with_certificate_adapter_at(
            &config,
            host_private.path(),
            adapter.clone(),
            1_700_000_000,
        ))
        .await;
        upstream_native::NativeClient::new_secure_at(
            server,
            host_key.clone(),
            guest_credentials,
            1_700_000_000,
            "11".repeat(32),
            "22".repeat(32),
        )
        .moonlight_certificate_provision("sunshine-host", TEST_CLIENT_PEM)
        .await
        .unwrap();

        let restarted = serve_router(secure_host_router_with_certificate_adapter_at(
            &config,
            host_private.path(),
            adapter.clone(),
            1_700_000_060,
        ))
        .await;
        let relayer =
            peer_rpc::test_owned_credentials(relayer_private.path(), RELAYER, &owner_secret);
        let launch = upstream_native::NativeClient::new_secure_at(
            restarted,
            host_key,
            relayer,
            1_700_000_060,
            "33".repeat(32),
            "44".repeat(32),
        )
        .prepare_stream("neverball", None)
        .await;
        assert!(launch.is_ok());
        assert_eq!(
            adapter.calls(),
            vec!["provision:sunshine-host", "revoke:sunshine-host"]
        );
        assert_eq!(
            adapter.exact_revocations(),
            vec![("sunshine-host".into(), TEST_CLIENT_PEM.into())]
        );
    }

    #[tokio::test]
    async fn signed_pass_revocation_removes_a_guest_certificate() {
        const HOST: &str = "0000000000000000000000000000000000000000000000000000000000000005";
        const GUEST: &str = "0000000000000000000000000000000000000000000000000000000000000006";
        const RELAYER: &str = "0000000000000000000000000000000000000000000000000000000000000007";
        let owner = Keys::generate();
        let guest_owner = Keys::generate();
        let owner_secret = owner.secret_key().to_secret_hex();
        let guest_owner_secret = guest_owner.secret_key().to_secret_hex();
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"zao\"\n").unwrap();
        let host_private = tempfile::tempdir().unwrap();
        let guest_private = tempfile::tempdir().unwrap();
        let relayer_private = tempfile::tempdir().unwrap();
        let host_identity = peer_rpc::test_owned_identity(host_private.path(), HOST, &owner_secret);
        let host_key = host_identity.device_public_key().unwrap().to_owned();
        let guest_credentials =
            peer_rpc::test_owned_credentials(guest_private.path(), GUEST, &guest_owner_secret);
        let guest_key = guest_credentials.public_key().unwrap();
        let pass = stream_pass(&owner, &guest_key, 1_700_000_000, 1_700_000_060);
        let pass_id = identity::DeviceIdentity::verify_event(&pass).unwrap().id;
        let guest_with_pass = guest_credentials.with_person_pass(Some(pass));
        let adapter = RecordingMoonlightCertificates::matching("sunshine-host");
        let server = serve_router(secure_host_router_with_certificate_adapter_at(
            &config,
            host_private.path(),
            adapter.clone(),
            1_700_000_000,
        ))
        .await;
        upstream_native::NativeClient::new_secure_at(
            server.clone(),
            host_key.clone(),
            guest_with_pass.clone(),
            1_700_000_000,
            "11".repeat(32),
            "22".repeat(32),
        )
        .moonlight_certificate_provision("sunshine-host", TEST_CLIENT_PEM)
        .await
        .unwrap();
        let relayer =
            peer_rpc::test_owned_credentials(relayer_private.path(), RELAYER, &owner_secret)
                .with_revocations(vec![pass_revocation(&owner, &pass_id, 1_700_000_001)]);
        upstream_native::NativeClient::new_secure_at(
            server,
            host_key.clone(),
            relayer,
            1_700_000_000,
            "33".repeat(32),
            "44".repeat(32),
        )
        .catalog_snapshot()
        .await
        .unwrap();
        assert_eq!(
            adapter.exact_revocations(),
            vec![("sunshine-host".into(), TEST_CLIENT_PEM.into())]
        );

        let restarted = serve_router(secure_host_router_with_certificate_adapter_at(
            &config,
            host_private.path(),
            adapter.clone(),
            1_700_000_000,
        ))
        .await;
        let denied = upstream_native::NativeClient::new_secure_at(
            restarted,
            host_key,
            guest_with_pass,
            1_700_000_000,
            "55".repeat(32),
            "66".repeat(32),
        )
        .moonlight_certificate_provision("sunshine-host", TEST_CLIENT_PEM)
        .await
        .unwrap_err();
        assert!(matches!(
            denied,
            upstreams::UpstreamError::MoonlightCertificatePeerUnavailable
        ));
        assert_eq!(
            adapter.calls(),
            vec!["provision:sunshine-host", "revoke:sunshine-host"]
        );
    }

    #[tokio::test]
    async fn host_certificate_rpc_delegates_only_on_lan_and_rejects_invalid_pem() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"zao\"\n").unwrap();
        let adapter = RecordingMoonlightCertificates::matching("sunshine-host");
        let (lan, local) = host_routers_with_certificate_adapter(&config, adapter.clone());

        let attest = rpc_body(
            lan.clone(),
            r#"{"_tag":"app.moonlight.certificate.attest","payload":{"hostUuid":"sunshine-host"}}"#,
        )
        .await;
        assert_eq!(attest["outcome"]["_tag"], "Ok");
        assert_eq!(attest["outcome"]["payload"]["matched"], true);

        let provision = rpc_body(
            lan.clone(),
            &serde_json::json!({
                "_tag": "app.moonlight.certificate.provision",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
        )
        .await;
        assert_eq!(provision["outcome"]["_tag"], "Ok");
        assert!(provision["outcome"]["payload"]["serverCertificate"]
            .as_str()
            .unwrap()
            .contains("BEGIN CERTIFICATE"));

        let revoke = rpc_body(
            lan.clone(),
            &serde_json::json!({
                "_tag": "app.moonlight.certificate.revoke",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
        )
        .await;
        assert_eq!(revoke["outcome"]["payload"]["removed"], true);

        let before_invalid = adapter.calls();
        let invalid = rpc_body(
            lan,
            r#"{"_tag":"app.moonlight.certificate.provision","payload":{"hostUuid":"sunshine-host","clientCertificate":"secret-pem-body"}}"#,
        )
        .await;
        assert_eq!(
            invalid["outcome"]["payload"]["code"],
            "InvalidMoonlightClientCertificate"
        );
        assert_eq!(adapter.calls(), before_invalid);
        assert!(!invalid.to_string().contains("secret-pem-body"));

        for request in [
            r#"{"_tag":"app.moonlight.certificate.attest","payload":{"hostUuid":"sunshine-host"}}"#
                .to_owned(),
            serde_json::json!({
                "_tag": "app.moonlight.certificate.provision",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
            serde_json::json!({
                "_tag": "app.moonlight.certificate.revoke",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
        ] {
            let body = rpc_body(local.clone(), &request).await;
            assert_eq!(body["outcome"]["payload"]["code"], "OperationUnsupported");
        }
    }

    #[tokio::test]
    async fn brain_routes_certificate_mutation_to_one_attested_native_peer_only() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
        crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
            .unwrap();

        let first_config = root.path().join("first.toml");
        let second_config = root.path().join("second.toml");
        std::fs::write(&first_config, "label = \"first\"\n").unwrap();
        std::fs::write(&second_config, "label = \"second\"\n").unwrap();
        let first = RecordingMoonlightCertificates::matching("other-host");
        let second = RecordingMoonlightCertificates::matching("sunshine-host");
        let first_url =
            serve_router(host_routers_with_certificate_adapter(&first_config, first.clone()).0)
                .await;
        let second_url =
            serve_router(host_routers_with_certificate_adapter(&second_config, second.clone()).0)
                .await;
        let legacy_contacts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let contacts = legacy_contacts.clone();
        let legacy = Router::new().fallback(move || {
            let contacts = contacts.clone();
            async move {
                contacts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                StatusCode::NOT_FOUND
            }
        });
        let legacy_url = serve_router(legacy).await;
        std::fs::write(
            root.path().join("upstreams.json"),
            serde_json::json!([
                {"label":"legacy","kind":"legacy","baseUrl":legacy_url},
                {"label":"first","kind":"native","baseUrl":first_url},
                {"label":"second","kind":"native","baseUrl":second_url}
            ])
            .to_string(),
        )
        .unwrap();
        let brain = router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );
        let provision = rpc_body_authorized(
            brain,
            &serde_json::json!({
                "_tag": "app.moonlight.certificate.provision",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(provision["outcome"]["_tag"], "Ok");
        assert_eq!(first.calls(), vec!["attest:sunshine-host"]);
        assert_eq!(
            second.calls(),
            vec!["attest:sunshine-host", "provision:sunshine-host"]
        );
        assert_eq!(legacy_contacts.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    // 1a1b489b6: an attest failure from one peer means "no match" there; a
    // failure is reported only when no peer matched.
    #[tokio::test]
    async fn brain_provisions_the_live_match_beside_an_unavailable_peer() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
        crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
            .unwrap();
        let config = root.path().join("live.toml");
        std::fs::write(&config, "label = \"live\"\n").unwrap();
        let live = RecordingMoonlightCertificates::matching("sunshine-host");
        let live_url =
            serve_router(host_routers_with_certificate_adapter(&config, live.clone()).0).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unavailable_url = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        std::fs::write(
            root.path().join("upstreams.json"),
            serde_json::json!([
                {"label":"unavailable","kind":"native","baseUrl":unavailable_url},
                {"label":"live","kind":"native","baseUrl":live_url}
            ])
            .to_string(),
        )
        .unwrap();
        let brain = router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );
        let body = rpc_body_authorized(
            brain,
            &serde_json::json!({
                "_tag": "app.moonlight.certificate.provision",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(body["outcome"]["_tag"], "Ok", "{body}");
        assert_eq!(
            live.calls(),
            vec!["attest:sunshine-host", "provision:sunshine-host"]
        );
        assert!(!body.to_string().contains(&unavailable_url));
    }

    #[tokio::test]
    async fn brain_fails_closed_when_the_only_attestation_peer_is_unavailable() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
        crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
            .unwrap();
        let config = root.path().join("other.toml");
        std::fs::write(&config, "label = \"other\"\n").unwrap();
        let other = RecordingMoonlightCertificates::matching("another-host");
        let other_url =
            serve_router(host_routers_with_certificate_adapter(&config, other.clone()).0).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unavailable_url = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        std::fs::write(
            root.path().join("upstreams.json"),
            serde_json::json!([
                {"label":"unavailable","kind":"native","baseUrl":unavailable_url},
                {"label":"other","kind":"native","baseUrl":other_url}
            ])
            .to_string(),
        )
        .unwrap();
        let brain = router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );
        let body = rpc_body_authorized(
            brain,
            &serde_json::json!({
                "_tag": "app.moonlight.certificate.provision",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(
            body["outcome"]["payload"]["code"], "MoonlightCertificatePeerUnavailable",
            "{body}"
        );
        assert_eq!(other.calls(), vec!["attest:sunshine-host"]);
        assert!(!body.to_string().contains(&unavailable_url));
    }

    #[tokio::test]
    async fn brain_rejects_a_host_uuid_change_between_attest_and_mutation() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
        crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
            .unwrap();
        let config = root.path().join("changing.toml");
        std::fs::write(&config, "label = \"changing\"\n").unwrap();
        let changing = Arc::new(ChangingMoonlightCertificates::default());
        let peer_url =
            serve_router(host_routers_with_certificate_adapter(&config, changing.clone()).0).await;
        std::fs::write(
            root.path().join("upstreams.json"),
            serde_json::json!([
                {"label":"changing","kind":"native","baseUrl":peer_url}
            ])
            .to_string(),
        )
        .unwrap();
        let brain = router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );
        let body = rpc_body_authorized(
            brain,
            &serde_json::json!({
                "_tag": "app.moonlight.certificate.provision",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(body["outcome"]["payload"]["code"], "MoonlightHostChanged");
        assert!(!body.to_string().contains("peer-controlled"));
        assert_eq!(
            changing.calls.lock().unwrap().as_slice(),
            ["attest:sunshine-host", "provision:sunshine-host"]
        );
    }

    #[tokio::test]
    async fn brain_rejects_zero_or_ambiguous_certificate_routes_without_mutation() {
        for expected in ["none", "sunshine-host"] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
            crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
                .unwrap();
            let mut urls = Vec::new();
            let mut adapters = Vec::new();
            for index in 0..2 {
                let config = root.path().join(format!("host-{index}.toml"));
                std::fs::write(&config, format!("label = \"host-{index}\"\n")).unwrap();
                let adapter = RecordingMoonlightCertificates::matching(expected);
                urls.push(
                    serve_router(host_routers_with_certificate_adapter(&config, adapter.clone()).0)
                        .await,
                );
                adapters.push(adapter);
            }
            std::fs::write(
                root.path().join("upstreams.json"),
                serde_json::json!([
                    {"label":"one","kind":"native","baseUrl":urls[0]},
                    {"label":"two","kind":"native","baseUrl":urls[1]}
                ])
                .to_string(),
            )
            .unwrap();
            let brain = router_with_capability_and_local_root(
                "right-token",
                "https://shell.example",
                root.path(),
            );
            let body = rpc_body_authorized(
                brain,
                &serde_json::json!({
                    "_tag": "app.moonlight.certificate.provision",
                    "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
                })
                .to_string(),
                Some("right-token"),
            )
            .await;
            let expected_code = if expected == "none" {
                "MoonlightHostNotFound"
            } else {
                "MoonlightHostAmbiguous"
            };
            assert_eq!(body["outcome"]["payload"]["code"], expected_code);
            for adapter in adapters {
                assert!(adapter
                    .calls()
                    .iter()
                    .all(|call| call.starts_with("attest:")));
            }
        }
    }

    #[tokio::test]
    async fn brain_provisions_the_one_matching_peer_beside_peers_without_certificate_control() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
        crate::config::test_fixtures::write(root.path().join("catalog/library.yaml"), "{}\n")
            .unwrap();
        let failing_config = root.path().join("failing.toml");
        std::fs::write(&failing_config, "label = \"failing\"\n").unwrap();
        let failing_url = serve_router(
            host_routers_with_certificate_adapter(
                &failing_config,
                Arc::new(FailingMoonlightCertificates),
            )
            .0,
        )
        .await;
        let host_config = root.path().join("host.toml");
        std::fs::write(&host_config, "label = \"host\"\n").unwrap();
        let host = RecordingMoonlightCertificates::matching("sunshine-host");
        let host_url =
            serve_router(host_routers_with_certificate_adapter(&host_config, host.clone()).0).await;
        std::fs::write(
            root.path().join("upstreams.json"),
            serde_json::json!([
                {"label":"failing","kind":"native","baseUrl":failing_url},
                {"label":"host","kind":"native","baseUrl":host_url}
            ])
            .to_string(),
        )
        .unwrap();
        let brain = router_with_capability_and_local_root(
            "right-token",
            "https://shell.example",
            root.path(),
        );
        let body = rpc_body_authorized(
            brain,
            &serde_json::json!({
                "_tag": "app.moonlight.certificate.provision",
                "payload": {"hostUuid": "sunshine-host", "clientCertificate": TEST_CLIENT_PEM}
            })
            .to_string(),
            Some("right-token"),
        )
        .await;
        assert_eq!(body["outcome"]["_tag"], "Ok", "{body}");
        assert_eq!(
            host.calls(),
            ["attest:sunshine-host", "provision:sunshine-host"]
        );
    }

    #[test]
    fn a_words_switch_keeps_its_words_and_bunker_uri_out_of_debug() {
        let words =
            "leader monkey parrot ring guide accident before fence cannon height naive bean";
        let plain: IdentityWordsSwitchRequest = serde_json::from_value(serde_json::json!({
            "words": words,
            "dataDisposition": "transfer",
            "trustLossConfirmed": true,
        }))
        .unwrap();
        assert_eq!(plain.current_owner_bunker_uri, None);
        assert!(!serde_json::to_string(&plain)
            .unwrap()
            .contains("currentOwnerBunkerUri"));
        let with_uri: IdentityWordsSwitchRequest = serde_json::from_value(serde_json::json!({
            "words": words,
            "currentOwnerBunkerUri": "bunker://aa?relay=wss%3A%2F%2Frelay.example.com&secret=hush",
            "dataDisposition": "delete",
            "trustLossConfirmed": true,
        }))
        .unwrap();
        assert!(with_uri.current_owner_bunker_uri.is_some());
        let shown = format!("{with_uri:?}");
        for secret in ["leader", "bean", "bunker", "hush"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
