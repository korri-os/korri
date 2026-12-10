pub(crate) mod compositor_focus;
pub mod display_placement;
pub(crate) mod launch_diagnostics;
mod save_status_projection;
mod sway_ipc;
#[cfg(test)]
pub(crate) mod sway_test_peer;
mod systemd_observation;
#[cfg(test)]
pub(crate) use compositor_focus::CompositorControl;
#[cfg(test)]
mod client_shape_tests;
mod config;
pub(crate) mod control;
#[cfg(feature = "fixture")]
mod fixture_units;
#[cfg(test)]
mod hook_tests;
mod hooks;
mod identity;
mod input_coordination;
mod input_seat;
mod launch_reservation;
mod launch_services;
mod live_shape;
mod live_shape_effect;
pub(crate) mod moonlight_certificate;
mod netplay;
mod occupied_seats;
pub(crate) mod play_log;
mod prepare;
mod shape_owner;
pub(crate) use prepare::configured_compositor;
mod private_input;
pub(crate) mod retroarch_control;
#[cfg(test)]
mod route_state_tests;
mod saves;
mod session_state;
mod shared_play;
mod systemd_unit;
pub(crate) use prepare::configured_shell;
pub(crate) use systemd_unit::{configured_runtime_identity, ShellUnit};

use crate::launch_timeline;
use crate::plugin::{
    SessionControlDeclarationInteraction, SessionControlEffect, SessionControlOwnerKind,
};
use crate::{
    config::{
        resolver::resolve_launchable_routes,
        snapshot::{ConfigSnapshotCoordinator, SnapshotAuthorization},
    },
    identity::DeviceIdentity,
    launcher::linux_plugin,
    plugin_policy, CatalogSnapshot, Game, GameIdentity, GameSource, RpcFailure, SessionControl,
    SessionControlCompleted, SessionControlFailure, SessionControlFailureReason,
    SessionControlGroup, SessionControlInteraction, SessionControlInvokeOutcome,
    SessionControlInvokeRequest, SessionControls, SessionPrepared, SourceCatalogState,
    SourceStatus, SourceStreamControlState,
};
use config::{HostConfig, HostConfigError};
use moonlight_certificate::MoonlightCertificateAdapter;
use prepare::HostLauncher;
use retroarch_control::{NetworkRetroarchControl, RetroarchControlExecutor};
use session_state::{
    HostSessionControl, HostSessionEffectFailure, HostSessionFreezeChange, HostSessionStatus,
    HostSessionStop,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
pub(crate) use systemd_unit::{
    viewer_lifecycle_socket, LaunchSandbox, LaunchUnitBackend, LaunchUnitError,
    LaunchUnitErrorKind, LaunchUnitState, SystemdLaunchUnitBackend, RUNNER_ID_ENV,
};

#[derive(Clone)]
struct DynamicHostGame {
    id: String,
    title: String,
    identity: Option<GameIdentity>,
    /// `LocalGame.releaseIdentity` of the same game.
    release_identity: Option<GameIdentity>,
    /// `LocalGame.system` and `LocalGame.systemId` of the same route, as
    /// `launcher::local_game_from_route` derives them (ADR 0094).
    system: String,
    system_id: Option<String>,
}

/// Whether a catalog read adds the games' stored art (ADR 0094). Only a
/// catalog that a surface or a peer shows needs it; a read for availability
/// or for game ids does not.
#[derive(Clone, Copy)]
enum CatalogArt {
    With,
    Without,
}

#[derive(Clone)]
struct DynamicHostRuntime {
    games: Vec<DynamicHostGame>,
    declared_ids: std::collections::BTreeSet<String>,
    failures: Vec<RpcFailure>,
}

impl DynamicHostRuntime {
    fn validate_static_games(&self, config: &HostConfig) -> Result<(), RpcFailure> {
        for game in &config.games {
            if self.declared_ids.contains(&game.id) {
                return Err(dynamic_failure(format!(
                    "game id {:?} is declared by both host.toml and catalog/library.yaml",
                    game.id
                )));
            }
        }
        Ok(())
    }

    fn from_root_with_registry(
        root: &Path,
        registry: &crate::plugin::PluginRegistry,
        person: Option<&str>,
    ) -> Result<Self, RpcFailure> {
        let coordinator = ConfigSnapshotCoordinator::new(root);
        let state = coordinator.reload();
        if state.authorization != SnapshotAuthorization::Authorized {
            return Err(dynamic_failure(
                state
                    .diagnostic
                    .map(|diagnostic| diagnostic.message)
                    .unwrap_or_else(|| "host library is unavailable".into()),
            ));
        }
        if let Some(diagnostic) = state.diagnostic {
            return Err(dynamic_failure(diagnostic.message));
        }
        let catalog =
            resolve_launchable_routes(root, &state.snapshot, registry, std::iter::empty());
        if catalog.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == crate::config::resolver::RouteDiagnosticCode::LocalRouteCollision
        }) {
            return Err(dynamic_failure(
                catalog
                    .diagnostics
                    .into_iter()
                    .map(|diagnostic| diagnostic.message)
                    .collect::<Vec<_>>()
                    .join("; "),
            ));
        }
        let mut failures: Vec<_> = catalog
            .diagnostics
            .iter()
            .map(crate::route_diagnostic_failure)
            .collect();
        let mut games = Vec::new();
        let mut by_game = std::collections::BTreeMap::<_, Vec<_>>::new();
        for route in catalog.routes {
            by_game
                .entry(route.playable_id.clone())
                .or_default()
                .push(route);
        }
        for candidates in by_game.into_values() {
            let candidate = &candidates[0];
            // Missing stored runners fall back through the cascade. The
            // settings snapshot and launch warning explain the skipped place.
            if let Err(error) =
                crate::config::resolver::linux_route_selection(&state.snapshot, &candidates, None)
            {
                failures.push(crate::route_diagnostic_failure(&error));
            }
            for route in &candidates {
                match linux_plugin::preflight_route(root, &state.snapshot, registry, route, person)
                {
                    Ok(warnings) => failures.extend(warnings.into_iter().map(|warning| {
                        RpcFailure::new("LaunchSettingUnsupported", warning.message)
                    })),
                    Err(error) => failures.push(crate::game_routes::launch_failure(error)),
                }
            }
            games.push(DynamicHostGame {
                id: candidate.playable_id.clone(),
                title: candidate
                    .title
                    .clone()
                    .unwrap_or_else(|| candidate.release_id.clone()),
                identity: candidate.identity.clone(),
                release_identity: state
                    .snapshot
                    .release_identity(&candidate.playable_id)
                    .filter(|release| candidate.identity.as_ref() != Some(release)),
                system_id: (!candidate.system_id.is_empty()).then(|| candidate.system_id.clone()),
                system: candidate
                    .system_title
                    .clone()
                    .unwrap_or_else(|| candidate.system_id.clone()),
            });
        }
        Ok(Self {
            games,
            declared_ids: state.snapshot.library.keys().cloned().collect(),
            failures,
        })
    }
}

#[derive(Clone)]
enum DynamicHostSource {
    Installed(PathBuf),
    #[cfg(test)]
    Selected(PathBuf, Arc<crate::plugin::PluginRegistry>),
    #[cfg(test)]
    Fixed(DynamicHostRuntime),
}

impl DynamicHostSource {
    fn load(&self, person: Option<&str>) -> Result<DynamicHostRuntime, RpcFailure> {
        match self {
            Self::Installed(root) => {
                let registry = plugin_policy::installed_registry()
                    .map_err(|error| dynamic_failure(error.to_string()))?;
                DynamicHostRuntime::from_root_with_registry(root, &registry, person)
            }
            #[cfg(test)]
            Self::Selected(root, registry) => {
                DynamicHostRuntime::from_root_with_registry(root, registry, person)
            }
            #[cfg(test)]
            Self::Fixed(runtime) => Ok(runtime.clone()),
        }
    }
}

const MAX_CONCURRENT_CERTIFICATE_CONTROLS: usize = 4;

/// Observe focus and completion even when no surface host can poll.
const SHELL_WATCH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

/// Absorb brief watcher queries without hiding owned startup identity behind
/// a committing helper that can hold transition authority for seconds.
const PENDING_STATUS_LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

fn identity_keys(private_state_root: &Path) -> (Option<String>, Option<String>) {
    let Some(identity) = DeviceIdentity::load_or_create(private_state_root).ok() else {
        return (None, None);
    };
    let device_public_key = identity.device_public_key().map(str::to_owned);
    let owner_public_key = match identity.state() {
        crate::identity::IdentityState::Owned {
            owner_public_key, ..
        } => Some(owner_public_key.clone()),
        _ => None,
    };
    (device_public_key, owner_public_key)
}

struct HostLaunchCommand {
    steps: Option<Vec<crate::plugin::RunnerStep>>,
    hooks: Option<hooks::LaunchHooks>,
    limits: Option<crate::launch_settings::session::SessionLimits>,
    command: Vec<String>,
    runner_id: Option<String>,
    warnings: Vec<crate::launcher::typed_settings::LaunchWarning>,
}

/// Runs after a session RPC with the RPC's method name.
#[cfg(test)]
type SessionRpcProbe = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct HostRuntime {
    native_activity: Option<Arc<crate::surface_host_input::SurfaceHostInputSource>>,
    save_service: Arc<std::sync::OnceLock<Arc<crate::saves::peer::SavePeerService>>>,
    save_projection: Arc<
        std::sync::OnceLock<Result<Arc<save_status_projection::SaveStatusProjection>, RpcFailure>>,
    >,
    private_state_root: PathBuf,
    pub(crate) route_write_lock: Arc<std::sync::Mutex<()>>,
    /// The active session's title, found once per launch. See
    /// `shared_play::ActiveTitle`.
    active_title: Arc<std::sync::Mutex<Option<shared_play::ActiveTitle>>>,
    /// Held by the one title lookup in flight; other status reads wait on it.
    title_lookup: Arc<std::sync::Mutex<()>>,
    launch_reservations: launch_reservation::LaunchReservations,
    // Tests can delay one response after the real setter releases its lock.
    #[cfg(test)]
    after_launch_settings_write: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    before_reserved_route: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    after_reserved_start: Option<Arc<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    after_session_rpc: Option<SessionRpcProbe>,
    config: Result<HostConfig, HostConfigError>,
    launcher: Option<HostLauncher>,
    dynamic: Option<DynamicHostSource>,
    device_public_key: Option<String>,
    moonlight_certificate: Arc<dyn MoonlightCertificateAdapter>,
    moonlight_certificate_permits: Arc<tokio::sync::Semaphore>,
    retroarch_control: Arc<dyn RetroarchControlExecutor>,
    input_coordinator: Option<Arc<input_coordination::SeatCoordinator>>,
    /// ADR 0017: discovery and the store run on this device's own installed
    /// library, so one korrid finds, downloads and launches.
    library_discovery: Option<crate::discovery::DiscoveryLifecycleCoordinator>,
}

impl HostRuntime {
    pub(crate) fn for_starting_device(mut self, device: Option<String>) -> Self {
        self.launcher = self
            .launcher
            .map(|launcher| launcher.for_starting_device(device));
        self
    }

    pub(crate) async fn require_session_starter(
        &self,
        device: &str,
        expected: Option<&str>,
    ) -> Result<(), RpcFailure> {
        let runtime = self.clone();
        let device = device.to_owned();
        let expected = expected.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            runtime
                .control()?
                .require_session_starter(&device, expected.as_deref())
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) fn private_state_root(&self) -> &Path {
        &self.private_state_root
    }
    pub fn from_path(path: &Path) -> Self {
        Self::from_paths(path, None)
    }

    pub fn from_paths(path: &Path, storage_root: Option<PathBuf>) -> Self {
        Self::from_paths_with_private_state(path, storage_root, PathBuf::from("korri-state"))
    }

    pub fn from_paths_with_private_state(
        path: &Path,
        storage_root: Option<PathBuf>,
        private_state_root: PathBuf,
    ) -> Self {
        Self::from_paths_with_native_input(path, storage_root, private_state_root, None)
    }

    pub(crate) fn from_paths_with_native_input(
        path: &Path,
        storage_root: Option<PathBuf>,
        private_state_root: PathBuf,
        native: Option<Arc<crate::surface_host_input::SurfaceHostInputSource>>,
    ) -> Self {
        let units = SystemdLaunchUnitBackend::default();
        units.clean_steam_leftovers();
        Self::from_paths_with_units(
            path,
            storage_root,
            private_state_root,
            native,
            Arc::new(units),
        )
    }

    /// The federation fixture's host (feature `fixture`): its game units live
    /// in memory, and nothing runs (`fixture_units.rs`).
    #[cfg(feature = "fixture")]
    pub(crate) fn from_paths_with_fixture_units(
        path: &Path,
        storage_root: Option<PathBuf>,
        private_state_root: PathBuf,
    ) -> Self {
        Self::from_paths_with_units(
            path,
            storage_root,
            private_state_root,
            None,
            Arc::new(fixture_units::FixtureLaunchUnits::default()),
        )
    }

