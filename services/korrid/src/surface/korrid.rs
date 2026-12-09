//! The surface host's one road into korrid: the same typed `RpcRequest`s the
//! portal's `clients/portal/src/korrid/client.ts` sent over loopback, handed
//! to korrid's own dispatcher in process. Each method converts a refusal into
//! the outcome the portal client produced for it, so the ported logic sees
//! exactly what the portal saw. Plan-time runner labels are an internal host
//! fact reader; they do not add an RPC or give a surface package registry access.

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use crate::{
    acquisition::{self, AcquisitionOutcome},
    game_routes::SelectedGameLaunchOutcome,
    network, onboarding, plugin_admin, CatalogSnapshotOutcome, HealthOutcome,
    IdentityStatusOutcome, IdentitySwitchOutcome, LibraryFoldersSnapshotOutcome,
    LocalGamesListOutcome, OwnerBindingOutcome, PeerListOutcome, PluginChangeOutcome,
    PluginRepositoriesOutcome, RpcFailure, RpcRequest, RpcResponse, SensitiveSettingOutcome,
    SessionEndOutcome, SessionReserveOutcome, SessionStatusOutcome, SessionTransitionOutcome,
    SettingsSnapshotOutcome, SettingsUpdateOutcome,
};

pub type Reply = Pin<Box<dyn Future<Output = Result<RpcResponse, Refusal>> + Send>>;

/// Why korrid did not answer a request.
#[derive(Clone, Debug)]
pub enum Refusal {
    /// The caller's authority does not cover the request (the portal saw HTTP
    /// 403).
    Denied,
    /// korrid could not be reached or answered with something else.
    Unreachable(String),
}

/// Sends one request to korrid. Production wraps `dispatch`; tests answer
/// with configured outcomes.
pub type Send_ = Arc<dyn Fn(RpcRequest) -> Reply + Send + Sync>;

pub(crate) type LaunchStepsResolver = Arc<
    dyn Fn(
            String,
            Option<String>,
        ) -> Pin<Box<dyn Future<Output = Option<Vec<crate::plugin::RunnerStep>>> + Send>>
        + Send
        + Sync,
>;

/// Subscribe to the notices of one korrid fact. The first call may start
/// the fact's watcher; a notice says only that the fact may have changed.
pub(crate) type Changes = Arc<dyn Fn() -> tokio::sync::watch::Receiver<()> + Send + Sync>;

/// Subscribe to this device's battery (`crate::battery`).
pub(crate) type Battery = Arc<
    dyn Fn() -> tokio::sync::watch::Receiver<Option<korri_surface_treaty::SurfaceBattery>>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct Korrid {
    pub(crate) idle_power: Option<Arc<crate::idle_power::IdlePower>>,
    send: Send_,
    peer_labels: tokio::sync::watch::Sender<std::collections::HashMap<String, String>>,
    pub(crate) save_changes: Option<tokio::sync::watch::Receiver<crate::file_changes::InputState>>,
    launch_steps: Option<LaunchStepsResolver>,
    pub(crate) viewer: Option<Arc<dyn crate::linux_viewer::LinuxStreamViewer>>,
    /// ADR 0083: the Steam engine runner's facts for the sign-in model.
    pub(crate) steam_engine: Option<Arc<dyn super::steam_account::SteamEngineAccess>>,
    /// ADR 0094: NetworkManager's signals, so the network is read only when
    /// it may have changed.
    pub(crate) network_changes: Option<Changes>,
    /// ADR 0094: korrid's own changes of the setup marker.
    pub(crate) onboarding_changes: Option<Changes>,
    pub(crate) session_changes: Option<Changes>,
    /// ADR 0094: this device's battery, where korrid reads one.
    pub(crate) battery: Option<Battery>,
    /// ADR 0089: the generic account host's facts for plugin sign-ins.
    pub(crate) plugin_accounts: Option<Arc<dyn super::account_sign_ins::PluginAccountAccess>>,
    /// ADR 0092 (#553): the install manager and install sources.
    pub(crate) installs: Option<Arc<dyn super::installs::InstallsAccess>>,
    /// ADR 0113: the device's listening session.
    pub(crate) listening: Option<Arc<dyn super::listening::ListeningAccess>>,
    /// ADR 0108: what this device's built-in pad prints on each button.
    pub(crate) button_labels: Option<korri_surface_treaty::SurfaceButtonLabels>,
}

