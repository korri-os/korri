//! Authority of the local surface host (the shell; Android's WebView) for
//! `/rpc` and the native-input socket.

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};

use crate::RpcRequest;
use subtle::ConstantTimeEq;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceHostPermission {
    Full,
    ReadOnly,
    LocalSessions,
}

impl SurfaceHostPermission {
    fn permits(self, request: &RpcRequest) -> bool {
        let initial_read = match request {
            RpcRequest::SessionEvents(_) | RpcRequest::SessionStreamPlay(_) | RpcRequest::SessionNetplay(_) => false,
            // Peer-only: a holder answers other devices' installs (ADR 0092).
            RpcRequest::InstallManifest(_) | RpcRequest::InstallPiece(_) => false,
            RpcRequest::SaveHeads(_)
            | RpcRequest::SaveRecords(_)
            | RpcRequest::SaveInUse(_)
            | RpcRequest::SaveObject(_) => false,
            // The surface host checks each effect it performs against this
            // same permission (`surface_hub_for`); the surface's own reads,
            // window, focus and preferences need none beyond the shell's.
            RpcRequest::SurfaceModel(_)
            | RpcRequest::SurfaceRequest(_)
            | RpcRequest::SurfacePreferences(_)
            | RpcRequest::SurfaceDeclare(_) => true,
            // An image the model the surface may read names (`coverArtUrl`).
            RpcRequest::GameAssetObject(_) => true,
            RpcRequest::InvitesList(_) | RpcRequest::SavesStatus(_)
            | RpcRequest::SavesHistory(_)
            | RpcRequest::NetworkStatus(_)
            | RpcRequest::OnboardingStatus(_)
            | RpcRequest::LaunchSettingsSnapshot(_)
            | RpcRequest::GameRoutes(_)
            | RpcRequest::CatalogSnapshot(_)
            | RpcRequest::Health(_)
            | RpcRequest::LocalGamesList(_)
            | RpcRequest::SettingsSnapshot(_)
            | RpcRequest::IdentityStatus(_)
            | RpcRequest::OwnerBindingSnapshot(_)
            | RpcRequest::AttentionList(_)
            | RpcRequest::LibraryFoldersSnapshot(_)
            | RpcRequest::PeerList(_)
            | RpcRequest::AcquisitionStatus(_)
            | RpcRequest::AcquisitionProviders(_)
            | RpcRequest::AcquisitionAcquireStatus(_)
            | RpcRequest::SessionStatus(_)
            | RpcRequest::SessionControls(_)
            | RpcRequest::PluginRepositories(_) => true,
            RpcRequest::InvitesNetplay(_) | RpcRequest::InvitesStreamPlay(_) | RpcRequest::InvitesDismiss(_) | RpcRequest::SavesChoose(_)
            | RpcRequest::SavesRestore(_)
            | RpcRequest::SavesCheck(_)
            | RpcRequest::LudusaviLocations(_)
            | RpcRequest::LibraryPaths(_)
            | RpcRequest::LibraryProgram(_)
            | RpcRequest::WifiScan(_)
            | RpcRequest::WifiConnect(_)
            | RpcRequest::WifiConnectHidden(_)
            | RpcRequest::OnboardingFinish(_)
            | RpcRequest::OnboardingRestart(_)
            | RpcRequest::LaunchSettingsSet(_)
            | RpcRequest::LaunchProfileSave(_)
            | RpcRequest::LaunchProfileRemove(_)
            | RpcRequest::LaunchProfileSelect(_)
            | RpcRequest::SelectedGameLaunch(_)
            | RpcRequest::AcquisitionStart(_)
            | RpcRequest::AcquisitionDownload(_)
            | RpcRequest::AcquisitionCancel(_)
            | RpcRequest::AcquisitionRemove(_)
            // Search and details reach the network; acquire writes a game.
            | RpcRequest::AcquisitionSearch(_)
            | RpcRequest::AcquisitionDetails(_)
            | RpcRequest::AcquisitionAcquire(_)
            | RpcRequest::AcquisitionAcquireCancel(_)
            | RpcRequest::SessionReserve(_)
            | RpcRequest::SessionStart(_)
            | RpcRequest::SessionCancel(_)
            | RpcRequest::MoonlightCertificateAttest(_)
            | RpcRequest::MoonlightCertificateProvision(_)
            | RpcRequest::MoonlightCertificateRevoke(_)
            | RpcRequest::DisplayWake(_)
            | RpcRequest::DisplayIdle(_)
            | RpcRequest::SurfaceDisplays(_)
            | RpcRequest::SessionPrepare(_)
            | RpcRequest::SessionControlInvoke(_)
            | RpcRequest::SessionEnd(_)
            | RpcRequest::SessionLeave(_)
            | RpcRequest::WatchingLeave(_)
            | RpcRequest::SessionResume(_)
            | RpcRequest::SessionViewer(_)
            | RpcRequest::SourceStatus(_)
            | RpcRequest::LibraryFolderAdd(_)
            | RpcRequest::LibraryFolderChange(_)
            | RpcRequest::AttentionAssign(_)
            | RpcRequest::AttentionIgnore(_)
            | RpcRequest::LibraryFolderRemove(_)
            | RpcRequest::LibraryFoldersRescan(_)
            | RpcRequest::SettingsUpdate(_)
            | RpcRequest::OwnerBindingStart(_)
            | RpcRequest::IdentityWordsSwitch(_)
            | RpcRequest::IdentityNip46Switch(_)
            // Recovery words: no surface shows them yet.
            | RpcRequest::OnboardingRecoveryWords(_)
            | RpcRequest::OnboardingConfirmWords(_)
            // A join shows a secret code, binds this device or vouches.
            | RpcRequest::JoinStart(_)
            | RpcRequest::JoinEnter(_)
            | RpcRequest::JoinStatus(_)
            | RpcRequest::JoinAccept(_)
            // Catalog and inspect fetch over the network and import into the
            // store as root; they need the full shell permission.
            | RpcRequest::PluginRepositoryAdd(_)
            | RpcRequest::PluginRepositoryRemove(_)
            | RpcRequest::PluginCatalog(_)
            | RpcRequest::PluginInspect(_)
            | RpcRequest::PluginInstall(_)
            | RpcRequest::PluginUpdate(_)
            | RpcRequest::PluginPublishers(_)
            | RpcRequest::PluginTrustPublisher(_)
            | RpcRequest::PluginRevokePublisher(_)
            | RpcRequest::PluginArchiveBegin(_)
            | RpcRequest::PluginArchiveChunk(_)
            | RpcRequest::PluginArchiveFinish(_)
            | RpcRequest::PluginArchiveInspect(_)
            | RpcRequest::PluginArchiveInstall(_)
            | RpcRequest::PluginSetEnabled(_)
            | RpcRequest::SessionViewerDisplay(_)
            | RpcRequest::SessionViewerResize(_)
            | RpcRequest::DisplaySwap(_)
            | RpcRequest::CompanionPower(_) => false,
            // A plugin's secret is a write the device shell may make (below).
            RpcRequest::CredentialSet(_) | RpcRequest::CredentialClear(_) => false,
            // ADR 0121: surfaces do not call the AI interface yet.
            RpcRequest::AiAsk(_) => false,
            RpcRequest::SaveDetection(_) => false,
        };
        match self {
            Self::Full => true,
            Self::ReadOnly => initial_read,
            Self::LocalSessions => {
                initial_read
                    || match request {
                        // The host is a device label, not an endpoint origin.
                        // Use the same bounds as federation endpoint labels.
                        RpcRequest::SessionPrepare(request) => request.host.as_deref().is_none_or(|host| {
                            !host.trim().is_empty() && host.len() <= 256 && !host.chars().any(char::is_control)
                        }),
                        RpcRequest::SurfaceDisplays(_) | RpcRequest::InvitesNetplay(_) | RpcRequest::InvitesStreamPlay(_) | RpcRequest::InvitesDismiss(_) => true,
                        RpcRequest::SettingsUpdate(request) => {
                            request.setting_id == crate::config::settings::PLAYER_COUNT_SETTING_ID
                                || request.setting_id == crate::stream_play::person_name::SETTING_ID
                        }
                        // The existing stop contract has no peer selector. The host
                        // executor enforces expectedLaunchId before changing a session.
                        RpcRequest::SavesChoose(_)
                        | RpcRequest::SavesRestore(_)
                        | RpcRequest::SavesCheck(_)
                        | RpcRequest::SessionEnd(_)
                        | RpcRequest::SessionLeave(_)
                        | RpcRequest::WatchingLeave(_)
                        | RpcRequest::SessionResume(_)
            | RpcRequest::SessionViewer(_)
                        | RpcRequest::SessionControlInvoke(_)
                        | RpcRequest::SelectedGameLaunch(_)
                        | RpcRequest::AcquisitionStart(_)
                        | RpcRequest::AcquisitionDownload(_)
                        | RpcRequest::AcquisitionCancel(_)
                        | RpcRequest::AcquisitionRemove(_)
                        | RpcRequest::AcquisitionSearch(_)
                        | RpcRequest::AcquisitionDetails(_)
                        | RpcRequest::AcquisitionAcquire(_)
                        | RpcRequest::AcquisitionAcquireCancel(_)
                        | RpcRequest::SessionReserve(_)
                        | RpcRequest::SessionStart(_)
                        | RpcRequest::SessionCancel(_)
                        // The shell on this device edits launch settings; values are percents and profile names, applied by limitsd's own checks.
                        | RpcRequest::LaunchSettingsSet(_)
                        | RpcRequest::LaunchProfileSave(_)
                        | RpcRequest::LaunchProfileRemove(_)
                        | RpcRequest::LaunchProfileSelect(_)
                        // The shell on this device drives first-boot setup and Settings Wi-Fi.
                        // NetworkManager polkit limits korrid to three actions.
                        | RpcRequest::WifiScan(_)
                        | RpcRequest::WifiConnect(_)
                        | RpcRequest::WifiConnectHidden(_)
                        | RpcRequest::OnboardingFinish(_)
                        | RpcRequest::OnboardingRestart(_) => true,
                        // ADR 0034, "Entry": a person enters a plugin's
                        // secret in the plugin's own row on the device. The
                        // shell can replace or clear a secret. It can never
                        // read one: every answer is a status.
                        RpcRequest::CredentialSet(_) | RpcRequest::CredentialClear(_) => true,
                        _ => false,
                    }
            }
        }
    }
}