    fn from_paths_with_units(
        path: &Path,
        storage_root: Option<PathBuf>,
        private_state_root: PathBuf,
        native: Option<Arc<crate::surface_host_input::SurfaceHostInputSource>>,
        units: Arc<dyn LaunchUnitBackend>,
    ) -> Self {
        let native_activity = native.clone();
        let config = HostConfig::read(path);
        let socket = std::env::var_os("KORRID_INPUT_SEAT_CONTROL_SOCKET")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/run/korri-input-seat/control.sock"));
        let coordinator = input_coordination::SeatCoordinator::connect(&socket, native.clone());
        let input_coordinator = coordinator.as_ref().ok().cloned();
        let manager = Arc::new(input_seat::UnixInputSeatManager::new(socket, coordinator));
        let launcher = config.as_ref().ok().map(|config| {
            let launcher = HostLauncher::new(config, &private_state_root, units, manager, native);
            let count = storage_root
                .as_ref()
                .ok_or_else(|| "device settings root is not configured".to_string())
                .and_then(|root| {
                    // device.yaml only: plugin state must never fence input.
                    crate::config::settings::read_player_count(root).map_err(|e| e.to_string())
                });
            if let Err(error) = count.and_then(|count| launcher.control().initialize_input(count)) {
                launcher.control().fence_input();
                eprintln!("korrid: input pool startup reconciliation failed: {error}");
            }
            launcher
        });
        if let Some(root) = &storage_root {
            if let Err(error) = crate::launch_settings::resolution::apply_device(
                root,
                &crate::launch_settings::helper::Client::default(),
            ) {
                eprintln!("korrid: startup device limits unavailable: {error}");
            }
        }
        let dynamic = storage_root.map(DynamicHostSource::Installed);
        let (device_public_key, _) = identity_keys(&private_state_root);
        Self {
            private_state_root,
            native_activity,
            save_service: Arc::new(std::sync::OnceLock::new()),
            save_projection: Arc::new(std::sync::OnceLock::new()),
            route_write_lock: Arc::new(std::sync::Mutex::new(())),
            active_title: Arc::new(std::sync::Mutex::new(None)),
            title_lookup: Arc::new(std::sync::Mutex::new(())),
            launch_reservations: launch_reservation::LaunchReservations::default(),
            #[cfg(test)]
            after_launch_settings_write: None,
            #[cfg(test)]
            before_reserved_route: None,
            #[cfg(test)]
            after_reserved_start: None,
            #[cfg(test)]
            after_session_rpc: None,
            config,
            launcher,
            dynamic,
            device_public_key,
            moonlight_certificate: moonlight_certificate::production_adapter(),
            moonlight_certificate_permits: Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_CERTIFICATE_CONTROLS,
            )),
            retroarch_control: Arc::new(NetworkRetroarchControl::default()),
            input_coordinator,
            library_discovery: None,
        }
    }

    pub(crate) fn private_input_router(&self) -> Option<axum::Router> {
        self.input_coordinator.clone().map(private_input::router)
    }

    #[cfg(test)]
    pub(crate) fn from_paths_with_backend(
        path: &Path,
        storage_root: Option<PathBuf>,
        private_state_root: PathBuf,
        backend: Arc<dyn LaunchUnitBackend>,
    ) -> Self {
        let config = HostConfig::read(path);
        let launcher = config
            .as_ref()
            .ok()
            .map(|config| HostLauncher::with_backend(config, &private_state_root, backend));
        let dynamic = storage_root.map(DynamicHostSource::Installed);
        let (device_public_key, _) = identity_keys(&private_state_root);
        Self {
            private_state_root,
            native_activity: None,
            save_service: Arc::new(std::sync::OnceLock::new()),
            save_projection: Arc::new(std::sync::OnceLock::new()),
            route_write_lock: Arc::new(std::sync::Mutex::new(())),
            active_title: Arc::new(std::sync::Mutex::new(None)),
            title_lookup: Arc::new(std::sync::Mutex::new(())),
            launch_reservations: launch_reservation::LaunchReservations::default(),
            after_launch_settings_write: None,
            before_reserved_route: None,
            after_reserved_start: None,
            after_session_rpc: None,
            config,
            launcher,
            dynamic,
            device_public_key,
            moonlight_certificate: moonlight_certificate::production_adapter(),
            moonlight_certificate_permits: Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_CERTIFICATE_CONTROLS,
            )),
            retroarch_control: Arc::new(NetworkRetroarchControl::default()),
            input_coordinator: None,
            library_discovery: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_paths_with_backends(
        path: &Path,
        storage_root: Option<PathBuf>,
        private_state_root: PathBuf,
        backend: Arc<dyn LaunchUnitBackend>,
        moonlight_certificate: Arc<dyn MoonlightCertificateAdapter>,
    ) -> Self {
        let mut runtime =
            Self::from_paths_with_backend(path, storage_root, private_state_root, backend);
        runtime.moonlight_certificate = moonlight_certificate;
        runtime
    }

    /// The games without their stored art: for a read that needs only
    /// whether, or which, games are listed.
    pub fn catalog_snapshot(&self) -> Result<CatalogSnapshot, RpcFailure> {
        self.catalog_snapshot_blocking(None, CatalogArt::Without)
    }

    pub async fn catalog_snapshot_for(
        &self,
        person_public_key: Option<&str>,
    ) -> Result<CatalogSnapshot, RpcFailure> {
        let runtime = self.clone();
        let person_public_key = person_public_key.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            runtime.catalog_snapshot_blocking(person_public_key.as_deref(), CatalogArt::With)
        })
        .await
        .map_err(host_worker_failure)?
    }

    /// `art`: whether to add each library game's stored cover and images.
    fn catalog_snapshot_blocking(
        &self,
        person_public_key: Option<&str>,
        art: CatalogArt,
    ) -> Result<CatalogSnapshot, RpcFailure> {
        let config = self.config.as_ref().map_err(config_failure)?;
        let source = GameSource {
            device_public_key: self.device_public_key.clone(),
            label: config.label.clone(),
            is_local: true,
        };
        let stats_for = |game_id: &str| -> Result<_, RpcFailure> {
            let Some(person_public_key) = person_public_key else {
                return Ok(None);
            };
            let launcher = self.launcher.as_ref().ok_or_else(|| {
                config_failure(self.config.as_ref().expect_err("invalid host config"))
            })?;
            launcher
                .control()
                .play_log()
                .stats(&play_log::PlayHistoryKey {
                    user_id: person_public_key.to_owned(),
                    game_id: game_id.to_owned(),
                })
                .map(Some)
                .map_err(|error| RpcFailure::new("PlayLogUnavailable", error.to_string()))
        };
        let mut games = Vec::with_capacity(config.games.len());
        for game in &config.games {
            games.push(Game {
                id: game.id.clone(),
                title: game.title.clone(),
                host: Some(config.label.clone()),
                identity: game.identity.clone(),
                release_identity: None,
                source: source.clone(),
                supports_runner_selection: false,
                play_stats: stats_for(&game.id)?,
                system: None,
                system_id: None,
                cover_asset_id: None,
                media: None,
            });
        }
        let mut failures = Vec::new();
        if let Some(dynamic) = &self.dynamic {
            let dynamic = dynamic.load(self.owner_public_key().as_deref())?;
            dynamic.validate_static_games(config)?;
            let mut art = match art {
                CatalogArt::With => self.stored_art(),
                CatalogArt::Without => Default::default(),
            };
            failures.extend(
                dynamic
                    .failures
                    .iter()
                    .map(|failure| crate::CatalogHostFailure {
                        host: config.label.clone(),
                        code: failure.code.clone(),
                        message: failure.message.clone(),
                        all_peers: false,
                    }),
            );
            for game in &dynamic.games {
                // ADR 0094: the same facts this device's own surface shows.
                games.push(Game {
                    id: game.id.clone(),
                    title: game.title.clone(),
                    host: Some(config.label.clone()),
                    identity: game.identity.clone(),
                    release_identity: game.release_identity.clone(),
                    source: source.clone(),
                    supports_runner_selection: true,
                    play_stats: stats_for(&game.id)?,
                    system: Some(game.system.clone()),
                    system_id: game.system_id.clone(),
                    cover_asset_id: art.covers.remove(&game.id),
                    media: art.media.remove(&game.id),
                });
            }
        }
        Ok(CatalogSnapshot {
            games,
            failures: (!failures.is_empty()).then_some(failures),
        })
    }

    pub(crate) fn launch_person(&self) -> Result<String, RpcFailure> {
        self.owner_public_key().ok_or_else(|| {
            RpcFailure::new(
                "DeviceNeedsOwner",
                "This device needs an owner before starting a game.",
            )
        })
    }

    pub fn owner_public_key(&self) -> Option<String> {
        let identity = DeviceIdentity::load_or_create(&self.private_state_root).ok()?;
        match identity.state() {
            crate::identity::IdentityState::Owned {
                owner_public_key, ..
            } => Some(owner_public_key.clone()),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn claim_save_owner(&self) {
        use nostr::prelude::{EventBuilder, FinalizeEvent, Keys, Kind, SecretKey, Tag, Timestamp};
        let mut secret = [0u8; 32];
        secret[31] = 3;
        let keys = Keys::new(SecretKey::from_slice(&secret).unwrap());
        let mut identity = DeviceIdentity::load_or_create(&self.private_state_root).unwrap();
        let template = identity
            .owner_statement_template(crate::identity::OwnerStatementStatus::Owned, 100)
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&template).unwrap();
        let tags: Vec<Vec<String>> = serde_json::from_value(value["tags"].clone()).unwrap();
        let event = EventBuilder::new(Kind::Custom(crate::identity::OWNER_EVENT_KIND), "")
            .tags(tags.into_iter().map(|t| Tag::parse(t).unwrap()))
            .custom_created_at(Timestamp::from(100))
            .finalize(&keys)
            .unwrap();
        identity
            .apply_signed_owner_binding(&template, &keys.public_key().to_hex(), &event.as_json())
            .unwrap();
    }

    /// ADR 0017: give an installed library its discovery coordinator, on the
    /// same root, private state, publication lock and registry source the
    /// launch routes use. Its first scan runs on its own thread; nothing
    /// here waits for it. A host with no installed library gets none.
    pub(crate) fn with_library_discovery(mut self) -> Self {
        if self.library_discovery.is_none() {
            if let Ok(root) = self.route_root() {
                self.library_discovery = Some(
                    crate::discovery::DiscoveryLifecycleCoordinator::new_with_registry_source(
                        root,
                        &self.private_state_root,
                        self.route_write_lock.clone(),
                        crate::discovery::FolderSelectionGrantStore::default(),
                        self.settings_registry_source(),
                    ),
                );
            }
        }
        self
    }

    pub(crate) fn library_discovery(
        &self,
    ) -> Option<&crate::discovery::DiscoveryLifecycleCoordinator> {
        self.library_discovery.as_ref()
    }

    /// ADR 0102: give a launch's modifiers the game's install facts, when
    /// discovery confirms a Steam install of it (`ludusavi::game_locations`).
    /// A launch without modifiers, or a game without one, gets none.
    fn add_game_facts(
        &self,
        command: &mut [String],
        root: &std::path::Path,
        snapshot: &crate::config::ConfigSnapshot,
        registry: &crate::plugin::PluginRegistry,
        game_id: &str,
        owner: &str,
    ) -> Result<(), RpcFailure> {
        if !crate::launcher::plugin_launch::has_modifiers(command) {
            return Ok(());
        }
        let Some(discovery) = self.library_discovery() else {
            return Ok(());
        };
        let Ok(account) = crate::saves::account_root(root, owner) else {
            return Ok(());
        };
        let Some(game) = crate::ludusavi::game_locations(
            discovery.ludusavi(),
            snapshot,
            registry,
            &self.private_state_root,
            &account,
            game_id,
        ) else {
            return Ok(());
        };
        crate::launcher::plugin_launch::add_game_facts(
            command,
            crate::launcher::plugin_launch::game_facts(&game),
        )
        .map_err(dynamic_failure)
    }

    /// Reports this host's current readiness as a federation source. The
    /// host answers only for its own device key; a request naming another
    /// device fails so a brain can never attribute one host's readiness to
    /// another. The catalog answer is derived from the same configuration
    /// that `catalog_snapshot` uses. The stream-control answer is a bounded,
    /// non-mutating probe of the protected Stream certificate control.
    /// A busy certificate permit set reports disabled rather than waiting.
    pub async fn source_status(
        &self,
        requested_device_public_key: &str,
    ) -> Result<SourceStatus, RpcFailure> {
        match &self.device_public_key {
            Some(own) if own == requested_device_public_key => {}
            Some(_) => {
                return Err(RpcFailure::new(
                    "SourceDeviceMismatch",
                    "this host answers source status only for its own device key",
                ))
            }
            None => {
                return Err(RpcFailure::new(
                    "HostIdentityUnavailable",
                    "host device identity is unavailable",
                ))
            }
        }
        Ok(self.own_source_status().await)
    }

    async fn own_source_status(&self) -> SourceStatus {
        let catalog = match self.catalog_snapshot() {
            Ok(_) => SourceCatalogState::Available,
            Err(_) => SourceCatalogState::Unavailable,
        };
        let stream_control = match self.certificate_control_permit() {
            Ok(permit) => {
                let adapter = Arc::clone(&self.moonlight_certificate);
                let available = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    adapter.available()
                })
                .await
                .unwrap_or(false);
                if available {
                    SourceStreamControlState::Enabled
                } else {
                    SourceStreamControlState::Disabled
                }
            }
            Err(_) => SourceStreamControlState::Disabled,
        };
        SourceStatus {
            catalog,
            stream_control,
        }
    }

    pub(crate) async fn viewer_display_report(
        &self,
        peer: String,
        request: crate::live_display::SessionViewerDisplayRequest,
    ) -> Result<crate::live_display::SessionViewerDisplay, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            runtime.control()?.viewer_display_report(&peer, &request)
        })
        .await
        .map_err(host_worker_failure)?
    }

    /// A viewer asks for its own stream's encode size (#476 Route C). The
    /// stream is the one running in Sunshine for the client certificate that
    /// this holder provisioned for the caller, read from the caller's grant.
    pub(crate) async fn viewer_resize(
        &self,
        peer: String,
        request: crate::live_display::SessionViewerResizeRequest,
    ) -> Result<crate::live_display::ViewerResize, RpcFailure> {
        use crate::live_display::ViewerResize;
        let runtime = self.clone();
        let asked = peer.clone();
        let launch = request.expected_launch_id.clone();
        tokio::task::spawn_blocking(move || {
            runtime.control()?.viewer_resize_admission(&asked, &launch)
        })
        .await
        .map_err(host_worker_failure)??;
        let grant = crate::authorization::Authorization::stream_client_grant(
            &self.private_state_root,
            &peer,
        );
        let Ok(Some((host_uuid, client_certificate))) = grant else {
            return Ok(ViewerResize::Unavailable);
        };
        // Busy: the request never reaches Sunshine, so the encoder keeps its size.
        let Ok(permit) = self.certificate_control_permit() else {
            return Ok(ViewerResize::Refused);
        };
        let adapter = Arc::clone(&self.moonlight_certificate);
        let display = request.display;
        let answer = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            adapter.resize(&host_uuid, &client_certificate, &display)
        })
        .await
        .map_err(certificate_worker_failure)?;
        match answer {
            Ok(answer) => Ok(answer),
            // No answer read: Sunshine may still change the encoder. The viewer
            // must confirm its size, so this is no refusal.
            Err(failure) if !moonlight_certificate::proves_not_applied(&failure) => {
                eprintln!("korrid: stream resize unknown: {}", failure.code);
                Err(failure)
            }
            // The channel is absent or misconfigured, Sunshine does not know
            // the grant, or it refuses all control: nothing changed, and the
            // next request would fail the same way.
            Err(failure) => {
                eprintln!("korrid: stream resize unavailable: {}", failure.code);
                Ok(ViewerResize::Unavailable)
            }
        }
    }

    pub async fn prepare(
        &self,
        game_id: &str,
        person_public_key: Option<&str>,
        viewer_display: Option<crate::launcher::plugin_launch::PluginDisplay>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        self.prepare_for_launch(game_id, person_public_key, viewer_display, None)
            .await
    }

    /// Prepare with the values of this one launch (ADR 0066). The caller has
    /// already checked that an owner device sent them.
    pub async fn prepare_for_launch(
        &self,
        game_id: &str,
        person_public_key: Option<&str>,
        viewer_display: Option<crate::launcher::plugin_launch::PluginDisplay>,
        launch: Option<crate::launch_settings::LaunchOverride>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        let runtime = self.clone();
        let game_id = game_id.to_owned();
        let person_public_key = person_public_key.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            let outcome = runtime.prepare_blocking(
                &game_id,
                person_public_key.as_deref(),
                viewer_display,
                launch,
            );
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.prepare");
            outcome
        })
        .await
        .map_err(host_worker_failure)?
    }

    /// Game identity is a read-only boundary check, not a launch effect. Reject
    /// unknown ids before owner lookup or the executor can touch input seats.
    fn require_known_game(&self, game_id: &str) -> Result<(), RpcFailure> {
        let config = self.config.as_ref().map_err(config_failure)?;
        if config.games.iter().any(|game| game.id == game_id) {
            return Ok(());
        }
        if self.declared_in_library(game_id)? {
            Ok(())
        } else {
            Err(RpcFailure::new(
                "HostGameNotFound",
                format!("host game {game_id:?} is not configured"),
            ))
        }
    }

    /// A host.toml game must not also be a library game. Only the launched
    /// game is checked, so a collision blocks that game alone.
    fn require_static_game_undeclared(&self, game_id: &str) -> Result<(), RpcFailure> {
        if self.declared_in_library(game_id)? {
            return Err(dynamic_failure(format!(
                "game id {game_id:?} is declared by both host.toml and catalog/library.yaml"
            )));
        }
        Ok(())
    }

    fn declared_in_library(&self, game_id: &str) -> Result<bool, RpcFailure> {
        Ok(match &self.dynamic {
            Some(DynamicHostSource::Installed(root)) => {
                crate::config::settings::runner_choice_snapshot(root)
                    .map_err(crate::game_routes::settings_failure)?
                    .0
                    .library
                    .contains_key(game_id)
            }
            #[cfg(test)]
            Some(DynamicHostSource::Selected(root, _)) => {
                crate::config::settings::runner_choice_snapshot(root)
                    .map_err(crate::game_routes::settings_failure)?
                    .0
                    .library
                    .contains_key(game_id)
            }
            #[cfg(test)]
            Some(DynamicHostSource::Fixed(runtime)) => runtime.declared_ids.contains(game_id),
            None => false,
        })
    }

    /// ADR 0015: a host.toml game runs under bubblewrap like every launch,
    /// and is refused when bubblewrap is not available. It has no runner,
    /// system or library entry, so only the device's own
    /// `@korri:sandbox` `enabled` can turn it off.
    fn host_game_command(&self, command: &[String]) -> Result<Vec<String>, RpcFailure> {
        let setting = match self.route_root() {
            Ok(root) => crate::config::settings::runner_choice_snapshot(root)
                .map_err(crate::game_routes::settings_failure)?
                .0
                .host
                .as_ref()
                .and_then(|d| d.place.modifiers.get(crate::launcher::bubblewrap::SANDBOX))
                .and_then(|switch| switch.enabled),
            Err(_) => None,
        };
        if !crate::launcher::bubblewrap::wraps(None, setting) {
            return Ok(command.to_vec());
        }
        crate::launcher::bubblewrap::korrid()
            .and_then(|korrid| crate::launcher::bubblewrap::wrap_command(command, &korrid))
            .map_err(|reason| RpcFailure::new("HostLaunchFailed", reason))
    }

    /// Every fresh launch obtains its command through this owner gate. The
    /// executor receives the Result and ignores a refusal only when resuming
    /// the exact existing session. Viewer-dependent composition runs under its
    /// transition lock because it can change the native output mode.
    fn prepare_launch_command(
        &self,
        game_id: &str,
        runner_id: Option<&str>,
        launch_override: Option<crate::launch_settings::LaunchOverride>,
        viewer_display: Option<crate::launcher::plugin_launch::PluginDisplay>,
    ) -> Result<HostLaunchCommand, RpcFailure> {
        use crate::launch_timeline::{measure, LaunchStage};
        let catalog_started = std::time::Instant::now();
        let owner = self.launch_person()?;
        let config = self.config.as_ref().map_err(config_failure)?;
        let launcher = self.launcher.as_ref().expect("valid host config");
        if config.games.iter().any(|game| game.id == game_id) {
            let collision = self.require_static_game_undeclared(game_id);
            crate::launch_timeline::record(
                game_id,
                LaunchStage::Catalog,
                catalog_started.elapsed(),
            );
            collision?;
            if runner_id.is_some() || launch_override.is_some() {
                return Err(dynamic_failure(
                    "host command games do not accept installed runner choices or overrides",
                ));
            }
            return Ok(HostLaunchCommand {
                steps: None,
                hooks: None,
                command: self.host_game_command(launcher.command(game_id)?)?,
                runner_id: None,
                limits: None,
                warnings: Vec::new(),
            });
        }
        if self.dynamic.is_none() {
            return Ok(HostLaunchCommand {
                steps: None,
                hooks: None,
                command: self.host_game_command(launcher.command(game_id)?)?,
                runner_id: None,
                limits: None,
                warnings: Vec::new(),
            });
        }
        let root = self.route_root()?;
        // Only the launched game's route: another game's missing runner or
        // content never refuses this launch.
        let resolved_route = (|| {
            let registry = self.route_registry()?;
            let (snapshot, _) = crate::config::settings::runner_choice_snapshot(root)
                .map_err(crate::game_routes::settings_failure)?;
            let route = crate::config::resolver::resolve_linux_route(
                root, &snapshot, &registry, game_id, runner_id,
            )
            .map_err(|error| crate::route_diagnostic_failure(&error))?;
            crate::acquisition::require_ready(root, &registry, &route)?;
            Ok::<_, RpcFailure>((registry, snapshot, route))
        })();
        crate::launch_timeline::record(game_id, LaunchStage::Catalog, catalog_started.elapsed());
        let (registry, snapshot, route) = resolved_route?;
        let launch_governor = launch_override
            .as_ref()
            .and_then(|launch| launch.cpu.as_ref())
            .and_then(|cpu| cpu.governor.clone());
        let resolved = measure(game_id, LaunchStage::Settings, || {
            let limit_facts = crate::launch_settings::helper::Client::default()
                .describe()
                .ok();
            crate::launch_settings::resolve_launch(
                &snapshot,
                &route,
                launch_override.as_ref(),
                limit_facts.as_ref(),
            )
            .map_err(crate::game_routes::settings_failure)
        })?;
        let launch = measure(game_id, LaunchStage::PluginLaunch, || {
            let mut launch = linux_plugin::launch_route_on(
                root,
                &snapshot,
                &registry,
                &route,
                launch_override,
                compositor_focus::launch_display(),
                viewer_display,
                &owner,
                Some(
                    launcher
                        .control()
                        .placement_displays()
                        .map_err(dynamic_failure)?,
                ),
            )
            .map_err(crate::game_routes::launch_failure)?;
            self.netplay_launch_input(&mut launch.command, None)?;
            self.add_game_facts(
                &mut launch.command,
                root,
                &snapshot,
                &registry,
                game_id,
                &owner,
            )?;
            Ok::<_, RpcFailure>(launch)
        })?;
        let build = registry
            .installed_package(&route.runner_id)
            .map_err(|error| dynamic_failure(error.to_string()))?
            .package
            .display()
            .to_string();
        let mut warnings = launch.warnings;
        // As with the limits: a governor the helper cannot take is a warning.
        let governor = crate::launch_settings::session::SessionGovernor::for_launch(
            root,
            &crate::launch_settings::helper::Client::default(),
            launch_governor.as_deref(),
        )
        .unwrap_or_else(|message| {
            warnings.push(crate::launcher::typed_settings::LaunchWarning {
                setting: "launch-settings".into(),
                runner_id: route.runner_id.clone(),
                build: build.clone(),
                message: format!("The CPU governor for this launch was not applied: {message}"),
            });
            None
        });
        let limits = crate::launch_settings::session::SessionLimits {
            cpu: crate::launch_settings::LaunchPercentRange {
                min: resolved.limits.cpu.min.value,
                max: resolved.limits.cpu.max.value,
            },
            gpu: crate::launch_settings::LaunchPercentRange {
                min: resolved.limits.gpu.min.value,
                max: resolved.limits.gpu.max.value,
            },
            governor,
            runner_id: route.runner_id.clone(),
            build,
        };
        let hooks = if resolved.hooks.before.is_empty() && resolved.hooks.after.is_empty() {
            None
        } else {
            let environment_changes = linux_plugin::resolved_plan_environment_changes(
                &launch.command,
            )
            .map_err(|reason| {
                RpcFailure::new(
                    "HookFailed",
                    format!("HookFailed {{ phase: before, step: 0, reason: {reason} }}"),
                )
            })?;
            Some(hooks::LaunchHooks {
                resolved: resolved.hooks,
                environment_changes,
                context: hooks::Context {
                    release_id: Some(route.release_id.clone()),
                    system_id: Some(route.system_id.clone()),
                    runner_id: Some(route.runner_id.clone()),
                    profile_id: snapshot
                        .library
                        .get(game_id)
                        .and_then(|game| game.profile.as_ref())
                        .map(|profile| profile.0.clone()),
                },
            })
        };
        Ok(HostLaunchCommand {
            steps: registry
                .native_runner(&route.runner_id)
                .map_err(|error| dynamic_failure(error.to_string()))?
                .steps
                .clone(),
            hooks,
            limits: Some(limits),
            command: launch.command,
            runner_id: Some(route.runner_id),
            warnings,
        })
    }

    fn prepare_blocking(
        &self,
        game_id: &str,
        person_public_key: Option<&str>,
        viewer_display: Option<crate::launcher::plugin_launch::PluginDisplay>,
        launch: Option<crate::launch_settings::LaunchOverride>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        timed_start(game_id, || {
            launch_timeline::measure(game_id, launch_timeline::LaunchStage::Catalog, || {
                self.require_known_game(game_id)
            })?;
            let launcher = self.launcher.as_ref().ok_or_else(|| {
                config_failure(self.config.as_ref().expect_err("invalid host config"))
            })?;
            // Admission precedes all composition. Resumes and conflicts must
            // neither read a stale runner selection nor create credentials.
            launch_timeline::measure(game_id, launch_timeline::LaunchStage::UnitStart, || {
                launcher.prepare_composed(game_id, person_public_key, || {
                    self.prepare_launch_command(game_id, None, launch.clone(), viewer_display)
                })
            })
        })
    }

    pub(crate) fn route_root(&self) -> Result<&Path, RpcFailure> {
        match &self.dynamic {
            Some(DynamicHostSource::Installed(root)) => Ok(root),
            #[cfg(test)]
            Some(DynamicHostSource::Selected(root, _)) => Ok(root),
            _ => Err(dynamic_failure("installed game library is unavailable")),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_retroarch_control_port(mut self, port: u16) -> Self {
        self.retroarch_control = Arc::new(NetworkRetroarchControl::new(port));
        self
    }

    #[cfg(test)]
    pub(crate) fn with_route_registry(
        mut self,
        root: PathBuf,
        registry: crate::plugin::PluginRegistry,
    ) -> Self {
        self.dynamic = Some(DynamicHostSource::Selected(root, Arc::new(registry)));
        self
    }

    pub(crate) fn route_registry(&self) -> Result<crate::plugin::PluginRegistry, RpcFailure> {
        #[cfg(test)]
        if let Some(DynamicHostSource::Selected(_, registry)) = &self.dynamic {
            return Ok((**registry).clone());
        }
        plugin_policy::installed_registry().map_err(|error| dynamic_failure(error.to_string()))
    }

    /// ADR 0101: the manifest's locations for one library game, in the
    /// launching person's Steam engine folder. A read: it fetches nothing.
    pub(crate) async fn ludusavi_locations(
        &self,
        store: crate::ludusavi::ManifestStore,
        game_id: String,
    ) -> Result<crate::ludusavi::LudusaviLocations, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let root = runtime.route_root()?;
            let account_root = crate::saves::account_root(root, &runtime.launch_person()?)
                .map_err(|message| RpcFailure::new("DeviceNeedsOwner", message))?;
            let index = store.index()?;
            let registry = runtime.route_registry()?;
            let state = ConfigSnapshotCoordinator::new(root).reload();
            if let Some(diagnostic) = &state.diagnostic {
                return Err(crate::snapshot_diagnostic_failure(diagnostic));
            }
            crate::ludusavi::locations(
                &index,
                &state.snapshot,
                &registry,
                &runtime.private_state_root,
                &account_root,
                &game_id,
            )
        })
        .await
        .map_err(host_worker_failure)?
    }

    /// This device's stored art by playable id, as `app.local-games.list`
    /// reads it (`launcher::stored_art`). Both lists name a game by its
    /// route's playable id. A library that cannot be read gives no art; the
    /// catalog then lists its games without it.
    fn stored_art(&self) -> crate::launcher::StoredArt {
        let (Ok(root), Ok(registry)) = (self.route_root(), self.route_registry()) else {
            return Default::default();
        };
        crate::launcher::stored_art(root, &self.private_state_root, &registry)
    }

    pub(crate) async fn local_games(&self) -> Result<crate::LocalGames, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let root = runtime.route_root()?;
            let registry = runtime.route_registry()?;
            let state = ConfigSnapshotCoordinator::new(root).reload();
            let catalog = crate::launcher::local_games_with_cover_assets(
                root,
                Some(&runtime.private_state_root),
                &state,
                &registry,
            );
            let mut failures = Vec::new();
            if let Some(diagnostic) = &state.diagnostic {
                failures.push(crate::snapshot_diagnostic_failure(diagnostic));
            }
            failures.extend(
                catalog
                    .diagnostics
                    .iter()
                    .map(crate::route_diagnostic_failure),
            );
            Ok(crate::LocalGames {
                unrouted: crate::unrouted(&catalog.diagnostics),
                games: catalog.games,
                failures: (!failures.is_empty()).then_some(failures),
            })
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub async fn game_routes(
        &self,
        game_id: String,
    ) -> Result<crate::game_routes::GameRoutes, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let registry = runtime.route_registry()?;
            crate::game_routes::list(
                runtime.route_root()?,
                &registry,
                &game_id,
                runtime.owner_public_key().as_deref(),
            )
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) fn settings_registry_source(&self) -> plugin_policy::RegistrySource {
        #[cfg(test)]
        if let Some(DynamicHostSource::Selected(_, registry)) = &self.dynamic {
            return plugin_policy::RegistrySource::Selected(Arc::clone(registry));
        }
        plugin_policy::RegistrySource::Installed
    }

    pub async fn settings_snapshot(&self) -> Result<crate::SettingsSnapshot, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let readable = crate::config::settings::read_with_registry_source(
                runtime.route_root()?,
                &runtime.settings_registry_source(),
            )
            .map_err(crate::settings_failure)?;
            crate::settings_snapshot(readable, &runtime.private_state_root)
                .map_err(crate::settings_failure)
        })
        .await
        .map_err(host_worker_failure)?
    }

    /// The name uses the same revision-checked writer as brain mode. Player
    /// count retains its stronger idle-session transaction below.
    pub async fn update_settings(
        &self,
        request: crate::SettingsUpdateRequest,
    ) -> Result<crate::SettingsSnapshot, RpcFailure> {
        if request.setting_id != crate::config::settings::DEVICE_NAME_SETTING_ID {
            return self.update_player_count(request).await;
        }
        let change = crate::config::settings::parse_change(&request.setting_id, request.value)
            .map_err(crate::settings_failure)?;
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let readable = crate::config::settings::update_with_registry_source(
                runtime.route_root()?,
                &runtime.private_state_root,
                &runtime.route_write_lock,
                &request.expected_revision,
                change,
                &runtime.settings_registry_source(),
            )
            .map_err(crate::settings_failure)?;
            crate::settings_snapshot(readable, &runtime.private_state_root)
                .map_err(crate::settings_failure)
        })
        .await
        .map_err(host_worker_failure)?
    }

    /// Commit runtime and file under the same idle transition lock. An
    /// uncertain acknowledgement or failed compensation fences new launches.
    pub async fn update_player_count(
        &self,
        request: crate::SettingsUpdateRequest,
    ) -> Result<crate::SettingsSnapshot, RpcFailure> {
        if request.setting_id != crate::config::settings::PLAYER_COUNT_SETTING_ID {
            return Err(RpcFailure::new(
                "OperationUnsupported",
                "host settings writes support only host.preferences.playerCount",
            ));
        }
        let change = crate::config::settings::parse_change(&request.setting_id, request.value)
            .map_err(crate::settings_failure)?;
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let control = runtime.control()?;
            control.with_idle_session(|| {
                use crate::config::settings;
                let root = runtime.route_root()?;
                let registry = runtime.settings_registry_source();
                let before = settings::read_with_registry_source(root, &registry)
                    .map_err(crate::settings_failure)?;
                if before.revision != request.expected_revision {
                    return Err(crate::settings_failure(settings::SettingsError::Conflict));
                }
                let settings::SettingChange::PlayerCount(count) = &change else {
                    unreachable!("validated player count")
                };
                let count = count.get();
                if let Err(message) = control.apply_input_count(count) {
                    if control.apply_input_count(before.player_count).is_err() {
                        control.fence_input();
                    }
                    return Err(RpcFailure::new("InputSeatUnavailable", message));
                }
                let written = settings::update_with_registry_source(
                    root,
                    &runtime.private_state_root,
                    &runtime.route_write_lock,
                    &request.expected_revision,
                    change,
                    &registry,
                );
                match written {
                    Ok(readable) => {
                        let current = settings::read_with_registry_source(root, &registry);
                        if readable.player_count != count
                            || !current.as_ref().is_ok_and(|current| {
                                current.revision == readable.revision
                                    && current.player_count == count
                            })
                        {
                            control.fence_input();
                            return Err(RpcFailure::new(
                                "InputSeatUnavailable",
                                "settings changed during pool application; launches are fenced",
                            ));
                        }
                        crate::settings_snapshot(readable, &runtime.private_state_root)
                            .map_err(crate::settings_failure)
                    }
                    Err(error) => {
                        // Only compensate the runtime when the file is still
                        // exactly the pre-transaction revision. Do not overwrite
                        // an outside writer or guess after a partial file error.
                        let unchanged = settings::read_with_registry_source(root, &registry)
                            .is_ok_and(|current| current.revision == before.revision);
                        if !unchanged || control.apply_input_count(before.player_count).is_err() {
                            control.fence_input();
                        }
                        Err(crate::settings_failure(error))
                    }
                }
            })
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub async fn launch_settings_snapshot(
        &self,
        request: crate::launch_settings::LaunchSettingsSnapshotRequest,
    ) -> Result<crate::launch_settings::LaunchSnapshot, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let registry = if request.game_id.is_some() {
                match runtime.route_registry() {
                    Ok(registry) => Some(registry),
                    Err(error) => {
                        let mut snapshot = crate::launch_settings::resolution::snapshot_for_person(
                            runtime.route_root()?,
                            None,
                            request.game_id.as_deref(),
                            &crate::launch_settings::helper::Client::default(),
                            runtime.owner_public_key().as_deref(),
                        )
                        .map_err(crate::game_routes::settings_failure)?;
                        snapshot.route_layers =
                            crate::launch_settings::LaunchSettingsRouteLayers::Unavailable(
                                error.message,
                            );
                        return Ok(snapshot);
                    }
                }
            } else {
                // The Device page shows the settings of installed runners,
                // modifiers and services too (ADR 0037, 0038). Without a game
                // there is no route to fail: if the registry or a plugin's
                // settings cannot be read, the page keeps its device values
                // and only leaves those plugin groups out.
                if let Ok(registry) = runtime.route_registry() {
                    if let Ok(snapshot) = crate::launch_settings::resolution::snapshot_for_person(
                        runtime.route_root()?,
                        Some(&registry),
                        None,
                        &crate::launch_settings::helper::Client::default(),
                        runtime.owner_public_key().as_deref(),
                    ) {
                        return Ok(snapshot);
                    }
                }
                None
            };
            crate::launch_settings::resolution::snapshot_for_person(
                runtime.route_root()?,
                registry.as_ref(),
                request.game_id.as_deref(),
                &crate::launch_settings::helper::Client::default(),
                runtime.owner_public_key().as_deref(),
            )
            .map_err(crate::game_routes::settings_failure)
        })
        .await
        .map_err(host_worker_failure)?
    }
    pub async fn launch_settings_set(
        &self,
        request: crate::launch_settings::LaunchSetRequest,
    ) -> Result<crate::config::settings::RunnerChoiceRevisions, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let registry = crate::launch_settings::requires_registry(&request)
                .then(|| runtime.route_registry())
                .transpose()?;
            let revisions = crate::launch_settings::set_with_registry(
                runtime.route_root()?,
                &runtime.private_state_root,
                &runtime.route_write_lock,
                &request,
                &crate::launch_settings::helper::Client::default(),
                registry.as_ref(),
            )
            .map_err(crate::game_routes::settings_failure)?;
            #[cfg(test)]
            if let Some(after_write) = &runtime.after_launch_settings_write {
                after_write();
            }
            Ok(revisions)
        })
        .await
        .map_err(host_worker_failure)?
    }
    pub async fn launch_profile_save(
        &self,
        request: crate::launch_settings::LaunchProfileSaveRequest,
    ) -> Result<crate::config::settings::RunnerChoiceRevisions, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            crate::launch_settings::save_profile(
                runtime.route_root()?,
                &runtime.private_state_root,
                &runtime.route_write_lock,
                &request,
            )
            .map_err(crate::game_routes::settings_failure)
        })
        .await
        .map_err(host_worker_failure)?
    }
    pub async fn launch_profile_remove(
        &self,
        request: crate::launch_settings::LaunchProfileRemoveRequest,
    ) -> Result<crate::config::settings::RunnerChoiceRevisions, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            crate::launch_settings::remove_profile(
                runtime.route_root()?,
                &runtime.private_state_root,
                &runtime.route_write_lock,
                &request,
            )
            .map_err(crate::game_routes::settings_failure)
        })
        .await
        .map_err(host_worker_failure)?
    }
    pub async fn launch_profile_select(
        &self,
        request: crate::launch_settings::LaunchProfileSelectRequest,
    ) -> Result<crate::config::settings::RunnerChoiceRevisions, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            crate::launch_settings::select_profile(
                runtime.route_root()?,
                &runtime.private_state_root,
                &runtime.route_write_lock,
                &request,
            )
            .map_err(crate::game_routes::settings_failure)
        })
        .await
        .map_err(host_worker_failure)?
    }
    pub(crate) fn reserve_launch(
        &self,
        game_id: &str,
        caller: &str,
        person: Option<&str>,
    ) -> Result<SessionPrepared, RpcFailure> {
        self.control()?;
        Ok(self.launch_reservations.reserve(game_id, caller, person))
    }

    pub(crate) fn pending_launches(
        &self,
        caller: &str,
        person: Option<&str>,
    ) -> Option<Vec<crate::PendingLaunch>> {
        let pending = self.launch_reservations.snapshot(caller, person);
        (!pending.is_empty()).then_some(pending)
    }

    pub(crate) async fn start_launch(
        &self,
        request: crate::SessionStartRequest,
        caller: &str,
        person: Option<&str>,
        admission: crate::stream_play::admission::LocalLaunchAdmission,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        // Claim the exact caller-bound token before any route work. Cancel only
        // touches the small reservation mutex, never the plugin preparation.
        let reservation = self.launch_reservations.start(
            &request.game_id,
            &request.expected_launch_id,
            caller,
            person,
        )?;
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let outcome = runtime.start_reserved_blocking(&request, &reservation, admission);
            if let Some(committed) = runtime.launch_reservations.finish(&reservation) {
                if !committed {
                    return Err(launch_reservation::cancelled());
                }
                // Effects may have won the commit gate. End only this launch,
                // never an active-game match or a replacement. StopPending is
                // observed by the existing backend watcher.
                match runtime.control()?.stop(&request.expected_launch_id) {
                    HostSessionStop::RecoveryBlocked => {
                        return Err(crate::RpcFailure::new(
                            "HostRecoveryBlocked",
                            "cancelled launch requires host recovery",
                        ))
                    }
                    _ => return Err(launch_reservation::cancelled()),
                }
            }
            outcome
        })
        .await
        .map_err(host_worker_failure)?
    }

    #[cfg(test)]
    pub(crate) fn with_reserved_route_probe(mut self, probe: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.before_reserved_route = Some(probe);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_reserved_start_probe(mut self, probe: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.after_reserved_start = Some(probe);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_session_rpc_probe(mut self, probe: SessionRpcProbe) -> Self {
        self.after_session_rpc = Some(probe);
        self
    }

    #[cfg(test)]
    fn session_rpc_probe(&self, method: &str) {
        if let Some(probe) = &self.after_session_rpc {
            probe(method);
        }
    }

    fn start_reserved_blocking(
        &self,
        request: &crate::SessionStartRequest,
        reservation: &launch_reservation::LaunchReservation,
        admission: crate::stream_play::admission::LocalLaunchAdmission,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        #[cfg(test)]
        if let Some(probe) = &self.before_reserved_route {
            probe();
        }
        timed_start(&request.game_id, || {
            self.start_reserved_command(request, reservation, admission)
        })
    }

    fn start_reserved_command(
        &self,
        request: &crate::SessionStartRequest,
        reservation: &launch_reservation::LaunchReservation,
        admission: crate::stream_play::admission::LocalLaunchAdmission,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        let game_id = request.game_id.as_str();
        launch_timeline::measure(game_id, launch_timeline::LaunchStage::Catalog, || {
            self.require_known_game(game_id)
        })?;
        let launcher = self.launcher.as_ref().ok_or_else(|| {
            config_failure(self.config.as_ref().expect_err("invalid host config"))
        })?;
        let launch = self.prepare_launch_command(
            game_id,
            request.runner_id.as_deref(),
            request.launch.clone(),
            None,
        );
        let runner_id = launch
            .as_ref()
            .ok()
            .and_then(|launch| launch.runner_id.as_deref());
        let command = launch
            .as_ref()
            .map(|launch| launch.command.as_slice())
            .map_err(Clone::clone);
        if reservation.is_cancelled() {
            return Err(launch_reservation::cancelled());
        }
        let selection = admission.enter()?;
        let mut prepared =
            launch_timeline::measure(game_id, launch_timeline::LaunchStage::UnitStart, || {
                launcher.prepare_reserved(
                    reservation,
                    runner_id,
                    command,
                    launch
                        .as_ref()
                        .ok()
                        .map(prepare::LaunchOptions::from)
                        .unwrap_or_default(),
                )
            })?;
        let session = prepared.session;
        let mut warnings = launch?.warnings;
        warnings.append(&mut prepared.warnings);
        // Admission ends with native preparation, not with its acknowledgement.
        // Native state now fences another selection. A late reply must not
        // block a replacement after this exact launch has ended. The worker
        // owns the guard so cancelling the RPC cannot release it mid-prepare.
        drop(selection);
        // Delay only after the session transition releases its lock, allowing
        // native control to accept a newer Home before the start reply.
        #[cfg(test)]
        if let Some(probe) = &self.after_reserved_start {
            probe();
        }
        Ok(crate::game_routes::SelectedGameLaunch { session, warnings })
    }

    pub(crate) async fn cancel_launch(
        &self,
        launch_id: &str,
        caller: &str,
        person: Option<&str>,
    ) -> Result<HostSessionStop, RpcFailure> {
        match self.launch_reservations.cancel(launch_id, caller, person)? {
            Some(false) => Ok(HostSessionStop::Completed {
                launch_id: launch_id.into(),
            }),
            Some(true) => Ok(HostSessionStop::AlreadyStopping {
                launch_id: launch_id.into(),
            }),
            None => self.session_stop(launch_id).await,
        }
    }

    pub async fn prepare_selected(
        &self,
        request: crate::game_routes::SelectedGameLaunchRequest,
        person_public_key: Option<&str>,
    ) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
        let runtime = self.clone();
        let person_public_key = person_public_key.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            let game_id = request.game_id.as_str();
            timed_start(game_id, || {
                launch_timeline::measure(game_id, launch_timeline::LaunchStage::Catalog, || {
                    runtime.require_known_game(game_id)
                })?;
                let launch = runtime.prepare_launch_command(
                    game_id,
                    Some(&request.runner_id),
                    request.launch.clone(),
                    None,
                );
                let launcher = runtime.launcher.as_ref().ok_or_else(|| {
                    config_failure(runtime.config.as_ref().expect_err("invalid host config"))
                })?;
                let mut prepared = launch_timeline::measure(
                    game_id,
                    launch_timeline::LaunchStage::UnitStart,
                    || {
                        launcher.prepare_fresh_route(
                            game_id,
                            &request.runner_id,
                            person_public_key.as_deref(),
                            launch
                                .as_ref()
                                .map(|launch| launch.command.as_slice())
                                .map_err(Clone::clone),
                            launch
                                .as_ref()
                                .ok()
                                .map(prepare::LaunchOptions::from)
                                .unwrap_or_default(),
                        )
                    },
                )?;
                let mut warnings = launch?.warnings;
                warnings.append(&mut prepared.warnings);
                Ok(crate::game_routes::SelectedGameLaunch {
                    session: prepared.session,
                    warnings,
                })
            })
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) async fn swap_displays(&self) -> Result<(), String> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            runtime.control().map_err(|e| e.message)?.swap_displays()
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub(crate) async fn toggle_companion_power(&self) -> Result<(), String> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            runtime
                .control()
                .map_err(|e| e.message)?
                .toggle_companion_power()
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub(crate) async fn idle_displays(&self) -> Result<(), String> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            runtime.control().map_err(|e| e.message)?.idle_displays()
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// The input-seat link was lost; only a korrid restart reconnects it.
    pub(crate) fn input_coordination_lost(&self) -> bool {
        self.input_coordinator
            .as_ref()
            .is_some_and(|coordinator| coordinator.is_fenced())
    }

    pub(crate) async fn wake_displays(&self) -> Result<(), String> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            runtime.control().map_err(|e| e.message)?.wake_displays()
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub(crate) async fn surface_displays(
        &self,
        request: display_placement::SurfaceDisplaysRequest,
    ) -> Result<display_placement::SurfacePlaced, String> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            runtime
                .control()
                .map_err(|e| e.message)?
                .surface_displays(request)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    fn control(&self) -> Result<&HostSessionControl, RpcFailure> {
        self.launcher
            .as_ref()
            .map(HostLauncher::control)
            .ok_or_else(|| config_failure(self.config.as_ref().expect_err("invalid host config")))
    }

    pub(crate) fn has_pending_launch(&self) -> bool {
        self.launch_reservations.any_pending()
    }

    pub(crate) fn last_input_activity(&self) -> Option<std::time::Instant> {
        self.native_activity
            .as_ref()
            .map(|source| source.last_activity())
    }

    pub async fn session_status(&self) -> Result<HostSessionStatus, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || Ok(runtime.control()?.status()))
            .await
            .map_err(host_worker_failure)?
    }

    pub(crate) async fn session_control_status(&self) -> Result<HostSessionStatus, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let control = runtime.control()?;
            let status = control.control_status();
            if matches!(status, HostSessionStatus::RecoveryBlocked) {
                return Err(control.recovery_failure());
            }
            if let HostSessionStatus::Completed { launch_id }
            | HostSessionStatus::Failed { launch_id, .. } = &status
            {
                runtime.launch_reservations.retire_completed(launch_id);
            }
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.status");
            Ok(status)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub async fn session_status_with_recovered_overlay_intent(
        &self,
    ) -> Result<
        (
            HostSessionStatus,
            Option<crate::FocusOwnership>,
            Option<String>,
        ),
        RpcFailure,
    > {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let outcome = runtime.control()?.status_with_recovered_overlay_intent();
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.status");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) async fn observe_session_status<T: Send + 'static>(
        &self,
        has_owned_pending: bool,
        observe: impl FnOnce(
                HostSessionStatus,
                Option<crate::FocusOwnership>,
                Option<crate::InitialHandoff>,
                Option<String>,
            ) -> T
            + Send
            + 'static,
    ) -> Result<T, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let control = runtime.control()?;
            let observe = |status, ownership, handoff, recovered| {
                if let HostSessionStatus::Completed { launch_id }
                | HostSessionStatus::Failed { launch_id, .. } = &status
                {
                    runtime.launch_reservations.retire_completed(launch_id);
                }
                observe(status, ownership, handoff, recovered)
            };
            let outcome = if has_owned_pending {
                control.try_observe_status_with_recovered_overlay_intent(
                    PENDING_STATUS_LOCK_WAIT,
                    observe,
                )
            } else {
                // Ordinary overlay/native/peer observations retain their
                // blocking semantics; only owned startup needs a short bound.
                Some(control.observe_status_with_recovered_overlay_intent(observe))
            }
            .ok_or_else(|| {
                RpcFailure::new(
                    "HostSessionBusy",
                    "native session observation is busy; live state is unknown",
                )
            })?;
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.status");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) fn session_changes(&self) -> Option<tokio::sync::watch::Receiver<()>> {
        self.control().ok().map(|control| control.session_changes())
    }

    /// Observe session completion and input focus even without a shell freezer.
    pub fn spawn_shell_watch(&self) {
        if let Ok(control) = self.control() {
            control.spawn_first_frame_watch();
        }
        if let Some(watch) = self.shell_watch(SHELL_WATCH_INTERVAL) {
            tokio::spawn(watch);
        }
    }

    /// A frozen shell cannot poll, and a game can end without any caller.
    /// Observe focus as well as liveness, including a delayed first window
    /// while the shell is still running. The first pass
    /// runs at once, which releases a shell left frozen by an earlier run.
    fn shell_watch(
        &self,
        interval: std::time::Duration,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        self.launcher.as_ref()?;
        let runtime = self.clone();
        Some(async move {
            let mut ticks = tokio::time::interval(interval);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticks.tick().await;
                let observed = runtime.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Ok(control) = observed.control() {
                        control.watcher_status();
                    }
                })
                .await;
            }
        })
    }

    /// Feed a controlled compositor event into the same local boundary as IPC.
    #[cfg(test)]
    pub(crate) fn observe_window_new(&self, node: i64, pid: i32) {
        let event =
            serde_json::json!({"change":"new","container":{"id":node,"pid":pid}}).to_string();
        self.control()
            .expect("host control")
            .observe_first_frame(Some(&event), std::time::Instant::now());
    }

    #[cfg(test)]
    pub(crate) fn with_compositor(mut self, compositor: Arc<dyn CompositorControl>) -> Self {
        self.launcher = self
            .launcher
            .map(|launcher| launcher.with_compositor(compositor));
        self
    }

    #[cfg(test)]
    pub(crate) fn with_shell_unit(mut self, shell: Arc<dyn systemd_unit::ShellUnit>) -> Self {
        self.launcher = self.launcher.map(|launcher| launcher.with_shell(shell));
        self
    }

    pub async fn session_stop(
        &self,
        expected_launch_id: &str,
    ) -> Result<HostSessionStop, RpcFailure> {
        let runtime = self.clone();
        let expected_launch_id = expected_launch_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let outcome = runtime.control()?.stop(&expected_launch_id);
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.end");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) async fn end_local_session(&self) -> Result<HostSessionStop, RpcFailure> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || runtime.control()?.end_local_session())
            .await
            .map_err(host_worker_failure)?
    }

    pub(crate) async fn observe_session_stop<T: Send + 'static>(
        &self,
        expected_launch_id: &str,
        observe: impl FnOnce(HostSessionStop) -> T + Send + 'static,
    ) -> Result<T, RpcFailure> {
        let runtime = self.clone();
        let expected_launch_id = expected_launch_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let outcome = runtime
                .control()?
                .observe_stop(&expected_launch_id, observe);
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.end");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub async fn session_freeze(
        &self,
        expected_launch_id: &str,
    ) -> Result<HostSessionFreezeChange, RpcFailure> {
        let runtime = self.clone();
        let expected_launch_id = expected_launch_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let outcome = runtime.control()?.freeze(&expected_launch_id);
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.leave");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) async fn observe_session_freeze<T: Send + 'static>(
        &self,
        expected_launch_id: &str,
        received_at: std::time::Instant,
        observe: impl FnOnce(HostSessionFreezeChange) -> T + Send + 'static,
    ) -> Result<T, RpcFailure> {
        let runtime = self.clone();
        let expected_launch_id = expected_launch_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let outcome =
                runtime
                    .control()?
                    .observe_freeze(&expected_launch_id, received_at, observe);
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.leave");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub async fn session_thaw(
        &self,
        expected_launch_id: &str,
    ) -> Result<HostSessionFreezeChange, RpcFailure> {
        let runtime = self.clone();
        let expected_launch_id = expected_launch_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let outcome = runtime.control()?.thaw(&expected_launch_id);
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.resume");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub(crate) async fn observe_session_thaw<T: Send + 'static>(
        &self,
        expected_launch_id: &str,
        observe: impl FnOnce(HostSessionFreezeChange) -> T + Send + 'static,
    ) -> Result<T, RpcFailure> {
        let runtime = self.clone();
        let expected_launch_id = expected_launch_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let outcome = runtime
                .control()?
                .observe_thaw(&expected_launch_id, observe);
            #[cfg(test)]
            runtime.session_rpc_probe("app.session.resume");
            Ok(outcome)
        })
        .await
        .map_err(host_worker_failure)?
    }

    pub async fn session_controls(
        &self,
        expected_launch_id: &str,
    ) -> Result<SessionControls, SessionControlFailure> {
        let (launch_id, game_id) =
            exact_live_session(self.session_status().await, expected_launch_id)?;
        let runtime = self.clone();
        let materialized = tokio::task::spawn_blocking(move || {
            runtime.materialize_plugin_controls(&launch_id, game_id.as_deref())
        })
        .await
        .map_err(|_| unavailable_controls("Gameplay control resolution failed."))??;
        exact_live_session(self.session_status().await, expected_launch_id)?;
        Ok(materialized)
    }

    pub async fn invoke_session_control(
        &self,
        request: SessionControlInvokeRequest,
    ) -> SessionControlInvokeOutcome {
        let controls = match self.session_controls(&request.launch_id).await {
            Ok(controls) => controls,
            Err(failure) => return SessionControlInvokeOutcome::Err(failure),
        };
        let Some(control) = controls
            .groups
            .iter()
            .flat_map(|group| group.controls.iter())
            .find(|control| control.id == request.control_id)
        else {
            return SessionControlInvokeOutcome::Err(SessionControlFailure {
                reason: SessionControlFailureReason::UnknownControl,
                message: "That gameplay control is not declared for this exact launch.".into(),
            });
        };
        if let Err(failure) =
            crate::validate_session_control_invocation(&controls.launch_id, &request, control)
        {
            return SessionControlInvokeOutcome::Err(failure);
        }
        let record = match self.plugin_control_record(&request.launch_id, &request.control_id) {
            Ok(record) => record,
            Err(failure) => return SessionControlInvokeOutcome::Err(failure),
        };
        let command = record.effect.retroarch_command();
        let focus_after = record.effect == SessionControlEffect::RetroarchOpenMenu;
        let wait_for_completion = record.effect == SessionControlEffect::RetroarchQuit;
        let runtime = self.clone();
        let launch_id = request.launch_id.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            let executor = Arc::clone(&runtime.retroarch_control);
            // Runner availability and command preflight happen while the exact
            // live session is still frozen. Only an executable declaration may
            // cross the one-way effect boundary and temporarily thaw it.
            let prepared = executor
                .prepare(command)
                .map_err(HostSessionEffectFailure::Unavailable)?;
            runtime
                .control()
                .map_err(|failure| HostSessionEffectFailure::Unavailable(failure.message))?
                .invoke_running_effect(&launch_id, focus_after, wait_for_completion, || {
                    executor.invoke(prepared)
                })
        })
        .await;
        match outcome {
            Ok(Ok(())) => SessionControlInvokeOutcome::Ok(SessionControlCompleted {
                launch_id: request.launch_id,
            }),
            Ok(Err(
                HostSessionEffectFailure::NoActive | HostSessionEffectFailure::StaleIdentity,
            )) => SessionControlInvokeOutcome::Err(stale_controls()),
            Ok(Err(HostSessionEffectFailure::Stopping)) => {
                SessionControlInvokeOutcome::Err(unavailable_controls("The game is stopping."))
            }
            Ok(Err(HostSessionEffectFailure::RecoveryBlocked)) => {
                SessionControlInvokeOutcome::Err(unavailable_controls(
                    "Gameplay control is blocked until session recovery is resolved.",
                ))
            }
            Ok(Err(HostSessionEffectFailure::FocusFailed(message)))
            | Ok(Err(HostSessionEffectFailure::Unavailable(message))) => {
                SessionControlInvokeOutcome::Err(unavailable_controls(&message))
            }
            Err(_) => SessionControlInvokeOutcome::Err(unavailable_controls(
                "Gameplay control execution failed.",
            )),
        }
    }

    fn plugin_control_record(
        &self,
        launch_id: &str,
        control_id: &str,
    ) -> Result<crate::plugin::SessionControlRecord, SessionControlFailure> {
        let runner_id = self
            .control()
            .map_err(|failure| unavailable_controls(&failure.message))?
            .active_runner_id(launch_id)
            .map_err(|message| unavailable_controls(&message))?
            .ok_or_else(stale_controls)?;
        self.route_registry()
            .map_err(|failure| unavailable_controls(&failure.message))?
            .session_controls()
            .values()
            .find(|record| {
                record.id == control_id
                    && record.owner.kind == SessionControlOwnerKind::Runner
                    && record.owner.id == runner_id
            })
            .cloned()
            .ok_or_else(|| SessionControlFailure {
                reason: SessionControlFailureReason::UnknownControl,
                message: "That gameplay control is not declared for this exact launch.".into(),
            })
    }

    fn materialize_plugin_controls(
        &self,
        launch_id: &str,
        game_id: Option<&str>,
    ) -> Result<SessionControls, SessionControlFailure> {
        let runner_id = self
            .control()
            .map_err(|failure| unavailable_controls(&failure.message))?
            .active_runner_id(launch_id)
            .map_err(|message| unavailable_controls(&message))?;
        let Some(runner_id) = runner_id else {
            return Ok(SessionControls {
                launch_id: launch_id.to_owned(),
                title: game_id.map(str::to_owned),
                groups: Vec::new(),
                retroarch_telemetry: None,
            });
        };
        let registry = self
            .route_registry()
            .map_err(|failure| unavailable_controls(&failure.message))?;
        let mut records = registry
            .session_controls()
            .values()
            .filter(|record| {
                record.owner.kind == SessionControlOwnerKind::Runner && record.owner.id == runner_id
            })
            .filter_map(|record| match record.interaction {
                SessionControlDeclarationInteraction::Command => Some(record.clone()),
                // Stateful forms need live executor values. Omit them instead
                // of inventing defaults or showing disabled controls.
                _ => None,
            })
            .collect::<Vec<_>>();
        records.sort_by(|left, right| {
            left.order
                .cmp(&right.order)
                .then_with(|| left.local_id.cmp(&right.local_id))
        });
        let mut groups: Vec<SessionControlGroup> = Vec::new();
        for record in records {
            let control = SessionControl {
                id: record.id,
                label: record.label,
                description: record.description,
                enabled: true,
                disabled_reason: None,
                destructive: record.destructive,
                dismiss_on_success: record.dismiss_on_success,
                interaction: SessionControlInteraction::Command,
            };
            if let Some(group) = groups.iter_mut().find(|group| group.id == record.plugin_id) {
                group.controls.push(control);
            } else {
                groups.push(SessionControlGroup {
                    id: record.plugin_id.clone(),
                    label: registry
                        .plugin_title(&record.plugin_id)
                        .unwrap_or(&record.plugin_id)
                        .to_owned(),
                    controls: vec![control],
                });
            }
        }
        let title = game_id.and_then(|game_id| {
            self.dynamic
                .as_ref()
                .and_then(|dynamic| dynamic.load(self.owner_public_key().as_deref()).ok())
                .and_then(|dynamic| {
                    dynamic
                        .games
                        .into_iter()
                        .find(|game| game.id == game_id)
                        .map(|game| game.title)
                })
        });
        Ok(SessionControls {
            launch_id: launch_id.to_owned(),
            title: title.or_else(|| game_id.map(str::to_owned)),
            groups,
            retroarch_telemetry: None,
        })
    }

    /// Tests: hold every certificate-control permit, as busy work does.
    #[cfg(test)]
    pub(crate) fn hold_certificate_controls(&self) -> tokio::sync::OwnedSemaphorePermit {
        Arc::clone(&self.moonlight_certificate_permits)
            .try_acquire_many_owned(MAX_CONCURRENT_CERTIFICATE_CONTROLS as u32)
            .expect("no certificate-control work runs")
    }

    fn certificate_control_permit(&self) -> Result<tokio::sync::OwnedSemaphorePermit, RpcFailure> {
        Arc::clone(&self.moonlight_certificate_permits)
            .try_acquire_owned()
            .map_err(|_| {
                RpcFailure::new(
                    "StreamCertificateControlBusy",
                    "Stream certificate control is busy",
                )
            })
    }

    pub async fn moonlight_certificate_attest(&self, host_uuid: &str) -> Result<bool, RpcFailure> {
        let permit = self.certificate_control_permit()?;
        let adapter = Arc::clone(&self.moonlight_certificate);
        let host_uuid = host_uuid.to_owned();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            adapter.attest(&host_uuid)
        })
        .await
        .map_err(certificate_worker_failure)?
    }

    pub async fn moonlight_certificate_provision(
        &self,
        host_uuid: &str,
        client_certificate: &str,
    ) -> Result<crate::MoonlightCertificateProvisioned, RpcFailure> {
        let permit = self.certificate_control_permit()?;
        let adapter = Arc::clone(&self.moonlight_certificate);
        let host_uuid = host_uuid.to_owned();
        let client_certificate = client_certificate.to_owned();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            adapter.provision(&host_uuid, &client_certificate)
        })
        .await
        .map_err(certificate_worker_failure)?
    }

    pub async fn moonlight_certificate_revoke(
        &self,
        host_uuid: &str,
        client_certificate: &str,
    ) -> Result<bool, RpcFailure> {
        let permit = self.certificate_control_permit()?;
        let adapter = Arc::clone(&self.moonlight_certificate);
        let host_uuid = host_uuid.to_owned();
        let client_certificate = client_certificate.to_owned();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            adapter.revoke(&host_uuid, &client_certificate)
        })
        .await
        .map_err(certificate_worker_failure)?
    }
}