/// How a refusal reads for one method, as the portal client mapped it.
#[derive(Clone, Copy)]
pub enum Mapping {
    /// `unreachable`: always `BrainUnreachable`.
    Unreachable,
    /// `routeUnavailable`: HTTP 403 is `PermissionDenied`.
    Route,
    /// `settingWriteUnavailable`: HTTP 403 is `PermissionDenied`, worded for
    /// a setting.
    SettingWrite,
}

fn failure(mapping: Mapping, refusal: Refusal) -> RpcFailure {
    match (mapping, refusal) {
        (Mapping::Route, Refusal::Denied) => RpcFailure::new(
            "PermissionDenied",
            "This device does not have permission for this action. Runtime reads remain available.",
        ),
        (Mapping::SettingWrite, Refusal::Denied) => RpcFailure::new(
            "PermissionDenied",
            "This device cannot change this setting.",
        ),
        (_, Refusal::Denied) => RpcFailure::new("BrainUnreachable", "korrid returned HTTP 403"),
        (_, Refusal::Unreachable(message)) => RpcFailure::new("BrainUnreachable", message),
    }
}

fn unexpected() -> Refusal {
    Refusal::Unreachable("korrid answered a different request".into())
}

macro_rules! call {
    ($self:expr, $mapping:expr, $variant:ident, $payload:expr, $outcome:ident) => {{
        match ($self.send)(RpcRequest::$variant($payload)).await {
            Ok(RpcResponse::$variant(outcome)) => outcome,
            Ok(_) => $outcome::Err(failure($mapping, unexpected())),
            Err(refusal) => $outcome::Err(failure($mapping, refusal)),
        }
    }};
}

/// One typed request, its response variant, and the refusal mapping the
/// portal client used for it.
macro_rules! ask {
    ($korrid:expr, $mapping:ident, $variant:ident, $payload:expr, $outcome:path) => {{
        use $outcome as Outcome;
        match $korrid
            .rpc(
                $crate::surface::korrid::Mapping::$mapping,
                $crate::RpcRequest::$variant($payload),
            )
            .await
        {
            Ok($crate::RpcResponse::$variant(outcome)) => outcome,
            Ok(_) => Outcome::Err($crate::RpcFailure::new(
                "BrainUnreachable",
                "korrid answered a different request",
            )),
            Err(failure) => Outcome::Err(failure),
        }
    }};
}
pub(crate) use ask;

impl Korrid {
    pub(crate) fn with_save_changes(
        mut self,
        changes: Option<tokio::sync::watch::Receiver<crate::file_changes::InputState>>,
    ) -> Self {
        self.save_changes = changes;
        self
    }

    pub fn new(send: Send_) -> Self {
        Self {
            send,
            peer_labels: tokio::sync::watch::channel(std::collections::HashMap::new()).0,
            save_changes: None,
            launch_steps: None,
            viewer: None,
            steam_engine: None,
            network_changes: None,
            onboarding_changes: None,
            session_changes: None,
            battery: None,
            idle_power: None,
            plugin_accounts: None,
            installs: None,
            listening: None,
            button_labels: None,
        }
    }

    pub(crate) fn with_button_labels(
        mut self,
        labels: Option<korri_surface_treaty::SurfaceButtonLabels>,
    ) -> Self {
        self.button_labels = labels;
        self
    }

    pub(crate) fn with_installs(
        mut self,
        access: Arc<dyn super::installs::InstallsAccess>,
    ) -> Self {
        self.installs = Some(access);
        self
    }

    pub(crate) fn with_listening(
        mut self,
        access: Arc<dyn super::listening::ListeningAccess>,
    ) -> Self {
        self.listening = Some(access);
        self
    }

    pub(crate) fn with_session_changes(mut self, changes: Option<Changes>) -> Self {
        self.session_changes = changes;
        self
    }

    pub(crate) fn with_network_changes(mut self, changes: Changes) -> Self {
        self.network_changes = Some(changes);
        self
    }

    pub(crate) fn with_onboarding_changes(mut self, changes: Changes) -> Self {
        self.onboarding_changes = Some(changes);
        self
    }

    pub(crate) fn with_idle_power(mut self, idle: Arc<crate::idle_power::IdlePower>) -> Self {
        self.idle_power = Some(idle);
        self
    }