/// Configuration from the existing token and surface host origin producers. The
/// capability is intentionally absent from Debug output and wire serialization.
#[derive(Clone)]
pub struct SurfaceHostAccess {
    capability: String,
    allowed_origins: Vec<HeaderValue>,
    permission: SurfaceHostPermission,
}

impl SurfaceHostAccess {
    pub fn new(capability: &str, allowed_origin: &str, permission: SurfaceHostPermission) -> Self {
        assert!(
            !capability.is_empty(),
            "surface host capability must not be empty"
        );
        let origin: HeaderValue = allowed_origin
            .parse()
            .expect("allowed surface host origin must be a valid header value");
        Self {
            capability: capability.into(),
            allowed_origins: vec![origin],
            permission,
        }
    }

    /// Process-local caller binding only. Never serialize or log this value.
    pub(crate) fn reservation_caller(&self) -> &str {
        &self.capability
    }

    pub(crate) fn allowed_origins(&self) -> &[HeaderValue] {
        &self.allowed_origins
    }

    /// Permission check for an already authenticated local surface host caller.
    /// This is not a substitute for bearer and origin validation.
    pub(crate) fn permits(&self, request: &RpcRequest) -> bool {
        self.permission.permits(request)
    }

    /// Surface host sockets require exactly one allowed Origin before upgrading.
    /// RPC retains its separate allowance for native callers without Origin.
    pub(crate) fn authorize_socket_origin(&self, headers: &HeaderMap) -> Result<(), StatusCode> {
        let mut origins = headers.get_all(header::ORIGIN).iter();
        if origins
            .next()
            .is_some_and(|origin| self.allowed_origins.contains(origin))
            && origins.next().is_none()
        {
            Ok(())
        } else {
            Err(StatusCode::FORBIDDEN)
        }
    }