fn unavailable_controls(message: &str) -> SessionControlFailure {
    SessionControlFailure {
        reason: SessionControlFailureReason::Unavailable,
        message: message.to_owned(),
    }
}

fn stale_controls() -> SessionControlFailure {
    SessionControlFailure {
        reason: SessionControlFailureReason::StaleSession,
        message: "That game is no longer running. Reload the session before acting.".into(),
    }
}

fn exact_live_session(
    status: Result<HostSessionStatus, RpcFailure>,
    expected_launch_id: &str,
) -> Result<(String, Option<String>), SessionControlFailure> {
    match status {
        Ok(HostSessionStatus::Running { launch_id, game_id })
        | Ok(HostSessionStatus::Frozen { launch_id, game_id })
        | Ok(HostSessionStatus::FocusFailed { launch_id, game_id })
            if launch_id == expected_launch_id =>
        {
            Ok((launch_id, game_id))
        }
        Ok(HostSessionStatus::Stopping { launch_id, .. }) if launch_id == expected_launch_id => {
            Err(unavailable_controls("The game is stopping."))
        }
        Ok(HostSessionStatus::Running { .. })
        | Ok(HostSessionStatus::Frozen { .. })
        | Ok(HostSessionStatus::FocusFailed { .. })
        | Ok(HostSessionStatus::Stopping { .. })
        | Ok(HostSessionStatus::Completed { .. })
        | Ok(HostSessionStatus::Failed { .. })
        | Ok(HostSessionStatus::NoActive) => Err(stale_controls()),
        Ok(HostSessionStatus::RecoveryBlocked) => Err(unavailable_controls(
            "Run korri end to resolve an ended exact host session. Live or unverified units stay protected.",
        )),
        Err(failure) => Err(unavailable_controls(&failure.message)),
    }
}