    pub(crate) fn with_battery(mut self, battery: Battery) -> Self {
        self.battery = Some(battery);
        self
    }

    pub(crate) fn with_plugin_accounts(
        mut self,
        access: Arc<dyn super::account_sign_ins::PluginAccountAccess>,
    ) -> Self {
        self.plugin_accounts = Some(access);
        self
    }

    pub(crate) fn with_steam_engine(
        mut self,
        access: Arc<dyn super::steam_account::SteamEngineAccess>,
    ) -> Self {
        self.steam_engine = Some(access);
        self
    }

    pub(crate) fn with_viewer(
        mut self,
        viewer: Option<Arc<dyn crate::linux_viewer::LinuxStreamViewer>>,
    ) -> Self {
        self.viewer = viewer;
        self
    }

    pub(crate) fn with_launch_steps(mut self, resolve: LaunchStepsResolver) -> Self {
        self.launch_steps = Some(resolve);
        self
    }

    pub(crate) async fn launch_steps(
        &self,
        game_id: String,
        runner_id: Option<String>,
    ) -> Option<Vec<crate::plugin::RunnerStep>> {
        match &self.launch_steps {
            Some(resolve) => resolve(game_id, runner_id).await,
            None => None,
        }
    }

    /// Any request, its refusal read the way `mapping` says.
    pub async fn rpc(
        &self,
        mapping: Mapping,
        request: RpcRequest,
    ) -> Result<RpcResponse, RpcFailure> {
        (self.send)(request)
            .await
            .map_err(|refusal| failure(mapping, refusal))
    }

    pub(crate) fn peer_labels(
        &self,
    ) -> tokio::sync::watch::Receiver<std::collections::HashMap<String, String>> {
        self.peer_labels.subscribe()
    }