    /// Same representation as Authorization, supplied in the first WS text frame.
    /// Never include the submitted value in an error or diagnostic.
    pub(crate) fn authorize_bearer(&self, bearer: &str) -> Result<(), StatusCode> {
        let supplied = bearer.strip_prefix("Bearer ").unwrap_or("");
        if bool::from(supplied.as_bytes().ct_eq(self.capability.as_bytes())) {
            Ok(())
        } else {
            Err(StatusCode::UNAUTHORIZED)
        }
    }

    pub(crate) fn authorize(
        &self,
        headers: &HeaderMap,
        request: &RpcRequest,
    ) -> Result<(), StatusCode> {
        let mut authorizations = headers.get_all(header::AUTHORIZATION).iter();
        let bearer = authorizations
            .next()
            .and_then(|value| value.to_str().ok())
            .ok_or(StatusCode::UNAUTHORIZED)?;
        self.authorize_bearer(bearer)?;
        if authorizations.next().is_some() {
            return Err(StatusCode::UNAUTHORIZED);
        }
        // CORS alone hides a response; it does not prevent a request's effects.
        // A native caller can omit Origin, but must still possess the token.
        let mut origins = headers.get_all(header::ORIGIN).iter();
        if let Some(origin) = origins.next() {
            if !self.allowed_origins.contains(origin) || origins.next().is_some() {
                return Err(StatusCode::FORBIDDEN);
            }
        }
        if !self.permits(request) {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::Request,
        Router,
    };
    use serde_json::{json, Value};
    use std::{
        net::UdpSocket,
        sync::{Arc, Mutex},
        thread,
        time::Duration,
    };
    use tower::ServiceExt;

    #[test]
    fn owner_binding_requires_full_shell_authority_but_status_is_readable() {
        let read: RpcRequest = serde_json::from_value(
            json!({"_tag":"system.identity.owner-binding.snapshot","payload":{}}),
        )
        .unwrap();
        let start: RpcRequest = serde_json::from_value(
            json!({"_tag":"system.identity.owner-binding.start","payload":{}}),
        )
        .unwrap();
        for permission in [
            SurfaceHostPermission::ReadOnly,
            SurfaceHostPermission::LocalSessions,
        ] {
            assert!(permission.permits(&read));
            assert!(!permission.permits(&start));
        }
        assert!(SurfaceHostPermission::Full.permits(&start));
    }

    #[test]
    fn every_surface_host_may_read_the_images_its_model_names() {
        let image: RpcRequest = serde_json::from_value(json!({
            "_tag": "app.game-assets.object",
            "payload": {"assetId": format!("{}.png", "a".repeat(64))},
        }))
        .unwrap();
        for permission in [
            SurfaceHostPermission::Full,
            SurfaceHostPermission::ReadOnly,
            SurfaceHostPermission::LocalSessions,
        ] {
            assert!(permission.permits(&image));
        }
        // The request names an asset id and nothing else.
        assert!(serde_json::from_value::<RpcRequest>(json!({
            "_tag": "app.game-assets.object",
            "payload": {"assetId": "a.png", "path": "/etc/passwd"},
        }))
        .is_err());
    }

    const TOKEN: &str = "shell-test-token";
    const ORIGIN: &str = "http://127.0.0.1:8099";

    #[test]
    fn bearer_requires_an_exact_token() {
        let access = SurfaceHostAccess::new(TOKEN, ORIGIN, SurfaceHostPermission::Full);
        assert_eq!(access.authorize_bearer(&format!("Bearer {TOKEN}")), Ok(()));
        for value in [
            "".to_owned(),
            TOKEN.into(),
            format!("bearer {TOKEN}"),
            format!("Bearer x{TOKEN}"),
            format!("Bearer {}", &TOKEN[..TOKEN.len() - 1]),
            format!("Bearer {}x", &TOKEN[..TOKEN.len() - 1]),
            format!("Bearer é{TOKEN}"),
        ] {
            assert_eq!(
                access.authorize_bearer(&value),
                Err(StatusCode::UNAUTHORIZED)
            );
        }
    }

    #[test]
    fn rpc_native_origin_remains_optional_but_socket_origin_is_required() {
        let access = SurfaceHostAccess::new(TOKEN, ORIGIN, SurfaceHostPermission::ReadOnly);
        let request = RpcRequest::Health(crate::HealthRequest {});
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {TOKEN}").parse().unwrap(),
        );
        assert_eq!(access.authorize(&headers, &request), Ok(()));
        assert_eq!(
            access.authorize_socket_origin(&headers),
            Err(StatusCode::FORBIDDEN)
        );
        headers.insert(header::ORIGIN, ORIGIN.parse().unwrap());
        assert_eq!(access.authorize_socket_origin(&headers), Ok(()));
        headers.insert(header::ORIGIN, "https://foreign.example".parse().unwrap());
        assert_eq!(
            access.authorize(&headers, &request),
            Err(StatusCode::FORBIDDEN)
        );
    }