fn certificate_worker_failure(_error: tokio::task::JoinError) -> RpcFailure {
    RpcFailure::new(
        "StreamCertificateControlFailed",
        "Stream certificate control worker failed",
    )
}

/// Run one start and write its launch timeline, started or refused.
fn timed_start(
    game_id: &str,
    start: impl FnOnce() -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure>,
) -> Result<crate::game_routes::SelectedGameLaunch, RpcFailure> {
    let outcome = start();
    match &outcome {
        Ok(launch) => launch_timeline::finish(game_id, Some(&launch.session.launch_id), "started"),
        Err(failure) => launch_timeline::finish(game_id, None, &failure.code),
    }
    outcome
}

fn host_worker_failure(error: tokio::task::JoinError) -> RpcFailure {
    RpcFailure::new(
        "HostControlFailed",
        format!("host control worker failed: {error}"),
    )
}

fn config_failure(error: &HostConfigError) -> RpcFailure {
    RpcFailure::new("HostConfigInvalid", error.to_string())
}

fn dynamic_failure(message: impl Into<String>) -> RpcFailure {
    RpcFailure::new("HostLibraryInvalid", message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::systemd_unit::{LaunchUnitError, LaunchUnitState};
    use std::{
        collections::BTreeMap,
        fs,
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Condvar, Mutex,
        },
        thread,
        time::Duration,
    };

    fn count_runtime(root: &Path, pool: Arc<input_seat::RecordingInputPool>) -> HostRuntime {
        crate::config::test_fixtures::gba(root);
        let registry = crate::plugin_test_fixtures::installed(root);
        let path = root.join("host.toml");
        fs::write(&path, "label = \"count-test\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n").unwrap();
        let backend = Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default());
        let mut runtime = HostRuntime::from_paths_with_backend(
            &path,
            Some(root.into()),
            root.join("private"),
            backend.clone(),
        )
        .with_route_registry(root.into(), registry);
        runtime.launcher = Some(HostLauncher::with_backends(
            runtime.config.as_ref().unwrap(),
            &root.join("private"),
            backend,
            pool,
        ));
        runtime.control().unwrap().initialize_input(4).unwrap();
        runtime.claim_save_owner();
        runtime
    }

    struct GameUnitFixture {
        root: tempfile::TempDir,
        properties: PathBuf,
        backend: Arc<systemd_unit::SystemdLaunchUnitBackend>,
        runtime: HostRuntime,
        router: axum::Router,
    }

    impl GameUnitFixture {
        fn new() -> Self {
            use std::os::unix::fs::PermissionsExt;

            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("host.toml");
            fs::write(&config, "label = \"startup-test\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n").unwrap();
            let properties = root.path().join("unit-properties");
            let helper = root.path().join("systemctl");
            fs::write(&helper, format!(r#"#!/bin/sh
case "$3" in
    --quiet)
        if test -e '{launch_refused}'; then
            echo 'job failed' >&2
            exit 1
        fi
        ;;
    show)
        printf 'show\n' >> '{queries}'
        cat '{properties}'
        if test -e '{fail_after_query}'; then
            printf 'LoadState=loaded\nActiveState=failed\nFreezerState=running\nExecMainCode=1\nExecMainStatus=1\n' > '{properties}'
        fi
        ;;
    reset-failed)
        if test -e '{reset_refused}'; then exit 3; fi
        printf 'LoadState=not-found\n' > '{properties}'
        ;;
    list-units) exit 0;;