    pub async fn peer_list(&self) -> PeerListOutcome {
        let outcome = call!(
            self,
            Mapping::Unreachable,
            PeerList,
            crate::PeerListRequest {},
            PeerListOutcome
        );
        if let PeerListOutcome::Ok(list) = &outcome {
            let labels = list
                .peers
                .iter()
                .map(|peer| (peer.device_public_key.clone(), peer.label.clone()))
                .collect();
            self.peer_labels.send_if_modified(|current| {
                if *current == labels {
                    return false;
                }
                *current = labels;
                true
            });
        }
        outcome
    }
    pub async fn catalog_snapshot(&self) -> CatalogSnapshotOutcome {
        call!(
            self,
            Mapping::Unreachable,
            CatalogSnapshot,
            crate::CatalogSnapshotRequest {},
            CatalogSnapshotOutcome
        )
    }
    pub async fn local_games(&self) -> LocalGamesListOutcome {
        call!(
            self,
            Mapping::Unreachable,
            LocalGamesList,
            crate::LocalGamesListRequest {},
            LocalGamesListOutcome
        )
    }
    /// The portal bounded this read; past the deadline it is a
    /// `StatusTimeout` observation failure.
    pub async fn session_status(&self, timeout: Option<Duration>) -> SessionStatusOutcome {
        let read = async {
            call!(
                self,
                Mapping::Unreachable,
                SessionStatus,
                crate::SessionStatusRequest {},
                SessionStatusOutcome
            )
        };
        match timeout {
            None => read.await,
            Some(limit) => tokio::time::timeout(limit, read).await.unwrap_or_else(|_| {
                SessionStatusOutcome::Err(RpcFailure::new(
                    "StatusTimeout",
                    "session status timed out",
                ))
            }),
        }
    }
    pub async fn health(&self) -> HealthOutcome {
        call!(
            self,
            Mapping::Unreachable,
            Health,
            crate::HealthRequest {},
            HealthOutcome
        )
    }
    pub async fn settings_snapshot(&self) -> SettingsSnapshotOutcome {
        call!(
            self,
            Mapping::Route,
            SettingsSnapshot,
            crate::SettingsSnapshotRequest {},
            SettingsSnapshotOutcome
        )
    }
    pub async fn update_setting(
        &self,
        expected_revision: String,
        setting_id: String,
        value: String,
    ) -> SettingsUpdateOutcome {
        call!(
            self,
            Mapping::SettingWrite,
            SettingsUpdate,
            crate::SettingsUpdateRequest {
                expected_revision,
                setting_id,
                value
            },
            SettingsUpdateOutcome
        )
    }
    pub async fn set_plugin_credential(
        &self,
        plugin_id: String,
        token: String,
    ) -> SensitiveSettingOutcome {
        call!(
            self,
            Mapping::SettingWrite,
            CredentialSet,
            crate::CredentialSetRequest { plugin_id, token },
            SensitiveSettingOutcome
        )
    }
    pub async fn clear_plugin_credential(&self, plugin_id: String) -> SensitiveSettingOutcome {
        call!(
            self,
            Mapping::SettingWrite,
            CredentialClear,
            crate::CredentialClearRequest { plugin_id },
            SensitiveSettingOutcome
        )
    }
    pub async fn library_folders_snapshot(&self) -> LibraryFoldersSnapshotOutcome {
        call!(
            self,
            Mapping::Unreachable,
            LibraryFoldersSnapshot,
            crate::LibraryFoldersSnapshotRequest {},
            LibraryFoldersSnapshotOutcome
        )
    }
    pub async fn remove_library_folder(&self, folder: String) -> LibraryFoldersSnapshotOutcome {
        call!(
            self,
            Mapping::Unreachable,
            LibraryFolderRemove,
            crate::LibraryFolderRemoveRequest { folder },
            LibraryFoldersSnapshotOutcome
        )
    }
    pub async fn rescan_library_folders(&self) -> LibraryFoldersSnapshotOutcome {
        call!(
            self,
            Mapping::Unreachable,
            LibraryFoldersRescan,
            crate::LibraryFoldersRescanRequest {},
            LibraryFoldersSnapshotOutcome
        )
    }
    pub async fn identity_status(&self) -> IdentityStatusOutcome {
        call!(
            self,
            Mapping::Route,
            IdentityStatus,
            crate::IdentityStatusRequest {},
            IdentityStatusOutcome
        )
    }
    pub async fn switch_identity_to_nip46(
        &self,
        bunker_uri: String,
        data_disposition: crate::IdentityDataDisposition,
        trust_loss_confirmed: bool,
    ) -> IdentitySwitchOutcome {
        call!(
            self,
            Mapping::Route,
            IdentityNip46Switch,
            crate::IdentityNip46SwitchRequest {
                bunker_uri,
                data_disposition,
                trust_loss_confirmed
            },
            IdentitySwitchOutcome
        )
    }
    pub async fn owner_binding_snapshot(&self) -> OwnerBindingOutcome {
        call!(
            self,
            Mapping::Route,
            OwnerBindingSnapshot,
            crate::OwnerBindingRequest {},
            OwnerBindingOutcome
        )
    }
    pub async fn start_owner_binding(&self) -> OwnerBindingOutcome {
        call!(
            self,
            Mapping::Route,
            OwnerBindingStart,
            crate::OwnerBindingRequest {},
            OwnerBindingOutcome
        )
    }
    pub async fn session_reserve(&self, game_id: String) -> SessionReserveOutcome {
        call!(
            self,
            Mapping::Route,
            SessionReserve,
            crate::SessionReserveRequest { game_id },
            SessionReserveOutcome
        )
    }
    pub async fn session_start(
        &self,
        game_id: String,
        expected_launch_id: String,
        runner_id: Option<String>,
        launch: Option<crate::launch_settings::LaunchOverride>,
    ) -> SelectedGameLaunchOutcome {
        call!(
            self,
            Mapping::Route,
            SessionStart,
            crate::SessionStartRequest {
                game_id,
                expected_launch_id,
                runner_id,
                launch,
            },
            SelectedGameLaunchOutcome
        )
    }
    pub async fn session_cancel(&self, expected_launch_id: String) -> SessionEndOutcome {
        call!(
            self,
            Mapping::Route,
            SessionCancel,
            crate::SessionCancelRequest { expected_launch_id },
            SessionEndOutcome
        )
    }
    pub async fn session_prepare(
        &self,
        game_id: String,
        host: Option<String>,
        launch: Option<crate::launch_settings::LaunchOverride>,
    ) -> SelectedGameLaunchOutcome {
        call!(
            self,
            Mapping::Unreachable,
            SessionPrepare,
            crate::SessionPrepareRequest {
                game_id,
                host,
                viewer_display: None,
                launch,
            },
            SelectedGameLaunchOutcome
        )
    }
    /// A streamed game with the runner the person chose on its holder.
    pub async fn selected_game_launch(
        &self,
        game_id: String,
        runner_id: String,
        host: Option<String>,
        launch: Option<crate::launch_settings::LaunchOverride>,
    ) -> SelectedGameLaunchOutcome {
        call!(
            self,
            Mapping::Unreachable,
            SelectedGameLaunch,
            crate::game_routes::SelectedGameLaunchRequest {
                game_id,
                runner_id,
                launch,
                holder: host,
            },
            SelectedGameLaunchOutcome
        )
    }
    pub async fn session_end(&self, expected_launch_id: String) -> SessionEndOutcome {
        call!(
            self,
            Mapping::Unreachable,
            SessionEnd,
            crate::SessionEndRequest {
                force: None,
                expected_launch_id: Some(expected_launch_id)
            },
            SessionEndOutcome
        )
    }
    pub async fn session_resume(&self, expected_launch_id: String) -> SessionTransitionOutcome {
        call!(
            self,
            Mapping::Unreachable,
            SessionResume,
            crate::SessionResumeRequest {
                expected_launch_id: Some(expected_launch_id)
            },
            SessionTransitionOutcome
        )
    }
    pub async fn network_status(&self) -> network::NetworkStatusOutcome {
        use network::NetworkStatusOutcome;
        call!(
            self,
            Mapping::Unreachable,
            NetworkStatus,
            network::NetworkStatusRequest {},
            NetworkStatusOutcome
        )
    }
    pub async fn scan_wifi(&self) -> network::NetworkStatusOutcome {
        use network::NetworkStatusOutcome;
        call!(
            self,
            Mapping::Unreachable,
            WifiScan,
            network::WifiScanRequest {},
            NetworkStatusOutcome
        )
    }
    pub async fn connect_wifi(
        &self,
        network_id: String,
        password: Option<String>,
    ) -> network::NetworkStatusOutcome {
        use network::NetworkStatusOutcome;
        call!(
            self,
            Mapping::Unreachable,
            WifiConnect,
            network::WifiConnectRequest {
                network_id,
                password
            },
            NetworkStatusOutcome
        )
    }
    pub async fn connect_hidden_wifi(
        &self,
        ssid: String,
        password: Option<String>,
    ) -> network::NetworkStatusOutcome {
        use network::NetworkStatusOutcome;
        call!(
            self,
            Mapping::Unreachable,
            WifiConnectHidden,
            network::WifiConnectHiddenRequest { ssid, password },
            NetworkStatusOutcome
        )
    }
    pub async fn onboarding_status(&self) -> onboarding::OnboardingStatusOutcome {
        use onboarding::OnboardingStatusOutcome;
        call!(
            self,
            Mapping::Unreachable,
            OnboardingStatus,
            onboarding::OnboardingStatusRequest {},
            OnboardingStatusOutcome
        )
    }
    pub async fn finish_onboarding(&self) -> onboarding::OnboardingStatusOutcome {
        use onboarding::OnboardingStatusOutcome;
        call!(
            self,
            Mapping::Unreachable,
            OnboardingFinish,
            onboarding::OnboardingFinishRequest {},
            OnboardingStatusOutcome
        )
    }
    pub async fn restart_onboarding(&self) -> onboarding::OnboardingStatusOutcome {
        use onboarding::OnboardingStatusOutcome;
        call!(
            self,
            Mapping::Unreachable,
            OnboardingRestart,
            onboarding::OnboardingRestartRequest {},
            OnboardingStatusOutcome
        )
    }
    pub async fn plugin_repositories(&self) -> PluginRepositoriesOutcome {
        call!(
            self,
            Mapping::Route,
            PluginRepositories,
            plugin_admin::PluginRepositoriesRequest {},
            PluginRepositoriesOutcome
        )
    }
    pub async fn set_plugin_enabled(&self, id: String, enabled: bool) -> PluginChangeOutcome {
        call!(
            self,
            Mapping::Route,
            PluginSetEnabled,
            plugin_admin::PluginSetEnabledRequest { id, enabled },
            PluginChangeOutcome
        )
    }