    #[test]
    fn local_sessions_allow_local_or_peer_prepare_and_exact_session_controls() {
        let longest_label = "x".repeat(256);
        let oversized_label = "x".repeat(257);
        for (host, allowed) in [
            (None, true),
            (Some("peer"), true),
            (Some("rg353m"), true),
            (Some(longest_label.as_str()), true),
            (Some(""), false),
            (Some(" "), false),
            (Some("peer\n"), false),
            (Some(oversized_label.as_str()), false),
        ] {
            let request = RpcRequest::SessionPrepare(crate::SessionPrepareRequest {
                viewer_display: None,
                game_id: "neverball".into(),
                host: host.map(str::to_owned),
                launch: None,
            });
            assert_eq!(
                SurfaceHostPermission::LocalSessions.permits(&request),
                allowed,
                "host={host:?}"
            );
            assert!(!SurfaceHostPermission::ReadOnly.permits(&request));
            assert!(SurfaceHostPermission::Full.permits(&request));
        }
        // Stop has no host selector; the host executor requires an exact launch ID.
        let stop = RpcRequest::SessionEnd(crate::SessionEndRequest {
            force: Some(true),
            expected_launch_id: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
        });
        assert!(SurfaceHostPermission::LocalSessions.permits(&stop));
        assert!(!SurfaceHostPermission::ReadOnly.permits(&stop));
        assert!(SurfaceHostPermission::Full.permits(&stop));

        for request in [
            RpcRequest::SessionLeave(crate::SessionLeaveRequest {
                expected_launch_id: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
            }),
            RpcRequest::SessionResume(crate::SessionResumeRequest {
                expected_launch_id: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
            }),
            RpcRequest::SessionControlInvoke(crate::SessionControlInvokeRequest {
                launch_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                control_id: "@korri:mgba/open-menu".into(),
                value: None,
            }),
        ] {
            assert!(SurfaceHostPermission::LocalSessions.permits(&request));
            assert!(!SurfaceHostPermission::ReadOnly.permits(&request));
            assert!(SurfaceHostPermission::Full.permits(&request));
        }
    }

    #[test]
    fn attention_reads_do_not_grant_discovery_mutation_permission() {
        let list = RpcRequest::AttentionList(crate::AttentionListRequest {});
        assert!(SurfaceHostPermission::ReadOnly.permits(&list));
        assert!(SurfaceHostPermission::LocalSessions.permits(&list));
        for request in [
            RpcRequest::LibraryFolderAdd(crate::LibraryFolderAddRequest {
                receipt: "receipt".into(),
                system: "gb".into(),
            }),
            RpcRequest::LibraryFolderChange(crate::LibraryFolderChangeRequest {
                folder: "gb".into(),
                system: "gbc".into(),
            }),
            RpcRequest::LibraryFolderRemove(crate::LibraryFolderRemoveRequest {
                folder: "gb".into(),
            }),
            RpcRequest::AttentionAssign(crate::AttentionAssignRequest {
                item: "id".into(),
                system: "gb".into(),
            }),
            RpcRequest::AttentionIgnore(crate::AttentionIgnoreRequest { item: "id".into() }),
        ] {
            assert!(SurfaceHostPermission::Full.permits(&request));
            assert!(!SurfaceHostPermission::ReadOnly.permits(&request));
            assert!(!SurfaceHostPermission::LocalSessions.permits(&request));
        }
    }