esac
"#,
                launch_refused = root.path().join("launch-refused").display(),
                properties = properties.display(),
                queries = root.path().join("unit-queries").display(),
                fail_after_query = root.path().join("fail-after-query").display(),
                reset_refused = root.path().join("reset-refused").display(),
            )).unwrap();
            fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
            let backend = Arc::new(
                systemd_unit::SystemdLaunchUnitBackend::new(helper.clone(), helper, 1000, 1000)
                    .unwrap(),
            );
            let runtime = HostRuntime::from_paths_with_backend(
                &config,
                None,
                root.path().join("private"),
                backend.clone(),
            );
            runtime.claim_save_owner();
            let (router, _) = crate::plain_host_routers_for_tests(runtime.clone());
            let fixture = Self {
                root,
                properties,
                backend,
                runtime,
                router,
            };
            fixture.state("active", 0, 0);
            fixture
        }

        fn shell() -> Self {
            let mut fixture = Self::new();
            let (lan, _) = crate::app_states(fixture.runtime.clone());
            fixture.router = crate::surface_host_router_for(
                &lan,
                Some(crate::SurfaceHostAccess::new(
                    "startup-test-capability",
                    "http://korrid.test",
                    crate::SurfaceHostPermission::Full,
                )),
                None,
            )
            .unwrap();
            fixture
        }

        fn state(&self, active: &str, code: i32, status: i32) {
            // These are native systemctl properties, read by the real bounded
            // subprocess adapter. Exact reset-failed collects the failed unit.
            fs::write(&self.properties, format!("LoadState=loaded\nActiveState={active}\nFreezerState=running\nExecMainCode={code}\nExecMainStatus={status}\n")).unwrap();
        }

        fn restart(&mut self) {
            let runtime = HostRuntime::from_paths_with_backend(
                &self.root.path().join("host.toml"),
                None,
                self.root.path().join("private"),
                self.backend.clone(),
            );
            self.runtime = runtime.clone();
            self.router = crate::plain_host_routers_for_tests(runtime).0;
        }

        async fn rpc(&self, body: &str) -> serde_json::Value {
            use axum::{body::Body, http::Request};
            use tower::ServiceExt;

            let response = self
                .router
                .clone()
                .oneshot(
                    Request::post("/rpc")
                        .extension(axum::extract::ConnectInfo(
                            "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
                        ))
                        .header("content-type", "application/json")
                        .header("authorization", "Bearer startup-test-capability")
                        .header("origin", "http://korrid.test")
                        .body(Body::from(body.to_owned()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert!(response.status().is_success());
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice(&bytes).unwrap()
        }

        async fn prepare(&self) -> serde_json::Value {
            self.rpc(r#"{"_tag":"app.session.prepare","payload":{"gameId":"one"}}"#)
                .await
        }

        async fn status(&self) -> serde_json::Value {
            self.rpc(r#"{"_tag":"app.session.status","payload":{}}"#)
                .await
        }
    }

    #[tokio::test]
    async fn invites_watcher_limits_game_unit_queries_to_refresh_cadence() {
        let fixture = GameUnitFixture::new();
        fixture.runtime.prepare("one", None, None).await.unwrap();
        let queries = fixture.root.path().join("unit-queries");
        fs::write(&queries, "").unwrap();
        let (state, _) = crate::app_states(fixture.runtime.clone());
        crate::invites::device::spawn_watch(state);

        // Exercise the real watcher and bounded systemctl subprocess seam.
        // A running game needs no invite discovery. Two observations cover
        // the immediate tick and the existing 2.5-second refresh cadence.
        tokio::time::sleep(Duration::from_millis(2700)).await;
        let count = fs::read_to_string(queries).unwrap().lines().count();
        assert_eq!(count, 2, "invite watcher ran {count} systemctl show calls");
    }

    #[tokio::test]
    async fn game_startup_failure_reports_exit_status_instead_of_completion() {
        let fixture = GameUnitFixture::new();
        let prepared = fixture.prepare().await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        let before = fixture.status().await;
        assert_eq!(
            before["outcome"]["payload"]["active"]["initialHandoff"],
            "waiting"
        );

        fixture.state("failed", 1, 1);
        let failed = fixture.status().await;
        assert_eq!(failed["outcome"]["_tag"], "Err", "{failed}");
        assert_eq!(failed["outcome"]["payload"]["code"], "HostLaunchFailed");
        assert!(failed["outcome"]["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("exit status 1"));
        // The next poll must retain the failure after native unit collection.
        assert_eq!(fixture.status().await, failed);

        fixture.state("active", 0, 0);
        let next = fixture.prepare().await;
        assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
        assert_ne!(
            next["outcome"]["payload"]["session"]["launchId"],
            prepared["outcome"]["payload"]["session"]["launchId"]
        );
        fixture.state("inactive", 1, 0);
        let completed = fixture.status().await;
        assert_eq!(
            completed["outcome"]["payload"]["code"], "HostLaunchFailed",
            "{completed}"
        );
        assert!(completed["outcome"]["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("before its first frame"));
    }

    #[tokio::test]
    async fn game_startup_failure_already_observed_during_prepare_reports_exit_status() {
        let fixture = GameUnitFixture::new();
        fixture.state("failed", 1, 1);
        let prepared = fixture.prepare().await;
        assert_eq!(
            prepared["outcome"]["payload"]["code"], "HostLaunchFailed",
            "{prepared}"
        );
        assert!(prepared["outcome"]["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("exit status 1"));
        fixture.state("active", 0, 0);
        let next = fixture.prepare().await;
        assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
    }

    #[tokio::test]
    async fn game_startup_failure_survives_executor_restart_until_observed() {
        let mut fixture = GameUnitFixture::new();
        let prepared = fixture.prepare().await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        fixture.state("failed", 1, 1);
        fixture.restart();
        let failed = fixture.status().await;
        assert_eq!(
            failed["outcome"]["payload"]["code"], "HostLaunchFailed",
            "{failed}"
        );
        assert!(failed["outcome"]["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("exit status 1"));
        fixture.state("active", 0, 0);
        let next = fixture.prepare().await;
        assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
    }

    #[tokio::test]
    async fn game_startup_failure_when_native_start_job_fails_reports_exit_status() {
        let fixture = GameUnitFixture::new();
        fs::write(fixture.root.path().join("launch-refused"), "").unwrap();
        fixture.state("failed", 1, 203);
        let prepared = fixture.prepare().await;
        assert_eq!(
            prepared["outcome"]["payload"]["code"], "HostLaunchFailed",
            "{prepared}"
        );
        assert!(
            prepared["outcome"]["payload"]["message"]
                .as_str()
                .unwrap()
                .contains("exit status 203"),
            "{prepared}"
        );
        fs::remove_file(fixture.root.path().join("launch-refused")).unwrap();
        fixture.state("active", 0, 0);
        let next = fixture.prepare().await;
        assert_eq!(next["outcome"]["_tag"], "Ok", "{next}");
    }

    #[tokio::test]
    async fn game_startup_failure_observed_by_freeze_retains_failed_status() {
        let fixture = GameUnitFixture::new();
        let prepared = fixture.prepare().await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        fs::write(fixture.root.path().join("fail-after-query"), "").unwrap();
        let request = serde_json::json!({"_tag": "app.session.leave", "payload": {"expectedLaunchId": prepared["outcome"]["payload"]["session"]["launchId"]}});
        fixture.rpc(&request.to_string()).await;
        let failed = fixture.status().await;
        assert_eq!(
            failed["outcome"]["payload"]["code"], "HostLaunchFailed",
            "{failed}"
        );
        assert!(failed["outcome"]["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("exit status 1"));
    }

    #[tokio::test]
    async fn game_startup_failure_is_not_dropped_when_an_owned_launch_is_pending() {
        let fixture = GameUnitFixture::shell();
        let prepared = fixture.prepare().await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        let reserved = fixture
            .rpc(r#"{"_tag":"app.session.reserve","payload":{"gameId":"one"}}"#)
            .await;
        assert_eq!(reserved["outcome"]["_tag"], "Ok", "{reserved}");
        fixture.state("failed", 1, 1);
        let failed = fixture.status().await;
        assert_eq!(failed["outcome"]["_tag"], "Ok", "{failed}");
        let payload = &failed["outcome"]["payload"];
        assert_eq!(
            payload["pendingLaunches"][0]["session"]["launchId"],
            reserved["outcome"]["payload"]["launchId"]
        );
        assert_eq!(
            payload["observationFailure"]["code"], "HostLaunchFailed",
            "{failed}"
        );
        assert!(payload["observationFailure"]["message"]
            .as_str()
            .unwrap()
            .contains("exit status 1"));
    }

    #[tokio::test]
    async fn game_startup_failure_with_refused_native_cleanup_blocks_the_next_launch() {
        let fixture = GameUnitFixture::new();
        let prepared = fixture.prepare().await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        fs::write(fixture.root.path().join("reset-refused"), "").unwrap();
        fixture.state("failed", 1, 1);
        let failed = fixture.status().await;
        assert_eq!(
            failed["outcome"]["payload"]["code"], "HostRecoveryBlocked",
            "{failed}"
        );
        let next = fixture.prepare().await;
        assert_eq!(
            next["outcome"]["payload"]["code"], "HostRecoveryBlocked",
            "{next}"
        );
    }

    #[tokio::test]
    async fn game_startup_failure_recovery_precedes_input_initialization() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let fixture = GameUnitFixture::new();
        let prepared = fixture.prepare().await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        fixture.state("failed", 1, 1);

        // UnixInputSeatManager::route calls ready(), which rejects input before
        // initialize(). Configure that same startup order at the RPC boundary.
        let initialized = Arc::new(AtomicBool::new(false));
        let pool = Arc::new(input_seat::RecordingInputPool::default());
        let ready = initialized.clone();
        *pool.on_route.lock().unwrap() = Some(Box::new(move |_| {
            if ready.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err("input pool is not reconciled".into())
            }
        }));
        let ready = initialized.clone();
        *pool.on_apply.lock().unwrap() = Some(Box::new(move |_| {
            ready.store(true, Ordering::SeqCst);
        }));
        let config = HostConfig::read(&fixture.root.path().join("host.toml")).unwrap();
        let mut runtime = fixture.runtime.clone();
        runtime.launcher = Some(HostLauncher::with_backends(
            &config,
            &fixture.root.path().join("private"),
            fixture.backend.clone(),
            pool,
        ));
        let initialization = runtime.control().unwrap().initialize_input(4);
        let mut recovered = fixture;
        recovered.runtime = runtime.clone();
        recovered.router = crate::plain_host_routers_for_tests(runtime).0;
        let failed = recovered.status().await;
        assert_eq!(
            failed["outcome"]["payload"]["code"], "HostLaunchFailed",
            "{failed}"
        );
        assert!(failed["outcome"]["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("exit status 1"));
        assert!(initialization.is_ok(), "{initialization:?}");
        assert!(initialized.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn count_success_means_acknowledged_pool_and_file_agree() {
        let root = tempfile::tempdir().unwrap();
        let pool = Arc::new(input_seat::RecordingInputPool::default());
        let runtime = count_runtime(root.path(), pool.clone());
        let before = runtime.settings_snapshot().await.unwrap();
        let after = runtime
            .update_player_count(crate::SettingsUpdateRequest {
                setting_id: crate::config::settings::PLAYER_COUNT_SETTING_ID.into(),
                expected_revision: before.revision,
                value: "6".into(),
            })
            .await
            .unwrap();
        assert_eq!(after.player_count, 6);
        assert_eq!(*pool.count.lock().unwrap(), 6);
        assert_eq!(
            runtime.settings_snapshot().await.unwrap().revision,
            after.revision
        );
        let prepared = runtime.prepare("one", None, None).await.unwrap();
        assert_eq!(
            pool.session.lock().unwrap().as_deref(),
            Some(prepared.session.launch_id.as_str())
        );
    }

    #[tokio::test]
    async fn refused_count_rolls_back_and_failed_compensation_fences_prepare() {
        for compensation_fails in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let pool = Arc::new(input_seat::RecordingInputPool::default());
            let runtime = count_runtime(root.path(), pool.clone());
            let before = runtime.settings_snapshot().await.unwrap();
            let original = fs::read(root.path().join("device.yaml")).unwrap();
            *pool.fail_counts.lock().unwrap() = if compensation_fails {
                vec![6, 4]
            } else {
                vec![6]
            };
            let error = runtime
                .update_player_count(crate::SettingsUpdateRequest {
                    setting_id: crate::config::settings::PLAYER_COUNT_SETTING_ID.into(),
                    expected_revision: before.revision,
                    value: "6".into(),
                })
                .await
                .unwrap_err();
            assert_eq!(error.code, "InputSeatUnavailable");
            assert_eq!(fs::read(root.path().join("device.yaml")).unwrap(), original);
            assert_eq!(pool.fenced.load(Ordering::SeqCst), compensation_fails);
            assert_eq!(
                runtime.prepare("one", None, None).await.is_err(),
                compensation_fails
            );
        }
    }

    #[tokio::test]
    async fn file_revision_change_during_runtime_ack_preserves_external_bytes_and_fences_launch() {
        let root = tempfile::tempdir().unwrap();
        let pool = Arc::new(input_seat::RecordingInputPool::default());
        let runtime = count_runtime(root.path(), pool.clone());
        let before = runtime.settings_snapshot().await.unwrap();
        let path = root.path().join("device.yaml");
        let mut external = fs::read(&path).unwrap();
        external.extend_from_slice(b"\n# external writer\n");
        let changed = external.clone();
        *pool.on_apply.lock().unwrap() =
            Some(Box::new(move |_| fs::write(&path, &changed).unwrap()));
        let error = runtime
            .update_player_count(crate::SettingsUpdateRequest {
                setting_id: crate::config::settings::PLAYER_COUNT_SETTING_ID.into(),
                expected_revision: before.revision,
                value: "6".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, "SettingsConflict");
        assert_eq!(fs::read(root.path().join("device.yaml")).unwrap(), external);
        assert!(pool.fenced.load(Ordering::SeqCst));
        assert!(runtime.prepare("one", None, None).await.is_err());
    }

    #[tokio::test]
    async fn device_page_snapshot_lists_installed_settings_only_runners() {
        // Real device regression: without a game, the host passed no registry,
        // so the Device page listed no runners, modifiers or services.
        let root = tempfile::tempdir().unwrap();
        crate::config::test_fixtures::gba(root.path());
        let package = root.path().join("package-viewer");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("plugin.ts"),
            "export const name = 'viewer';
             export const runners = {viewer: {program: 'run'}};
             export const handlers = {
               'settings.describe': () => ({revision: '1', schema: {type: 'object',
                 additionalProperties: false, properties: {video: {type: 'object',
                 additionalProperties: false, properties: {fps: {type: 'integer', minimum: 1}}}}}}),
               'settings.render': () => ({args: []}),
             };",
        )
        .unwrap();
        fs::write(package.join("run"), "").unwrap();
        let registry = crate::plugin::PluginRegistry::from_installed(vec![
            crate::plugin_installation::EnabledPackage {
                id: "@test:viewer".into(),
                package: package.clone(),
                entry: "plugin.ts".into(),
                sources: vec!["plugin.ts".into()],
                requires: vec![],
                hosts: vec![],
                credential_host: None,
                credential_token_url: None,
                files: std::collections::BTreeMap::from([("run".into(), package.join("run"))]),
            },
        ])
        .unwrap();
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"route-device\"\ngames = []\n").unwrap();
        let runtime = HostRuntime::from_paths_with_backend(
            &config,
            Some(root.path().into()),
            root.path().join("private"),
            Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
        )
        .with_route_registry(root.path().into(), registry);
        let snapshot = runtime
            .launch_settings_snapshot(crate::launch_settings::LaunchSettingsSnapshotRequest {
                game_id: None,
                holder: None,
            })
            .await
            .unwrap();
        let viewer = snapshot
            .runners
            .iter()
            .find(|runner| runner.id == "@test:viewer/viewer")
            .expect("the Device page lists the installed settings-only runner");
        assert!(!viewer.choosable);
        assert!(snapshot
            .runner_resolved
            .iter()
            .any(|resolved| resolved.runner_id == "@test:viewer/viewer"));
    }

    #[tokio::test]
    async fn concurrent_runner_choice_responses_keep_their_own_committed_revisions() {
        use crate::config::settings::runner_choice_revisions;
        use crate::launch_settings::{
            LaunchLayer, LaunchPath, LaunchPlace, LaunchRunnerScope, LaunchSetRequest,
        };

        for scope in [
            LaunchLayer::System("gba".into()),
            LaunchLayer::Game(crate::config::test_fixtures::GBA_ID.into()),
        ] {
            let root = tempfile::tempdir().unwrap();
            crate::config::test_fixtures::gba(root.path());
            let config = root.path().join("host.toml");
            fs::write(&config, "label = \"route-device\"\ngames = []\n").unwrap();
            let runtime = HostRuntime::from_paths_with_backend(
                &config,
                Some(root.path().into()),
                root.path().join("private"),
                Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
            )
            .with_route_registry(
                root.path().into(),
                crate::plugin::PluginRegistry::from_installed(vec![]).unwrap(),
            );
            let expected = |revisions: &crate::config::settings::RunnerChoiceRevisions| match &scope
            {
                LaunchLayer::System(_) => revisions.device.clone(),
                LaunchLayer::Game(_) => revisions.games.clone(),
                _ => unreachable!(),
            };
            let request = |revision, runner_id: &str| LaunchSetRequest {
                clear: false,
                place: LaunchPlace {
                    layer: scope.clone(),
                    scope: LaunchRunnerScope::Any,
                },
                path: LaunchPath::Runner,
                expected_revision: revision,
                value: Some(runner_id.into()),
                holder: None,
            };
            let before = runner_choice_revisions(root.path()).unwrap();
            let (entered, committed) = tokio::sync::oneshot::channel();
            let entered = Mutex::new(Some(entered));
            let (release, released) = std::sync::mpsc::channel();
            let released = Mutex::new(released);
            let mut delayed = runtime.clone();
            delayed.after_launch_settings_write = Some(Arc::new(move || {
                entered.lock().unwrap().take().unwrap().send(()).unwrap();
                released
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }));
            let first_request = request(expected(&before), "@test:first/core");
            let first =
                tokio::spawn(async move { delayed.launch_settings_set(first_request).await });
            tokio::time::timeout(Duration::from_secs(10), committed)
                .await
                .unwrap()
                .unwrap();
            // Caller A has committed, but cannot deliver its response yet. Caller B
            // reads those bytes and commits a second real write through the host.
            let first_bytes = runner_choice_revisions(root.path()).unwrap();
            let second = runtime
                .launch_settings_set(request(expected(&first_bytes), "@test:second/core"))
                .await
                .unwrap();
            // Also change the other document: the response must describe the pair
            // observed at A's commit, not a later mixed snapshot.
            let other_scope = match &scope {
                LaunchLayer::System(_) => {
                    LaunchLayer::Game(crate::config::test_fixtures::GBA_ID.into())
                }
                LaunchLayer::Game(_) => LaunchLayer::System("gba".into()),
                _ => unreachable!(),
            };
            let other_revision = match &other_scope {
                LaunchLayer::System(_) => second.device.clone(),
                LaunchLayer::Game(_) => second.games.clone(),
                _ => unreachable!(),
            };
            runtime
                .launch_settings_set(LaunchSetRequest {
                    clear: false,
                    place: LaunchPlace {
                        layer: other_scope,
                        scope: LaunchRunnerScope::Any,
                    },
                    path: LaunchPath::Runner,
                    expected_revision: other_revision,
                    value: Some("@test:other/core".into()),
                    holder: None,
                })
                .await
                .unwrap();
            release.send(()).unwrap();
            let first = first.await.unwrap().unwrap();
            assert_eq!(
                first.device, first_bytes.device,
                "{scope:?}: device revision belongs to caller A"
            );
            assert_eq!(
                first.games, first_bytes.games,
                "{scope:?}: games revision belongs to caller A"
            );
            let conflict = runtime
                .launch_settings_set(request(expected(&first), "@test:third/core"))
                .await
                .unwrap_err();
            assert_eq!(
                conflict.code, "SettingsConflict",
                "A must not overwrite B using A's response"
            );
        }
    }

    struct BlockingEnumerationBackend {
        entered: AtomicBool,
        released: (Mutex<bool>, Condvar),
    }

    impl LaunchUnitBackend for BlockingEnumerationBackend {
        fn launch(
            &self,
            _launch_id: &str,
            _command: &[String],
            _environment: &BTreeMap<String, String>,
            _sandbox: &crate::host::systemd_unit::LaunchSandbox,
        ) -> Result<(), LaunchUnitError> {
            unreachable!()
        }

        fn state(&self, _launch_id: &str) -> Result<LaunchUnitState, LaunchUnitError> {
            unreachable!()
        }

        fn stop(&self, _launch_id: &str) -> Result<(), LaunchUnitError> {
            unreachable!()
        }

        fn freeze(&self, _launch_id: &str) -> Result<(), LaunchUnitError> {
            unreachable!()
        }

        fn thaw(&self, _launch_id: &str) -> Result<(), LaunchUnitError> {
            unreachable!()
        }

        fn live_launch_ids(&self) -> Result<Vec<String>, LaunchUnitError> {
            self.entered.store(true, Ordering::SeqCst);
            let (lock, changed) = &self.released;
            let mut released = lock.lock().unwrap();
            while !*released {
                released = changed.wait(released).unwrap();
            }
            Ok(Vec::new())
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn systemd_and_identity_operations_run_off_the_async_worker() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"zao\"\n").unwrap();
        let backend = Arc::new(BlockingEnumerationBackend {
            entered: AtomicBool::new(false),
            released: (Mutex::new(false), Condvar::new()),
        });
        let runtime = HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            backend.clone(),
        );
        let worker_progressed = Arc::new(AtomicBool::new(false));
        let observed_progress = Arc::new(AtomicBool::new(false));
        let release_backend = backend.clone();
        let observe_progress = worker_progressed.clone();
        let observed = observed_progress.clone();
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            observed.store(observe_progress.load(Ordering::SeqCst), Ordering::SeqCst);
            let (lock, changed) = &release_backend.released;
            *lock.lock().unwrap() = true;
            changed.notify_all();
        });

        let status = tokio::spawn(async move { runtime.session_status().await });
        while !backend.entered.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        worker_progressed.store(true, Ordering::SeqCst);
        assert_eq!(status.await.unwrap().unwrap(), HostSessionStatus::NoActive);
        release.join().unwrap();
        assert!(observed_progress.load(Ordering::SeqCst));
    }

    struct BlockingCertificateAdapter {
        entered: AtomicUsize,
        released: (Mutex<bool>, Condvar),
    }

    impl MoonlightCertificateAdapter for BlockingCertificateAdapter {
        fn available(&self) -> bool {
            unreachable!()
        }

        fn attest(&self, _host_uuid: &str) -> Result<bool, RpcFailure> {
            self.entered.fetch_add(1, Ordering::SeqCst);
            let (lock, changed) = &self.released;
            let mut released = lock.lock().unwrap();
            while !*released {
                released = changed.wait(released).unwrap();
            }
            Ok(true)
        }

        fn provision(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<crate::MoonlightCertificateProvisioned, RpcFailure> {
            unreachable!()
        }

        fn revoke(&self, _host_uuid: &str, _client_certificate: &str) -> Result<bool, RpcFailure> {
            unreachable!()
        }

        fn resize(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
            _display: &crate::launcher::plugin_launch::PluginDisplay,
        ) -> Result<crate::live_display::ViewerResize, RpcFailure> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn certificate_blocking_work_rejects_saturation_without_queueing() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"zao\"\n").unwrap();
        let adapter = Arc::new(BlockingCertificateAdapter {
            entered: AtomicUsize::new(0),
            released: (Mutex::new(false), Condvar::new()),
        });
        let mut runtime = HostRuntime::from_paths(&config, None);
        runtime.moonlight_certificate = adapter.clone();

        let mut active = Vec::new();
        for _ in 0..MAX_CONCURRENT_CERTIFICATE_CONTROLS {
            let runtime = runtime.clone();
            active.push(tokio::spawn(async move {
                runtime.moonlight_certificate_attest("sunshine-host").await
            }));
        }
        while adapter.entered.load(Ordering::SeqCst) < MAX_CONCURRENT_CERTIFICATE_CONTROLS {
            tokio::task::yield_now().await;
        }

        let busy = runtime
            .moonlight_certificate_attest("sunshine-host")
            .await
            .unwrap_err();
        assert_eq!(busy.code, "StreamCertificateControlBusy");
        assert_eq!(
            adapter.entered.load(Ordering::SeqCst),
            MAX_CONCURRENT_CERTIFICATE_CONTROLS
        );

        let (lock, changed) = &adapter.released;
        *lock.lock().unwrap() = true;
        changed.notify_all();
        for task in active {
            assert!(task.await.unwrap().unwrap());
        }
    }

    #[tokio::test]
    async fn watcher_releases_completed_session_without_shell_unit_or_surface_polling() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"watch-test\"\n[[games]]\nid = \"one\"\ntitle = \"One\"\ncommand = [\"game\"]\n").unwrap();
        let backend = Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default());
        let pool = Arc::new(input_seat::RecordingInputPool::default());
        let mut runtime = HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            backend.clone(),
        );
        runtime.launcher = Some(HostLauncher::with_backends(
            runtime.config.as_ref().unwrap(),
            &root.path().join("private"),
            backend.clone(),
            pool.clone(),
        ));
        runtime.claim_save_owner();
        runtime.prepare("one", None, None).await.unwrap();
        assert!(pool.session.lock().unwrap().is_some());
        let watcher = tokio::spawn(runtime.shell_watch(Duration::from_millis(10)).unwrap());
        backend.complete_live();
        tokio::time::timeout(Duration::from_secs(2), async {
            while pool.session.lock().unwrap().is_some() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        watcher.abort();
        let _ = watcher.await;
        assert!(pool
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.starts_with("end:")));
    }

    #[tokio::test]
    async fn shell_watch_retries_startup_thaw_without_any_client() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(
            &config,
            "label = \"zao\"\n[[games]]\nid = \"wario\"\ntitle = \"Wario Land 4\"\ncommand = [\"game\"]\n",
        )
        .unwrap();
        let backend = Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default());
        let shell = Arc::new(systemd_unit::RecordingShellUnit::left_frozen());
        shell.refuse_next_thaws(2);
        let runtime = HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            backend.clone(),
        )
        .with_shell_unit(shell.clone());

        let watch = tokio::spawn(
            runtime
                .shell_watch(Duration::from_millis(10))
                .expect("a configured shell is watched"),
        );
        // Startup releases a shell an earlier run left frozen and retries
        // native failures. No prepare/status/shell RPC drives this progress.
        tokio::time::timeout(Duration::from_secs(10), shell.thawed.notified())
            .await
            .expect("startup thaw retried within ten seconds");
        assert!(!shell.frozen());
        assert_eq!(shell.requests(), ["thaw", "thaw", "thaw"]);
        watch.abort();

        let unwatched =
            HostRuntime::from_paths_with_backend(&config, None, root.path().join("other"), backend);
        assert!(unwatched.shell_watch(Duration::from_millis(10)).is_some());
    }

    #[test]
    fn public_two_path_constructor_and_named_private_state_constructor_remain_available() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"zao\"\n").unwrap();

        let public = HostRuntime::from_paths(&config, None);
        let private =
            HostRuntime::from_paths_with_private_state(&config, None, root.path().join("private"));

        assert!(public.catalog_snapshot().is_ok());
        assert!(private.catalog_snapshot().is_ok());
    }

    #[tokio::test]
    async fn catalog_derives_stats_for_only_the_authenticated_person() {
        const PERSON: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(
            &config,
            "label = \"zao\"\n[[games]]\nid = \"wario\"\ntitle = \"Wario Land 4\"\ncommand = [\"game\"]\n",
        )
        .unwrap();
        let private = root.path().join("private");
        let runtime = HostRuntime::from_paths_with_backend(
            &config,
            None,
            private.clone(),
            Arc::new(crate::host::control::InMemoryLaunchUnitBackend::default()),
        );
        let store = play_log::PlayLogStore::new(&private);
        store
            .record(
                &play_log::PlayHistoryKey {
                    user_id: PERSON.into(),
                    game_id: "wario".into(),
                },
                play_log::PlayEntry {
                    occurred_at: "2026-09-04T10:00:00.000Z".into(),
                    duration_seconds: 75.0,
                    release_id: None,
                },
            )
            .unwrap();

        let own = runtime.catalog_snapshot_for(Some(PERSON)).await.unwrap();
        assert_eq!(
            own.games[0].play_stats,
            Some(crate::PlayStats {
                last_played: Some("2026-09-04T10:00:00.000Z".into()),
                play_count: 1,
                total_playtime_seconds: 75.0,
            })
        );
        assert_eq!(
            runtime
                .catalog_snapshot_for(Some(&"11".repeat(32)))
                .await
                .unwrap()
                .games[0]
                .play_stats,
            Some(crate::PlayStats {
                last_played: None,
                play_count: 0,
                total_playtime_seconds: 0.0,
            })
        );
        assert_eq!(
            runtime.catalog_snapshot().unwrap().games[0].play_stats,
            None
        );
    }

    #[test]
    fn linux_host_materializes_a_discovery_registered_gba() {
        let root = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let rom = folder.path().join("wl4.gba");
        fs::write(&rom, b"rom").unwrap();
        let report = crate::discovery::DiscoveryCoordinator::for_tests(root.path(), private.path())
            .pair(
                folder.path().to_path_buf(),
                "gba",
                &crate::discovery::DiscoveryOptions {
                    first_seen_at: "2026-08-05T00:00:00Z".into(),
                    ..crate::discovery::DiscoveryOptions::default()
                },
            )
            .unwrap();
        assert_eq!(report.added_games, 1);
        let snapshot = crate::config::snapshot::ConfigSnapshotCoordinator::new(root.path())
            .reload()
            .snapshot;
        let (game_id, game) = snapshot.library.iter().next().unwrap();
        let executable = root.path().join("retroarch");
        let core = root.path().join("mgba.so");
        let autoconfig = root.path().join("autoconfig");
        fs::write(&executable, b"binary").unwrap();
        fs::write(&core, b"core").unwrap();
        fs::create_dir(&autoconfig).unwrap();
        let registry = crate::plugin_test_fixtures::installed(root.path());
        let runtime = DynamicHostRuntime::from_root_with_registry(
            root.path(),
            &registry,
            Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
        )
        .unwrap();

        assert_eq!(runtime.games.len(), 1);
        // Discovery mints the catalog game id; the route must carry it through.
        assert_eq!(&runtime.games[0].id, game_id);
        assert_eq!(Some(&runtime.games[0].title), game.title.as_ref());
        assert!(runtime.failures.is_empty(), "{:?}", runtime.failures);
        let launch = crate::game_routes::default_launch(
            root.path(),
            &registry,
            game_id,
            None,
            "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        )
        .unwrap();
        let command = &launch.command;
        assert_eq!(command[1], "plugin-prepare");
        let input: crate::launcher::plugin_launch::PluginLaunchInput =
            serde_json::from_str(&command[3]).unwrap();
        assert_eq!(input.program, executable.display().to_string());
        assert_eq!(
            input.core_path.as_deref(),
            Some(core.display().to_string().as_str())
        );
        assert_eq!(
            input.content_path,
            Some(rom.canonicalize().unwrap().display().to_string())
        );
        assert!(
            !root.path().join("users").exists(),
            "catalog must not perform runtime writes"
        );
    }

    #[test]
    fn linux_host_materializes_wario_from_the_shared_plugins() {
        let root = tempfile::tempdir().unwrap();
        crate::config::test_fixtures::gba(root.path());
        fs::create_dir(root.path().join("roms")).unwrap();
        fs::write(root.path().join("roms/wl4.gba"), b"rom").unwrap();
        let executable = root.path().join("bin/retroarch");
        let core = root.path().join("cores/mgba.so");
        let autoconfig = root.path().join("share/libretro/autoconfig");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::create_dir_all(core.parent().unwrap()).unwrap();
        fs::create_dir_all(&autoconfig).unwrap();
        fs::write(&executable, b"binary").unwrap();
        fs::write(&core, b"core").unwrap();
        let registry = crate::plugin_test_fixtures::installed(root.path());

        // Retained catalog facts have no route after their last location is removed.
        let games_path = root.path().join("catalog/library.yaml");
        let missing_sha = format!("sha256:{}", "a".repeat(64));
        fs::write(
            &games_path,
            format!(
                "{}  {}:\n    title: Missing game\n    releases:\n      - id: gba\n        system: gba\n        identity: {{kind: hash, value: '{missing_sha}'}}\n",
                fs::read_to_string(&games_path).unwrap(),
                crate::config::test_fixtures::OTHER_ID
            ),
        )
        .unwrap();
        let runtime = DynamicHostRuntime::from_root_with_registry(
            root.path(),
            &registry,
            Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
        )
        .unwrap();

        assert_eq!(runtime.games.len(), 1);
        assert_eq!(runtime.games[0].id, "wario-land-4");
        assert_eq!(
            runtime.games[0].identity,
            Some(GameIdentity::Hash(
                "sha256:d16c7bf6e62bb84049fff1b387108fbd1e6e2cd38ca994ab5310dd9cbf9ba414".into()
            ))
        );
        let launch = crate::game_routes::default_launch(
            root.path(),
            &registry,
            &runtime.games[0].id,
            None,
            "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        )
        .unwrap();
        let command = &launch.command;
        assert_eq!(command[1], "plugin-prepare");
        let input: crate::launcher::plugin_launch::PluginLaunchInput =
            serde_json::from_str(&command[3]).unwrap();
        assert_eq!(input.runner_id, "@korri:mgba/mgba");
        let explicit = tempfile::tempdir().unwrap();
        fs::write(explicit.path().join("wl4.gba"), b"rom").unwrap();
        fs::remove_file(root.path().join("roms/wl4.gba")).unwrap();
        let device_path = root.path().join("device.yaml");
        let mut device: serde_yaml::Value =
            serde_yaml::from_str(&fs::read_to_string(&device_path).unwrap()).unwrap();
        device["storage"]["selected"]["root"] = explicit.path().display().to_string().into();
        device["locations"][crate::config::test_fixtures::GBA_RELEASE]
            .as_sequence_mut()
            .unwrap()
            .push(serde_yaml::from_str("storage: selected\npath: wl4.gba\n").unwrap());
        fs::write(device_path, serde_yaml::to_string(&device).unwrap()).unwrap();
        let runtime = DynamicHostRuntime::from_root_with_registry(
            root.path(),
            &registry,
            Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
        )
        .unwrap();
        assert_eq!(
            runtime.games.len(),
            1,
            "explicit copy must also materialize on Linux"
        );
        let launch = crate::game_routes::default_launch(
            root.path(),
            &registry,
            &runtime.games[0].id,
            None,
            "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        )
        .unwrap();
        let input: crate::launcher::plugin_launch::PluginLaunchInput =
            serde_json::from_str(&launch.command[3]).unwrap();
        assert_eq!(
            input.content_path,
            Some(explicit.path().join("wl4.gba").display().to_string())
        );
        let config = root.path().join("host.toml");
        fs::write(&config, "label = \"zao\"\n[[games]]\nid = \"static\"\ntitle = \"Static game\"\ncommand = [\"game\"]\n").unwrap();
        let mut host = HostRuntime::from_paths_with_backend(
            &config,
            None,
            root.path().join("private"),
            Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
        );
        host.claim_save_owner();
        host.dynamic = Some(DynamicHostSource::Fixed(runtime));
        let catalog = host.catalog_snapshot().unwrap();
        assert_eq!(catalog.games.len(), 2);
        assert_eq!(catalog.games[0].id, "static");
        // Locality is shared; only the dynamic producer supports route selection.
        let wire = serde_json::to_value(&catalog).unwrap();
        assert_eq!(wire["games"][0]["supportsRunnerSelection"], false);
        assert_eq!(wire["games"][1]["supportsRunnerSelection"], true);
        assert!(catalog.games.iter().all(|game| game.source.is_local));
        let failures = catalog.failures.unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].code, "LocalRouteUnavailable");
        assert!(failures[0]
            .message
            .contains(crate::config::test_fixtures::OTHER_ID));
        host.config.as_mut().unwrap().games[0].id = crate::config::test_fixtures::OTHER_ID.into();
        assert_eq!(
            host.catalog_snapshot().unwrap_err().code,
            "HostLibraryInvalid"
        );
        assert_eq!(
            host.prepare_blocking(crate::config::test_fixtures::OTHER_ID, None, None, None)
                .unwrap_err()
                .code,
            "HostLibraryInvalid"
        );
        device["providers"]["@korri:retroarch"]["title"] = "Copied provider".into();
        fs::write(
            root.path().join("device.yaml"),
            serde_yaml::to_string(&device).unwrap(),
        )
        .unwrap();
        fs::remove_file(explicit.path().join("wl4.gba")).unwrap();
        let missing_media = DynamicHostRuntime::from_root_with_registry(
            root.path(),
            &registry,
            Some("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
        );
        assert!(
            missing_media.is_ok(),
            "configuration opinions do not redeclare plugin runners"
        );
    }

    /// ADR 0015: a host.toml game, such as Neverball in host.zao.toml, runs
    /// under bubblewrap like every launch. Only the device's own
    /// `@korri:sandbox` `enabled` can turn it off; with no installed library there
    /// is no setting, and it is wrapped.
    #[test]
    fn a_host_toml_game_runs_under_bubblewrap_unless_the_device_turns_it_off() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        fs::write(
            &config,
            "label = \"zao\"\n[[games]]\nid = \"neverball\"\ntitle = \"Neverball\"\ncommand = [\"/bin/neverball\", \"--level\", \"a b\"]\n",
        )
        .unwrap();
        let storage = root.path().join("storage");
        fs::create_dir_all(&storage).unwrap();
        let private = std::sync::atomic::AtomicUsize::new(0);
        let runtime = |storage: Option<PathBuf>| {
            let private = private.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let runtime = HostRuntime::from_paths_with_backend(
                &config,
                storage,
                root.path().join(format!("private-{private}")),
                Arc::new(systemd_unit::InMemoryLaunchUnitBackend::default()),
            );
            runtime.claim_save_owner();
            runtime
        };
        let korrid = crate::launcher::bubblewrap::korrid().unwrap();
        let bwrap = crate::launcher::bubblewrap::program().unwrap();
        let wrapped = vec![
            korrid.clone(),
            "bubblewrap-enter".into(),
            bwrap.into(),
            "--dev-bind".into(),
            "/".into(),
            "/".into(),
            "--".into(),
            korrid,
            "bubblewrap-exec".into(),
            "--".into(),
            "/bin/neverball".into(),
            "--level".into(),
            "a b".into(),
        ];
        let command = |runtime: &HostRuntime| {
            runtime
                .prepare_launch_command("neverball", None, None, None)
                .unwrap()
                .command
        };
        assert_eq!(command(&runtime(None)), wrapped);
        fs::write(storage.join("device.yaml"), "{}\n").unwrap();
        assert_eq!(command(&runtime(Some(storage.clone()))), wrapped);
        // A runner scope is not the device's own value: a host.toml game has
        // no runner.
        fs::write(
            storage.join("device.yaml"),
            "host: {runners: {'@korri:mgba/mgba': {modifiers: {'@korri:sandbox': {enabled: false}}}}}\n",
        )
        .unwrap();
        assert_eq!(command(&runtime(Some(storage.clone()))), wrapped);
        fs::write(
            storage.join("device.yaml"),
            "host: {modifiers: {'@korri:sandbox': {enabled: false}}}\n",
        )
        .unwrap();
        assert_eq!(
            command(&runtime(Some(storage))),
            ["/bin/neverball", "--level", "a b"]
        );
    }
}