    pub async fn acquisition_status(
        &self,
        game_id: Option<String>,
        runner_id: Option<String>,
    ) -> AcquisitionOutcome {
        call!(
            self,
            Mapping::Unreachable,
            AcquisitionStatus,
            acquisition::AcquisitionStatusRequest { game_id, runner_id },
            AcquisitionOutcome
        )
    }
    pub async fn acquisition_start(&self, artifact_ids: Vec<String>) -> AcquisitionOutcome {
        call!(
            self,
            Mapping::Unreachable,
            AcquisitionStart,
            acquisition::AcquisitionStartRequest { artifact_ids },
            AcquisitionOutcome
        )
    }
    pub async fn acquisition_cancel(&self, artifact_id: String) -> AcquisitionOutcome {
        call!(
            self,
            Mapping::Unreachable,
            AcquisitionCancel,
            acquisition::AcquisitionCancelRequest { artifact_id },
            AcquisitionOutcome
        )
    }
    pub async fn acquisition_download(&self, game_id: String) -> AcquisitionOutcome {
        call!(
            self,
            Mapping::Unreachable,
            AcquisitionDownload,
            acquisition::AcquisitionDownloadRequest { game_id },
            AcquisitionOutcome
        )
    }
    pub async fn acquisition_remove(&self, game_id: String) -> AcquisitionOutcome {
        call!(
            self,
            Mapping::Unreachable,
            AcquisitionRemove,
            acquisition::AcquisitionRemoveRequest { game_id },
            AcquisitionOutcome
        )
    }