    #[test]
    fn local_sessions_authorize_wifi_and_onboarding_without_full_admin_access() {
        let local = SurfaceHostAccess::new(TOKEN, ORIGIN, SurfaceHostPermission::LocalSessions);
        let read_only = SurfaceHostAccess::new(TOKEN, ORIGIN, SurfaceHostPermission::ReadOnly);
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {TOKEN}").parse().unwrap(),
        );
        headers.insert(header::ORIGIN, ORIGIN.parse().unwrap());
        for (tag, payload) in [
            ("system.wifi.scan", json!({})),
            (
                "system.wifi.connect",
                json!({"networkId":"ap", "password":"test-passphrase"}),
            ),
            (
                "system.wifi.connectHidden",
                json!({"ssid":"Hidden", "password":"test-passphrase"}),
            ),
            ("system.onboarding.finish", json!({})),
            ("system.onboarding.restart", json!({})),
        ] {
            let request: RpcRequest =
                serde_json::from_value(json!({"_tag":tag,"payload":payload})).unwrap();
            assert_eq!(local.authorize(&headers, &request), Ok(()), "{tag}");
            assert_eq!(
                read_only.authorize(&headers, &request),
                Err(StatusCode::FORBIDDEN),
                "{tag}"
            );
            let mut foreign = headers.clone();
            foreign.insert(header::ORIGIN, "https://foreign.example".parse().unwrap());
            assert_eq!(
                local.authorize(&foreign, &request),
                Err(StatusCode::FORBIDDEN),
                "{tag}"
            );
            let mut missing = headers.clone();
            missing.remove(header::AUTHORIZATION);
            assert_eq!(
                local.authorize(&missing, &request),
                Err(StatusCode::UNAUTHORIZED),
                "{tag}"
            );
        }
        for tag in ["system.network.status", "system.onboarding.status"] {
            let request: RpcRequest =
                serde_json::from_value(json!({"_tag":tag,"payload":{}})).unwrap();
            assert_eq!(read_only.authorize(&headers, &request), Ok(()));
        }
        let admin_write =
            RpcRequest::PluginSetEnabled(crate::plugin_admin::PluginSetEnabledRequest {
                id: "@korri:steamgriddb".into(),
                enabled: true,
            });
        assert_eq!(
            local.authorize(&headers, &admin_write),
            Err(StatusCode::FORBIDDEN)
        );
        // ADR 0034: the device shell may set and clear a plugin's secret. A
        // read-only shell may not.
        for secret_write in [
            RpcRequest::CredentialSet(crate::CredentialSetRequest {
                plugin_id: "@korri:steamgriddb".into(),
                name: "api-key".into(),
                token: "test-token".into(),
            }),
            RpcRequest::CredentialClear(crate::CredentialClearRequest {
                plugin_id: "@korri:steamgriddb".into(),
                name: "api-key".into(),
            }),
        ] {
            assert_eq!(local.authorize(&headers, &secret_write), Ok(()));
            assert_eq!(
                read_only.authorize(&headers, &secret_write),
                Err(StatusCode::FORBIDDEN)
            );
            assert!(SurfaceHostPermission::Full.permits(&secret_write));
            assert!(SurfaceHostPermission::LocalSessions.permits(&secret_write));
            assert!(!SurfaceHostPermission::ReadOnly.permits(&secret_write));
        }
    }

    #[test]
    fn peer_list_reads_authenticated_peer_state_under_every_permission() {
        // The handler only reads the federation directory, and authorization
        // already limits it to the owner's own devices.
        let request = RpcRequest::PeerList(crate::PeerListRequest {});
        assert!(SurfaceHostPermission::ReadOnly.permits(&request));
        assert!(SurfaceHostPermission::LocalSessions.permits(&request));
        assert!(SurfaceHostPermission::Full.permits(&request));
    }

    #[test]
    fn local_sessions_reject_duplicate_authorization_and_origin_headers() {
        let access = SurfaceHostAccess::new(TOKEN, ORIGIN, SurfaceHostPermission::LocalSessions);
        let request = RpcRequest::SessionPrepare(crate::SessionPrepareRequest {
            viewer_display: None,
            game_id: "neverball".into(),
            host: None,
            launch: None,
        });
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {TOKEN}").parse().unwrap(),
        );
        headers.insert(header::ORIGIN, ORIGIN.parse().unwrap());
        assert_eq!(access.authorize(&headers, &request), Ok(()));
        let mut duplicate = headers.clone();
        duplicate.append(
            header::AUTHORIZATION,
            headers[header::AUTHORIZATION].clone(),
        );
        assert_eq!(
            access.authorize(&duplicate, &request),
            Err(StatusCode::UNAUTHORIZED)
        );
        for origin in [ORIGIN, "https://foreign.example"] {
            let mut duplicate = headers.clone();
            duplicate.append(header::ORIGIN, origin.parse().unwrap());
            assert_eq!(
                access.authorize(&duplicate, &request),
                Err(StatusCode::FORBIDDEN)
            );
        }
    }

    async fn rpc(app: &Router, method: &str, payload: Value) -> Value {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/rpc")
                    .extension(axum::extract::ConnectInfo(
                        "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
                    ))
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
                    .header(header::ORIGIN, ORIGIN)
                    .body(Body::from(
                        json!({"_tag":method,"payload":payload}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{method}");
        serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap()
    }

    #[derive(Debug)]
    struct InMemoryCompositor {
        tree: Mutex<Value>,
    }

    impl crate::host::CompositorControl for InMemoryCompositor {
        fn command(&self, command: &str) -> Result<(), String> {
            let (node_id, opacity) = command
                .strip_prefix("[con_id=")
                .and_then(|command| command.split_once("] opacity "))
                .ok_or("unsupported compositor command")?;
            let node_id = node_id.parse::<i64>().map_err(|_| "invalid node id")?;
            let opacity = match opacity {
                "0.4" => 0.4,
                "1" => 1.0,
                _ => return Err("unsupported opacity".into()),
            };
            let mut tree = self.tree.lock().unwrap();
            let window = tree["nodes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|node| node["id"] == node_id)
                .ok_or("window no longer exists")?;
            window["opacity"] = json!(opacity);
            Ok(())
        }

        fn tree(&self) -> Result<String, String> {
            Ok(self.tree.lock().unwrap().to_string())
        }

        fn focus(&self, node_id: i64) -> Result<(), String> {
            let mut tree = self.tree.lock().unwrap();
            let nodes = tree["nodes"].as_array_mut().unwrap();
            if !nodes.iter().any(|node| node["id"] == node_id) {
                return Err("window no longer exists".into());
            }
            for node in nodes {
                node["focused"] = json!(node["id"] == node_id);
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn installed_routes_persist_choices_and_launch_explicit_runner_through_rpc() {
        let root = tempfile::tempdir().unwrap();
        crate::config::test_fixtures::gba(root.path());
        std::fs::create_dir(root.path().join("roms")).unwrap();
        std::fs::write(root.path().join("roms/wl4.gba"), b"rom").unwrap();
        let registry = crate::plugin_test_fixtures::installed(root.path());
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"route-device\"\ngames = []\n").unwrap();
        let private = root.path().join("private");
        let backend = Arc::new(crate::host::control::InMemoryLaunchUnitBackend::default());
        let compositor = Arc::new(InMemoryCompositor {
            tree: Mutex::new(json!({"id":1,"nodes":[
                {"id":2,"pid":4100,"app_id":"korri-shell","focused":true,"opacity":1.0},
                {"id":3,"pid":9100,"app_id":"retroarch","focused":false,"opacity":1.0}
            ]})),
        });
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let control_port = socket.local_addr().unwrap().port();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let observed_commands = Arc::clone(&commands);
        let control_backend = Arc::clone(&backend);
        let control_server = thread::spawn(move || {
            let mut quit_count = 0;
            for reply in [
                Some("GET_STATUS PLAYING gba,wl4.gba,crc32=1a2b3c4d\n"),
                None,
                Some("GET_STATUS PAUSED gba,wl4.gba,crc32=1a2b3c4d\n"),
                None,
                None,
            ] {
                let mut request = [0_u8; 128];
                let (length, peer) = socket.recv_from(&mut request).unwrap();
                let command = std::str::from_utf8(&request[..length])
                    .unwrap()
                    .trim()
                    .to_owned();
                observed_commands
                    .lock()
                    .unwrap()
                    .push(format!("{}:{command}", control_backend.thaw_count()));
                if command == "QUIT" {
                    quit_count += 1;
                    if quit_count == 2 {
                        control_backend.complete_live();
                    }
                }
                if let Some(reply) = reply {
                    socket.send_to(reply.as_bytes(), peer).unwrap();
                }
            }
        });
        let runtime = crate::host::HostRuntime::from_paths_with_backend(
            &config,
            Some(root.path().into()),
            private.clone(),
            backend.clone(),
        )
        .with_route_registry(root.path().into(), registry.clone())
        .with_retroarch_control_port(control_port)
        .with_compositor(compositor.clone())
        .with_shell_unit(Arc::new(
            crate::host::control::RecordingShellUnit::identity_only(),
        ));
        runtime.claim_save_owner();
        let person_public_key = runtime.owner_public_key().expect("verified fixture owner");
        let (app, _) = crate::secure_host_routers(
            runtime,
            &private,
            Some(SurfaceHostAccess::new(
                TOKEN,
                ORIGIN,
                SurfaceHostPermission::Full,
            )),
        );
        let game_id = crate::config::test_fixtures::GBA_ID;
        let list = rpc(&app, "app.local-games.routes", json!({"gameId":game_id})).await;
        let listed = &list["outcome"]["payload"];
        assert_eq!(
            listed["selection"],
            json!({"_tag":"Selected","runnerId":"@korri:mgba/mgba"}),
            "{list}"
        );
        assert_eq!(listed["routes"][0]["runnerId"], "@korri:mgba/mgba");
        let set = json!({"place":{"layer":{"_tag":"Game","id":game_id},"scope":{"_tag":"Any"}},"path":{"_tag":"Runner"},"value":"@missing:build/core","expectedRevision":listed["revisions"]["games"]});
        let saved = rpc(&app, "app.launch-settings.set", set.clone()).await;
        assert_eq!(saved["outcome"]["_tag"], "Ok", "{saved}");
        let saved_preferences = std::fs::read(root.path().join("catalog/library.yaml")).unwrap();
        let conflict = rpc(&app, "app.launch-settings.set", set).await;
        assert_eq!(conflict["outcome"]["payload"]["code"], "SettingsConflict");
        let list = rpc(&app, "app.local-games.routes", json!({"gameId":game_id})).await;
        assert_eq!(list["outcome"]["_tag"], "Ok", "{list}");
        assert_eq!(list["outcome"]["payload"]["selection"]["_tag"], "Selected");
        assert_eq!(
            list["outcome"]["payload"]["gameRunner"],
            "@missing:build/core"
        );
        let launch = rpc(&app, "app.local-games.launch.selected", json!({"gameId":game_id,"runnerId":"@korri:mgba/mgba","launch":{"plugin":{"@korri:mgba/mgba":{"video_vsync":false,"absent_key":1}}}})).await;
        assert_eq!(launch["outcome"]["_tag"], "Ok", "{launch}");
        assert_eq!(launch["outcome"]["payload"]["session"]["gameId"], game_id);
        let launch_id = launch["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap();
        backend.set_window_pids(launch_id, [9100].into());
        let controls = rpc(&app, "app.session.controls", json!({"launchId":launch_id})).await;
        assert_eq!(controls["outcome"]["_tag"], "Ok", "{controls}");
        assert_eq!(controls["outcome"]["payload"]["launchId"], launch_id);
        assert_eq!(
            controls["outcome"]["payload"]["groups"][0]["id"],
            "@korri:mgba"
        );
        assert_eq!(
            controls["outcome"]["payload"]["groups"][0]["controls"]
                .as_array()
                .unwrap()
                .iter()
                .map(|control| control["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["@korri:mgba/open-menu", "@korri:mgba/quit"]
        );
        let frozen = rpc(
            &app,
            "app.session.leave",
            json!({"expectedLaunchId":launch_id}),
        )
        .await;
        assert_eq!(frozen["outcome"]["_tag"], "Ok", "{frozen}");
        assert_eq!(
            compositor.tree.lock().unwrap()["nodes"][1]["opacity"],
            json!(0.4)
        );
        assert_eq!(
            compositor.tree.lock().unwrap()["nodes"][0]["opacity"],
            json!(1.0)
        );
        assert_eq!(backend.thaw_count(), 0);
        let invoked = rpc(
            &app,
            "app.session.control.invoke",
            json!({"launchId":launch_id,"controlId":"@korri:mgba/open-menu"}),
        )
        .await;
        assert_eq!(invoked["outcome"]["_tag"], "Ok", "{invoked}");
        assert_eq!(invoked["outcome"]["payload"]["launchId"], launch_id);
        assert_eq!(backend.thaw_count(), 1);
        let open_menu_still_frozen = rpc(&app, "app.session.status", json!({})).await;
        assert_eq!(
            open_menu_still_frozen["outcome"]["payload"]["active"],
            json!({"launchId":launch_id,"gameId":game_id,"personPublicKey":person_public_key,"title":"Wario Land 4","phase":"frozen","focusOwnership":"excluded","initialHandoff":"waiting"}),
            "a control executed after thaw must restore the exact frozen state"
        );
        let ignored_quit = rpc(
            &app,
            "app.session.control.invoke",
            json!({"launchId":launch_id,"controlId":"@korri:mgba/quit"}),
        )
        .await;
        assert_eq!(
            ignored_quit["outcome"]["payload"]["reason"], "Unavailable",
            "{ignored_quit}"
        );
        assert_eq!(
            backend.thaw_count(),
            2,
            "the unanswered one-way execution crossed the thaw boundary exactly once"
        );
        let still_frozen = rpc(&app, "app.session.status", json!({})).await;
        assert_eq!(
            still_frozen["outcome"]["payload"]["active"],
            json!({"launchId":launch_id,"gameId":game_id,"personPublicKey":person_public_key,"title":"Wario Land 4","phase":"frozen","focusOwnership":"excluded","initialHandoff":"waiting"})
        );
        let unknown = rpc(
            &app,
            "app.session.control.invoke",
            json!({"launchId":launch_id,"controlId":"@korri:mgba/not-declared"}),
        )
        .await;
        assert_eq!(unknown["outcome"]["payload"]["reason"], "UnknownControl");
        let stale = rpc(
            &app,
            "app.session.control.invoke",
            json!({"launchId":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","controlId":"@korri:mgba/open-menu"}),
        )
        .await;
        assert_eq!(stale["outcome"]["payload"]["reason"], "StaleSession");
        // A fresh korrid recovers the route from the live transient unit's
        // authoritative launch metadata, not from the durable session schema
        // or process-local bookkeeping.
        drop(app);
        let recovered = crate::host::HostRuntime::from_paths_with_backend(
            &config,
            Some(root.path().into()),
            private.clone(),
            backend,
        )
        .with_route_registry(root.path().into(), registry)
        .with_retroarch_control_port(control_port)
        .with_compositor(compositor.clone());
        let (app, _) = crate::secure_host_routers(
            recovered,
            &private,
            Some(SurfaceHostAccess::new(
                TOKEN,
                ORIGIN,
                SurfaceHostPermission::Full,
            )),
        );
        let recovered_controls =
            rpc(&app, "app.session.controls", json!({"launchId":launch_id})).await;
        assert_eq!(
            recovered_controls["outcome"]["_tag"], "Ok",
            "{recovered_controls}"
        );
        assert_eq!(
            recovered_controls["outcome"]["payload"]["groups"][0]["controls"][0]["id"],
            "@korri:mgba/open-menu"
        );
        let returned = rpc(
            &app,
            "app.session.resume",
            json!({"expectedLaunchId":launch_id}),
        )
        .await;
        assert_eq!(returned["outcome"]["_tag"], "Ok", "{returned}");
        assert_eq!(
            compositor.tree.lock().unwrap()["nodes"][0]["focused"],
            false
        );
        assert_eq!(compositor.tree.lock().unwrap()["nodes"][1]["focused"], true);
        // The runner accepts video_vsync and reports the key it cannot apply.
        // korrid carries that report to the shell without owning the table.
        assert_eq!(
            launch["outcome"]["payload"]["warnings"][0]["setting"],
            "plugin.absent_key"
        );
        assert_eq!(
            launch["outcome"]["payload"]["warnings"][1]["setting"],
            "launch-settings"
        );
        assert_eq!(
            launch["outcome"]["payload"]["warnings"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let resumed = rpc(&app, "app.session.prepare", json!({"gameId":game_id})).await;
        assert_eq!(resumed["outcome"]["_tag"], "Ok", "{resumed}");
        assert_eq!(
            compositor.tree.lock().unwrap()["nodes"][1]["opacity"],
            json!(1.0)
        );
        assert_eq!(
            compositor.tree.lock().unwrap()["nodes"][0]["opacity"],
            json!(1.0)
        );
        assert_eq!(
            resumed["outcome"]["payload"]["session"], launch["outcome"]["payload"]["session"],
            "ordinary prepare must resume the explicit launch despite the stale preference"
        );
        let repeated = rpc(
            &app,
            "app.local-games.launch.selected",
            json!({"gameId":game_id,"runnerId":"@korri:mgba/mgba"}),
        )
        .await;
        assert_eq!(
            repeated["outcome"]["payload"]["code"], "ActiveSessionConflict",
            "explicit runner launch must not claim it changed an already running route"
        );
        let list = rpc(&app, "app.local-games.routes", json!({"gameId":game_id})).await;
        assert_eq!(list["outcome"]["_tag"], "Ok", "{list}");
        assert_eq!(
            list["outcome"]["payload"]["gameRunner"],
            "@missing:build/core"
        );
        assert_eq!(
            std::fs::read(root.path().join("catalog/library.yaml")).unwrap(),
            saved_preferences,
            "explicit launch must not rewrite preference"
        );

        let quit = rpc(
            &app,
            "app.session.control.invoke",
            json!({"launchId":launch_id,"controlId":"@korri:mgba/quit"}),
        )
        .await;
        assert_eq!(quit["outcome"]["_tag"], "Ok", "{quit}");
        control_server.join().unwrap();
        assert_eq!(
            *commands.lock().unwrap(),
            [
                "1:GET_STATUS",
                "1:MENU_TOGGLE",
                "1:GET_STATUS",
                "2:QUIT",
                "3:QUIT"
            ]
        );
        let status = rpc(&app, "app.session.status", json!({})).await;
        assert_eq!(status["outcome"]["payload"]["code"], "SessionCompleted");
    }

    #[tokio::test]
    async fn ordinary_prepare_resumes_explicit_runner_despite_ambiguous_routes() {
        let root = tempfile::tempdir().unwrap();
        crate::config::test_fixtures::gba(root.path());
        std::fs::create_dir(root.path().join("roms")).unwrap();
        std::fs::write(root.path().join("roms/wl4.gba"), b"rom").unwrap();
        let registry = crate::plugin_test_fixtures::installed(root.path());
        let mgba = registry
            .installed_package("@korri:mgba/mgba")
            .unwrap()
            .clone();
        // A second runner uses the same installed declaration and payload.
        let source = std::fs::read_to_string(mgba.package.join("plugin.ts")).unwrap();
        std::fs::write(
            mgba.package.join("plugin.ts"),
            format!("{source}\nrunners.other = {{ ...runners.mgba }};\n"),
        )
        .unwrap();
        let registry = crate::plugin::PluginRegistry::from_installed(vec![mgba]).unwrap();
        let config = root.path().join("host.toml");
        std::fs::write(&config, "label = \"route-device\"\ngames = []\n").unwrap();
        let private = root.path().join("private");
        let runtime = crate::host::HostRuntime::from_paths_with_backend(
            &config,
            Some(root.path().into()),
            private.clone(),
            Arc::new(crate::host::control::InMemoryLaunchUnitBackend::default()),
        )
        .with_route_registry(root.path().into(), registry);
        runtime.claim_save_owner();
        let (app, _) = crate::secure_host_routers(
            runtime,
            &private,
            Some(SurfaceHostAccess::new(
                TOKEN,
                ORIGIN,
                SurfaceHostPermission::Full,
            )),
        );
        let game_id = crate::config::test_fixtures::GBA_ID;
        let routes = rpc(&app, "app.local-games.routes", json!({"gameId":game_id})).await;
        assert_eq!(
            routes["outcome"]["payload"]["routes"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(routes["outcome"]["payload"]["selection"]["_tag"], "Choose");
        let prepare = rpc(&app, "app.session.prepare", json!({"gameId":game_id})).await;
        assert_eq!(prepare["outcome"]["_tag"], "Err", "{prepare}");
        let launch = rpc(
            &app,
            "app.local-games.launch.selected",
            json!({"gameId":game_id,"runnerId":"@korri:mgba/mgba"}),
        )
        .await;
        assert_eq!(launch["outcome"]["_tag"], "Ok", "{launch}");
        let resumed = rpc(&app, "app.session.prepare", json!({"gameId":game_id})).await;
        assert_eq!(resumed["outcome"]["_tag"], "Ok", "{resumed}");
        assert_eq!(
            resumed["outcome"]["payload"]["session"],
            launch["outcome"]["payload"]["session"]
        );
        let switched = rpc(
            &app,
            "app.local-games.launch.selected",
            json!({"gameId":game_id,"runnerId":"@korri:mgba/other"}),
        )
        .await;
        assert_eq!(
            switched["outcome"]["payload"]["code"],
            "ActiveSessionConflict"
        );
    }

    #[test]
    fn shell_can_edit_runner_choice_but_readonly_cannot() {
        let request = |tag: &str, payload| {
            serde_json::from_value::<RpcRequest>(json!({"_tag":tag,"payload":payload})).unwrap()
        };
        let list = request("app.local-games.routes", json!({"gameId":"game"}));
        let launch = request(
            "app.local-games.launch.selected",
            json!({"gameId":"game","runnerId":"@korri:mgba/mgba"}),
        );
        let set = request(
            "app.launch-settings.set",
            json!({"place":{"layer":{"_tag":"System","id":"gba"},"scope":{"_tag":"Any"}},"path":{"_tag":"Runner"},"expectedRevision":"r"}),
        );
        assert!(SurfaceHostPermission::ReadOnly.permits(&list));
        assert!(!SurfaceHostPermission::ReadOnly.permits(&launch));
        assert!(SurfaceHostPermission::LocalSessions.permits(&launch));
        assert!(SurfaceHostPermission::LocalSessions.permits(&set));
        assert!(SurfaceHostPermission::Full.permits(&set));
    }

    #[tokio::test]
    async fn local_sessions_prepare_and_exact_stop_use_the_existing_host_executor() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("host.toml");
        // Same HostConfig producer as the existing host router tests in lib.rs.
        std::fs::write(&config, "label = \"rg353m\"\n[[games]]\nid = \"neverball\"\ntitle = \"Neverball\"\ncommand = [\"neverball\"]\n").unwrap();
        let private = root.path().join("private");
        let runtime = crate::host::HostRuntime::from_paths_with_backend(
            &config,
            None,
            private.clone(),
            Arc::new(crate::host::control::InMemoryLaunchUnitBackend::default()),
        );
        runtime.claim_save_owner();
        let (app, _) = crate::secure_host_routers(
            runtime,
            &private,
            Some(SurfaceHostAccess::new(
                TOKEN,
                ORIGIN,
                SurfaceHostPermission::LocalSessions,
            )),
        );
        let prepared = rpc(&app, "app.session.prepare", json!({"gameId":"neverball"})).await;
        assert_eq!(prepared["outcome"]["_tag"], "Ok", "{prepared}");
        assert_eq!(
            prepared["outcome"]["payload"]["session"]["gameId"],
            "neverball"
        );
        let launch_id = prepared["outcome"]["payload"]["session"]["launchId"]
            .as_str()
            .unwrap();
        assert_eq!(launch_id.len(), 32);
        let repeated = rpc(&app, "app.session.prepare", json!({"gameId":"neverball"})).await;
        assert_eq!(repeated, prepared);
        let controls = rpc(&app, "app.session.controls", json!({"launchId":launch_id})).await;
        assert_eq!(controls["outcome"]["_tag"], "Ok", "{controls}");
        assert_eq!(controls["outcome"]["payload"]["launchId"], launch_id);
        assert_eq!(controls["outcome"]["payload"]["groups"], json!([]));
        for (payload, code) in [
            (json!({}), "ExpectedLaunchIdRequired"),
            (
                json!({"expectedLaunchId":"stale-launch-id","force":true}),
                "StaleLaunchIdentity",
            ),
        ] {
            let rejected = rpc(&app, "app.session.end", payload).await;
            assert_eq!(rejected["outcome"]["_tag"], "Err");
            assert_eq!(rejected["outcome"]["payload"]["code"], code);
            let status = rpc(&app, "app.session.status", json!({})).await;
            assert_eq!(status["outcome"]["_tag"], "Ok");
            assert_eq!(
                status["outcome"]["payload"]["active"]["launchId"],
                launch_id
            );
        }
        let stopped = rpc(
            &app,
            "app.session.end",
            json!({"expectedLaunchId":launch_id}),
        )
        .await;
        assert_eq!(
            stopped["outcome"],
            json!({"_tag":"Ok","payload":{"phase":"ended"}})
        );
        let status = rpc(&app, "app.session.status", json!({})).await;
        assert_eq!(status["outcome"]["_tag"], "Err");
        assert_eq!(status["outcome"]["payload"]["code"], "SessionCompleted");
    }
}

#[cfg(test)]
mod launch_settings_permission_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn launch_settings_local_sessions_may_edit_all_shell_kinds() {
        for (tag, payload) in [
            (
                "app.launch-settings.set",
                json!({"place":{"layer":{"_tag":"Device"},"scope":{"_tag":"Any"}},"path":{"_tag":"CpuMax"},"value":60,"expectedRevision":"rev"}),
            ),
            (
                "app.launch-settings.profile.save",
                json!({"gameId":"game","title":"Quiet","expectedRevision":"rev"}),
            ),
            (
                "app.launch-settings.profile.remove",
                json!({"gameId":"game","profileId":"quiet","expectedRevision":"rev"}),
            ),
            (
                "app.launch-settings.profile.select",
                json!({"gameId":"game","expectedRevision":"rev"}),
            ),
        ] {
            let request: RpcRequest =
                serde_json::from_value(json!({"_tag":tag,"payload":payload})).unwrap();
            assert!(
                SurfaceHostPermission::LocalSessions.permits(&request),
                "{tag}"
            );
            assert!(!SurfaceHostPermission::ReadOnly.permits(&request), "{tag}");
        }
        assert!(serde_json::from_value::<RpcRequest>(
            json!({"_tag":"app.local-games.runner.set","payload":{}})
        )
        .is_err());
    }
    #[test]
    fn the_device_shell_can_set_person_name_but_read_only_cannot() {
        let request: RpcRequest = serde_json::from_value(serde_json::json!({
            "_tag":"system.settings.update", "payload":{"settingId":"person-name", "value":"", "expectedRevision":"observed"}
        })).unwrap();
        assert!(SurfaceHostPermission::LocalSessions.permits(&request));
        assert!(!SurfaceHostPermission::ReadOnly.permits(&request));
    }
}