    /// The portal mapped any refusal of these to its own Unavailable failure.
    pub async fn session_controls(&self, launch_id: String) -> crate::SessionControlsOutcome {
        use crate::{SessionControlFailure, SessionControlFailureReason, SessionControlsOutcome};
        match (self.send)(RpcRequest::SessionControls(crate::SessionControlsRequest {
            launch_id,
        }))
        .await
        {
            Ok(RpcResponse::SessionControls(outcome)) => outcome,
            _ => SessionControlsOutcome::Err(SessionControlFailure {
                reason: SessionControlFailureReason::Unavailable,
                message: "Gameplay controls are unavailable right now.".into(),
            }),
        }
    }
    pub async fn invoke_session_control(
        &self,
        launch_id: String,
        control_id: String,
        value: Option<crate::SessionControlValue>,
    ) -> crate::SessionControlInvokeOutcome {
        use crate::{
            SessionControlFailure, SessionControlFailureReason, SessionControlInvokeOutcome,
        };
        match (self.send)(RpcRequest::SessionControlInvoke(
            crate::SessionControlInvokeRequest {
                launch_id,
                control_id,
                value,
            },
        ))
        .await
        {
            Ok(RpcResponse::SessionControlInvoke(outcome)) => outcome,
            _ => SessionControlInvokeOutcome::Err(SessionControlFailure {
                reason: SessionControlFailureReason::Unavailable,
                message: "That gameplay action did not answer.".into(),
            }),
        }
    }

    pub async fn surface_displays(
        &self,
        panes: Option<korri_surface_treaty::SurfacePackagePanes>,
        overlay: bool,
        launch_id: Option<String>,
        check: bool,
    ) -> crate::host::display_placement::SurfaceDisplaysOutcome {
        use crate::host::display_placement::{SurfaceDisplaysOutcome, SurfaceDisplaysRequest};
        call!(
            self,
            Mapping::Unreachable,
            SurfaceDisplays,
            SurfaceDisplaysRequest {
                panes,
                overlay,
                launch_id,
                check
            },
            SurfaceDisplaysOutcome
        )
    }

    pub async fn session_viewer(
        &self,
        expected_launch_id: String,
        action: crate::SessionViewerAction,
    ) -> crate::SessionViewerOutcome {
        use crate::SessionViewerOutcome;
        call!(
            self,
            Mapping::Unreachable,
            SessionViewer,
            crate::SessionViewerRequest {
                expected_launch_id,
                action
            },
            SessionViewerOutcome
        )
    }

    pub async fn session_leave(&self, expected_launch_id: String) -> SessionTransitionOutcome {
        call!(
            self,
            Mapping::Unreachable,
            SessionLeave,
            crate::SessionLeaveRequest {
                expected_launch_id: Some(expected_launch_id)
            },
            SessionTransitionOutcome
        )
    }
}
