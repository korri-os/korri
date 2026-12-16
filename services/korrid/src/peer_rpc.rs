#[path = "game_assets/object_route.rs"]
mod game_assets_object;
#[path = "acquisition/pieces_route.rs"]
mod installs_piece;
#[path = "saves/peer/object_route.rs"]
mod saves_object;
#[path = "session_events/route.rs"]
mod session_events;

use crate::{
    authorization::{self, Authorization, AuthorizationContext},
    dispatch,
    identity::{DeviceIdentity, IdentityState},
    AppState, MoonlightCertificateProvisionOutcome, MoonlightCertificateRevokeOutcome,
    MoonlightCertificateRevokeRequest, RpcRequest, RpcResponse,
};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
    Router,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::io::Write;
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

pub const PEER_RPC_VERSION: u8 = 1;
pub const PEER_REQUEST_KIND: u16 = 21_100;
pub const PEER_RESPONSE_KIND: u16 = 21_101;
pub const MAX_PEER_EVENT_BYTES: usize = crate::identity::MAX_ENCRYPTED_PAYLOAD_BYTES;
const MAX_IN_FLIGHT_PEER_REQUESTS: usize = 4;
const BODY_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const CLOCK_WINDOW_SECONDS: u64 = 120;
const TOKEN_BYTES: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum PeerRpcError {
    #[error("peer RPC body is invalid")]
    Invalid,
    #[error("peer RPC identity is unavailable")]
    Identity,
    /// The message is larger than one encrypted envelope carries. It is the
    /// message's fault, not the identity's: never report it as Identity.
    #[error("peer RPC message does not fit in one envelope")]
    TooLarge,
    #[error("peer RPC event has the wrong kind")]
    WrongKind,
    #[error("peer RPC sender is not authorized")]
    Unauthorized,
    #[error("peer RPC event time is outside the accepted window")]
    Time,
    #[error("peer RPC nonce was already used")]
    Replay,
    #[error("peer RPC response does not match the request")]
    Binding,
    #[error("peer RPC storage is unavailable")]
    Storage,
    #[error("peer certificate trust could not be reconciled")]
    Trust,
}

fn fits_one_envelope(plaintext: &str) -> Result<(), PeerRpcError> {
    if plaintext.len() > crate::identity::MAX_ENCRYPTED_PLAINTEXT_BYTES {
        return Err(PeerRpcError::TooLarge);
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PeerRequestEnvelope {
    version: u8,
    recipient: String,
    request_id: String,
    nonce: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner_statement: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    person_pass: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    revocations: Vec<String>,
    request: RpcRequest,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PeerResponseEnvelope {
    version: u8,
    recipient: String,
    request_id: String,
    request_event_id: String,
    request_nonce: String,
    response: RpcResponse,
}

#[derive(Clone)]
pub struct PeerCredentials {
    identity: Arc<Mutex<DeviceIdentity>>,
    person_pass: Option<String>,
    revocations: Vec<String>,
}

impl PeerCredentials {
    pub fn load(private_state_root: &Path) -> Result<Self, PeerRpcError> {
        let identity = DeviceIdentity::load_or_create(private_state_root)
            .map_err(|_| PeerRpcError::Identity)?;
        Ok(Self {
            identity: Arc::new(Mutex::new(identity)),
            person_pass: None,
            revocations: Vec::new(),
        })
    }

    #[cfg(test)]
    pub fn from_identity(identity: DeviceIdentity) -> Self {
        Self {
            identity: Arc::new(Mutex::new(identity)),
            person_pass: None,
            revocations: Vec::new(),
        }
    }

    pub fn with_person_pass(&self, person_pass: Option<String>) -> Self {
        Self {
            identity: Arc::clone(&self.identity),
            person_pass,
            revocations: self.revocations.clone(),
        }
    }

    pub fn with_revocations(&self, revocations: Vec<String>) -> Self {
        Self {
            identity: Arc::clone(&self.identity),
            person_pass: self.person_pass.clone(),
            revocations,
        }
    }

    /// Replace the shared identity, not the credentials object held by one caller.
    pub fn reload_identity(&self, private_state_root: &Path) -> Result<(), PeerRpcError> {
        let mut current = self.identity.lock().map_err(|_| PeerRpcError::Identity)?;
        let next = DeviceIdentity::load_or_create(private_state_root)
            .map_err(|_| PeerRpcError::Identity)?;
        if next.device_public_key() != current.device_public_key()
            || matches!(next.state(), IdentityState::Invalid { .. })
        {
            return Err(PeerRpcError::Identity);
        }
        if let Some(previous) = current.owner_statement_json() {
            let previous = DeviceIdentity::derive_owner_statement(&previous)
                .map_err(|_| PeerRpcError::Identity)?;
            let statement = next.owner_statement_json().ok_or(PeerRpcError::Identity)?;
            let statement = DeviceIdentity::derive_owner_statement(&statement)
                .map_err(|_| PeerRpcError::Identity)?;
            if statement != previous
                && (previous.status == crate::identity::OwnerStatementStatus::Revoked
                    || !statement.is_newer_than(&previous))
            {
                return Err(PeerRpcError::Identity);
            }
        }
        *current = next;
        Ok(())
    }

    pub(crate) fn with_identity<R>(
        &self,
        use_identity: impl FnOnce(&DeviceIdentity) -> R,
    ) -> Result<R, PeerRpcError> {
        let identity = self.identity.lock().map_err(|_| PeerRpcError::Identity)?;
        Ok(use_identity(&identity))
    }

    /// Take a short-lived signing snapshot before asynchronous relay work.
    pub fn identity_snapshot(&self) -> Result<DeviceIdentity, PeerRpcError> {
        self.identity
            .lock()
            .map(|identity| identity.clone())
            .map_err(|_| PeerRpcError::Identity)
    }

    pub fn public_key(&self) -> Result<String, PeerRpcError> {
        self.identity
            .lock()
            .map_err(|_| PeerRpcError::Identity)?
            .device_public_key()
            .map(str::to_owned)
            .ok_or(PeerRpcError::Identity)
    }

    pub fn encode_request(
        &self,
        recipient: &str,
        request: RpcRequest,
        now: u64,
    ) -> Result<EncodedPeerRequest, PeerRpcError> {
        self.encode_request_inner(recipient, request, now, random_token(), random_token())
    }

    #[cfg(test)]
    pub fn encode_request_with_tokens(
        &self,
        recipient: &str,
        request: RpcRequest,
        now: u64,
        request_id: String,
        nonce: String,
    ) -> Result<EncodedPeerRequest, PeerRpcError> {
        self.encode_request_inner(recipient, request, now, request_id, nonce)
    }

    fn encode_request_inner(
        &self,
        recipient: &str,
        request: RpcRequest,
        now: u64,
        request_id: String,
        nonce: String,
    ) -> Result<EncodedPeerRequest, PeerRpcError> {
        validate_token(&request_id)?;
        validate_token(&nonce)?;
        let identity = self.identity.lock().map_err(|_| PeerRpcError::Identity)?;
        if !matches!(identity.state(), IdentityState::Owned { .. }) {
            return Err(PeerRpcError::Identity);
        }
        let envelope = PeerRequestEnvelope {
            version: PEER_RPC_VERSION,
            recipient: recipient.into(),
            request_id: request_id.clone(),
            nonce: nonce.clone(),
            owner_statement: identity.owner_statement_json(),
            person_pass: self.person_pass.clone(),
            revocations: self.revocations.clone(),
            request,
        };
        let plaintext = serde_json::to_string(&envelope).map_err(|_| PeerRpcError::Invalid)?;
        fits_one_envelope(&plaintext)?;
        let event = identity
            .encrypt_event(recipient, PEER_REQUEST_KIND, &plaintext, now)
            .map_err(|_| PeerRpcError::Identity)?;
        Ok(EncodedPeerRequest {
            event_json: event.json,
            event_id: event.id,
            request_id,
            nonce,
            recipient: recipient.into(),
        })
    }

    pub fn decode_response(
        &self,
        expected_peer: &str,
        request: &EncodedPeerRequest,
        event_json: &str,
        now: u64,
    ) -> Result<RpcResponse, PeerRpcError> {
        let verified = DeviceIdentity::verify_encrypted_event(event_json)
            .map_err(|_| PeerRpcError::Invalid)?;
        if verified.kind != PEER_RESPONSE_KIND || verified.author != expected_peer {
            return Err(PeerRpcError::WrongKind);
        }
        check_time(verified.created_at, now)?;
        let identity = self.identity.lock().map_err(|_| PeerRpcError::Identity)?;
        let own_key = identity.device_public_key().ok_or(PeerRpcError::Identity)?;
        if !has_exact_recipient(&verified.tags, own_key) {
            return Err(PeerRpcError::Binding);
        }
        let plaintext = identity
            .decrypt_event(event_json)
            .map_err(|_| PeerRpcError::Invalid)?;
        let response: PeerResponseEnvelope =
            serde_json::from_str(&plaintext).map_err(|_| PeerRpcError::Invalid)?;
        if response.version != PEER_RPC_VERSION
            || response.recipient != own_key
            || response.request_id != request.request_id
            || response.request_event_id != request.event_id
            || response.request_nonce != request.nonce
        {
            return Err(PeerRpcError::Binding);
        }
        Ok(response.response)
    }
}

pub struct EncodedPeerRequest {
    pub event_json: String,
    pub event_id: String,
    pub request_id: String,
    pub nonce: String,
    pub recipient: String,
}

struct AuthenticatedPeerRequest {
    envelope: PeerRequestEnvelope,
    author: String,
    event_id: String,
    context: AuthorizationContext,
}

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Clone)]
pub struct PeerRpcServer {
    app: AppState,
    identity: Arc<Mutex<DeviceIdentity>>,
    replay: Arc<ReplayGuard>,
    authorization: Authorization,
    clock: Clock,
}

/// A peer's provision or revocation, with the device lock
/// (`authorization::DeviceCertificateLocks`) held from start to end. It runs
/// as its own task, so it ends even when the caller goes away and the
/// request's handler is dropped. It does not wait for the
/// device: while another operation holds it, the request is answered busy
/// before anything changes. So one device has at most one such task, and no
/// queue of tasks that outlive their callers.
struct CertificateTransaction {
    app: AppState,
    authorization: Authorization,
}

impl CertificateTransaction {
    async fn run(
        self,
        context: AuthorizationContext,
        request: RpcRequest,
    ) -> Result<RpcResponse, PeerRpcError> {
        let device = match (&context, &request) {
            (
                AuthorizationContext::Peer(principal),
                RpcRequest::MoonlightCertificateProvision(asked),
            ) if authorization::authorize(&context, &request).is_ok()
                && crate::host::moonlight_certificate::validate_host_uuid(&asked.host_uuid)
                    .is_ok()
                && crate::host::moonlight_certificate::validate_single_pem(
                    &asked.client_certificate,
                )
                .is_ok() =>
            {
                Some(principal.device_public_key().to_owned())
            }
            (AuthorizationContext::Peer(principal), RpcRequest::MoonlightCertificateRevoke(_))
                if authorization::authorize(&context, &request).is_ok() =>
            {
                Some(principal.device_public_key().to_owned())
            }
            _ => None,
        };
        // Dispatch refuses or rejects the request before any grant changes.
        let Some(device) = device else {
            return dispatch(&self.app, &context, request)
                .await
                .map_err(|_| PeerRpcError::Unauthorized);
        };
        let Some(_device) = self.authorization.certificate_locks().try_lock(&device) else {
            let busy = crate::RpcFailure::new(
                "StreamCertificateControlBusy",
                "This device's certificate work is busy",
            );
            return Ok(match request {
                RpcRequest::MoonlightCertificateProvision(_) => {
                    RpcResponse::MoonlightCertificateProvision(
                        MoonlightCertificateProvisionOutcome::Err(busy),
                    )
                }
                _ => RpcResponse::MoonlightCertificateRevoke(
                    MoonlightCertificateRevokeOutcome::Err(busy),
                ),
            });
        };
        match request {
            RpcRequest::MoonlightCertificateProvision(asked) => {
                // #510: the holder's half of a stream's certificate step.
                let started = std::time::Instant::now();
                let provisioned = self.provision(&context, &device, asked).await;
                eprintln!(
                    "korrid: certificate provision for peer {}: {} in {} ms",
                    device.get(..8).unwrap_or(&device),
                    match &provisioned {
                        Ok(RpcResponse::MoonlightCertificateProvision(
                            MoonlightCertificateProvisionOutcome::Ok(_),
                        )) => "Ok".to_owned(),
                        Ok(RpcResponse::MoonlightCertificateProvision(
                            MoonlightCertificateProvisionOutcome::Err(failure),
                        )) => failure.code.clone(),
                        Ok(_) => "unexpected answer".to_owned(),
                        Err(error) => error.to_string(),
                    },
                    started.elapsed().as_millis()
                );
                provisioned
            }
            RpcRequest::MoonlightCertificateRevoke(asked) => {
                self.revoke(&context, &device, asked).await
            }
            _ => unreachable!("only provisions and revocations are certificate transactions"),
        }
    }

    async fn provision(
        &self,
        context: &AuthorizationContext,
        device: &str,
        asked: crate::MoonlightCertificateProvisionRequest,
    ) -> Result<RpcResponse, PeerRpcError> {
        let AuthorizationContext::Peer(principal) = context else {
            unreachable!("a provision transaction has a peer context")
        };
        // #502: a device has one grant. Before Sunshine trusts another of its
        // certificates, it stops trusting the one that the grant names. Only
        // Sunshine's confirmation lets the provision go on; after any other
        // answer Sunshine may still trust the earlier certificate, so its
        // grant stays and the provision is refused.
        let granted = self
            .authorization
            .device_certificate_grant(device)
            .map_err(|_| PeerRpcError::Storage)?;
        if let Some((_, earlier)) =
            granted.filter(|(_, earlier)| *earlier != asked.client_certificate)
        {
            let revoked = dispatch(
                &self.app,
                &AuthorizationContext::TrustReconciliation,
                RpcRequest::MoonlightCertificateRevoke(MoonlightCertificateRevokeRequest {
                    host_uuid: asked.host_uuid.clone(),
                    client_certificate: earlier,
                }),
            )
            .await
            .map_err(|_| PeerRpcError::Trust)?;
            match revoked {
                RpcResponse::MoonlightCertificateRevoke(MoonlightCertificateRevokeOutcome::Ok(
                    _,
                )) => {
                    self.authorization
                        .remove_certificate_grant(device)
                        .map_err(|_| PeerRpcError::Storage)?;
                }
                RpcResponse::MoonlightCertificateRevoke(
                    MoonlightCertificateRevokeOutcome::Err(failure),
                ) => {
                    return Ok(RpcResponse::MoonlightCertificateProvision(
                        MoonlightCertificateProvisionOutcome::Err(crate::RpcFailure::new(
                            failure.code,
                            "This device's earlier certificate could not be retired first",
                        )),
                    ));
                }
                _ => return Err(PeerRpcError::Trust),
            }
        }
        // The grant is written before the provision can reach Sunshine: the
        // blocking exchange runs on even when this task's caller is gone.
        // A failed write may still have left the grant (after its rename):
        // nothing is sent, and nothing is undone.
        let pending = self
            .authorization
            .begin_certificate_grant(principal, &asked.host_uuid, &asked.client_certificate)
            .map_err(|_| PeerRpcError::Storage)?;
        let response = match dispatch(
            &self.app,
            context,
            RpcRequest::MoonlightCertificateProvision(asked),
        )
        .await
        {
            Ok(response) => response,
            Err(_) => {
                self.authorization
                    .abandon_certificate_grant(pending)
                    .map_err(|_| PeerRpcError::Storage)?;
                return Err(PeerRpcError::Unauthorized);
            }
        };
        // Only a failure that proves Sunshine did not apply it undoes the grant.
        if matches!(
            &response,
            RpcResponse::MoonlightCertificateProvision(
                MoonlightCertificateProvisionOutcome::Err(failure)
            ) if crate::host::moonlight_certificate::proves_not_applied(failure)
        ) {
            self.authorization
                .abandon_certificate_grant(pending)
                .map_err(|_| PeerRpcError::Storage)?;
        }
        Ok(response)
    }

    async fn revoke(
        &self,
        context: &AuthorizationContext,
        device: &str,
        asked: MoonlightCertificateRevokeRequest,
    ) -> Result<RpcResponse, PeerRpcError> {
        let certificate = asked.client_certificate.clone();
        let response = dispatch(
            &self.app,
            context,
            RpcRequest::MoonlightCertificateRevoke(asked),
        )
        .await
        .map_err(|_| PeerRpcError::Unauthorized)?;
        // The grant goes once Sunshine confirmed, and only when it names the
        // certificate that Sunshine stopped trusting.
        let confirmed = matches!(
            &response,
            RpcResponse::MoonlightCertificateRevoke(MoonlightCertificateRevokeOutcome::Ok(_))
        );
        if confirmed
            && self
                .authorization
                .device_certificate_grant(device)
                .map_err(|_| PeerRpcError::Storage)?
                .is_some_and(|(_, granted)| granted == certificate)
        {
            self.authorization
                .remove_certificate_grant(device)
                .map_err(|_| PeerRpcError::Storage)?;
        }
        Ok(response)
    }
}

impl PeerRpcServer {
    #[cfg(test)]
    pub fn new(app: AppState, private_state_root: &Path) -> Result<Self, PeerRpcError> {
        Self::new_with_clock(app, private_state_root, Arc::new(unix_time))
    }

    pub(crate) fn with_shared_authority(
        app: AppState,
        private_state_root: &Path,
        credentials: PeerCredentials,
        authorization: Authorization,
    ) -> Result<Self, PeerRpcError> {
        Ok(Self {
            app,
            identity: credentials.identity.clone(),
            replay: Arc::new(ReplayGuard::new(private_state_root)?),
            authorization,
            clock: Arc::new(unix_time),
        })
    }

    #[cfg(test)]
    fn new_with_clock(
        app: AppState,
        private_state_root: &Path,
        clock: Clock,
    ) -> Result<Self, PeerRpcError> {
        let identity = DeviceIdentity::load_or_create(private_state_root)
            .map_err(|_| PeerRpcError::Identity)?;
        Ok(Self {
            app,
            identity: Arc::new(Mutex::new(identity)),
            replay: Arc::new(ReplayGuard::new(private_state_root)?),
            authorization: Authorization::load(private_state_root)
                .map_err(|_| PeerRpcError::Storage)?,
            clock,
        })
    }

    #[cfg(test)]
    pub fn new_at(
        app: AppState,
        private_state_root: &Path,
        now: u64,
    ) -> Result<Self, PeerRpcError> {
        Self::new_with_clock(app, private_state_root, Arc::new(move || now))
    }

    pub fn router(self, shell: Option<Router>) -> Router {
        let peer = Router::new()
            .route("/peer-rpc", post(peer_rpc))
            .route("/peer-session-events", post(session_events::route))
            .route("/peer-saves-object", post(saves_object::object_route))
            .route(
                "/peer-game-assets-object",
                post(game_assets_object::object_route),
            )
            .route("/peer-installs-piece", post(installs_piece::piece_route))
            .layer(DefaultBodyLimit::max(MAX_PEER_EVENT_BYTES))
            .with_state(self)
            .layer(axum::middleware::from_fn_with_state(
                PeerRequestLimits {
                    permits: Arc::new(tokio::sync::Semaphore::new(MAX_IN_FLIGHT_PEER_REQUESTS)),
                    body_timeout: BODY_READ_TIMEOUT,
                },
                limit_peer_request,
            ));
        match shell {
            Some(shell) => peer.merge(shell),
            None => peer.route("/rpc", post(reject_plaintext)),
        }
    }

    /// Iroh is a peer transport, not a local control connection. Keep the
    /// peer-only mount and explicitly deny the local authority path.
    pub(crate) fn iroh_router(self) -> Router {
        self.router(None).layer(axum::middleware::from_fn(
            |request: axum::extract::Request, next: axum::middleware::Next| async move {
                if request.uri().path() == "/rpc" {
                    StatusCode::FORBIDDEN.into_response()
                } else {
                    next.run(request).await
                }
            },
        ))
    }

    async fn authenticate(
        &self,
        event_json: &str,
        now: u64,
        object_route: bool,
        proof: Option<(&crate::federation::reach::Binding, Option<&str>)>,
    ) -> Result<AuthenticatedPeerRequest, PeerRpcError> {
        let verified = DeviceIdentity::verify_encrypted_event(event_json)
            .map_err(|_| PeerRpcError::Invalid)?;
        if verified.kind != PEER_REQUEST_KIND {
            return Err(PeerRpcError::WrongKind);
        }
        check_time(verified.created_at, now)?;
        let local_state;
        let local_key;
        let plaintext = {
            let identity = self.identity.lock().map_err(|_| PeerRpcError::Identity)?;
            local_state = identity.state().clone();
            local_key = identity
                .device_public_key()
                .map(str::to_owned)
                .ok_or(PeerRpcError::Identity)?;
            if !has_exact_recipient(&verified.tags, &local_key) {
                return Err(PeerRpcError::Binding);
            }
            identity
                .decrypt_event(event_json)
                .map_err(|_| PeerRpcError::Invalid)?
        };
        let envelope: PeerRequestEnvelope =
            serde_json::from_str(&plaintext).map_err(|_| PeerRpcError::Invalid)?;
        if envelope.version != PEER_RPC_VERSION || envelope.recipient != local_key {
            return Err(PeerRpcError::Binding);
        }
        validate_token(&envelope.request_id)?;
        validate_token(&envelope.nonce)?;
        let attempt = self
            .authorization
            .attempt(
                &local_state,
                &verified.author,
                envelope.owner_statement.as_deref(),
                envelope.person_pass.as_deref(),
                &envelope.revocations,
                now,
            )
            .map_err(|_| PeerRpcError::Invalid)?;
        if matches!(
            &envelope.request,
            RpcRequest::SaveObject(_)
                | RpcRequest::InstallPiece(_)
                | RpcRequest::GameAssetObject(_)
        ) != object_route
        {
            return Err(PeerRpcError::WrongKind);
        }
        authorization::authorize(attempt.context(), &envelope.request)
            .map_err(|_| PeerRpcError::Unauthorized)?;
        if let Some((binding, endpoint_event)) = proof {
            binding.prove(
                attempt.context(),
                envelope.owner_statement.as_deref(),
                endpoint_event,
            )?;
        }
        self.replay.consume(
            &verified.author,
            &envelope.nonce,
            verified.created_at,
            now,
            authorization::is_security_mutation(&envelope.request),
        )?;
        self.authorization
            .commit_revocations(&attempt)
            .map_err(|_| PeerRpcError::Storage)?;
        self.reconcile_certificate_trust(&local_state, now).await?;

        Ok(AuthenticatedPeerRequest {
            envelope,
            author: verified.author,
            event_id: verified.id,
            context: attempt.context().clone(),
        })
    }

    async fn handle(
        &self,
        event_json: &str,
        now: u64,
        admission: Option<&AdmissionPermit>,
    ) -> Result<String, PeerRpcError> {
        let proof = admission.and_then(|admission| {
            admission
                .binding
                .as_ref()
                .map(|binding| (binding, admission.endpoint_event.as_deref()))
        });
        let authenticated = self.authenticate(event_json, now, false, proof).await?;
        // Admission bounds buffered unauthenticated bodies and verification.
        // An authenticated request's own work must not hold a permit.
        if let Some(admission) = admission {
            admission.release();
        }
        let AuthenticatedPeerRequest {
            envelope,
            author,
            event_id,
            context,
        } = authenticated;
        let response = if matches!(
            &envelope.request,
            RpcRequest::MoonlightCertificateProvision(_)
                | RpcRequest::MoonlightCertificateRevoke(_)
        ) {
            // Its own task: the transaction ends, and releases the device,
            // even when the caller gives up and this handler is dropped.
            let transaction = CertificateTransaction {
                app: self.app.clone(),
                authorization: self.authorization.clone(),
            };
            tokio::spawn(transaction.run(context, envelope.request))
                .await
                .map_err(|_| PeerRpcError::Storage)??
        } else {
            dispatch(&self.app, &context, envelope.request)
                .await
                .map_err(|_| PeerRpcError::Unauthorized)?
        };
        let response_envelope = PeerResponseEnvelope {
            version: PEER_RPC_VERSION,
            recipient: author.clone(),
            request_id: envelope.request_id,
            request_event_id: event_id,
            request_nonce: envelope.nonce,
            response,
        };
        let plaintext =
            serde_json::to_string(&response_envelope).map_err(|_| PeerRpcError::Invalid)?;
        fits_one_envelope(&plaintext)?;
        self.identity
            .lock()
            .map_err(|_| PeerRpcError::Identity)?
            .encrypt_event(&author, PEER_RESPONSE_KIND, &plaintext, (self.clock)())
            .map(|event| event.json)
            .map_err(|_| PeerRpcError::Identity)
    }

    async fn reconcile_certificate_trust(
        &self,
        local_state: &IdentityState,
        now: u64,
    ) -> Result<(), PeerRpcError> {
        let revocations = self
            .authorization
            .certificate_revocations(local_state, now)
            .map_err(|_| PeerRpcError::Storage)?;
        for revocation in revocations {
            let _device = self
                .authorization
                .certificate_locks()
                .lock(&revocation.device_public_key)
                .await;
            // The device may have provisioned again while this waited for it.
            if !self
                .authorization
                .certificate_revocations(local_state, now)
                .map_err(|_| PeerRpcError::Storage)?
                .contains(&revocation)
            {
                continue;
            }
            let response = dispatch(
                &self.app,
                &AuthorizationContext::TrustReconciliation,
                RpcRequest::MoonlightCertificateRevoke(MoonlightCertificateRevokeRequest {
                    host_uuid: revocation.host_uuid.clone(),
                    client_certificate: revocation.client_certificate.clone(),
                }),
            )
            .await
            .map_err(|_| PeerRpcError::Trust)?;
            if !matches!(
                response,
                RpcResponse::MoonlightCertificateRevoke(MoonlightCertificateRevokeOutcome::Ok(_))
            ) {
                return Err(PeerRpcError::Trust);
            }
            self.authorization
                .complete_certificate_revocation(&revocation.device_public_key)
                .map_err(|_| PeerRpcError::Storage)?;
        }
        Ok(())
    }
}

async fn peer_rpc(
    State(state): State<PeerRpcServer>,
    admission: Option<axum::Extension<AdmissionPermit>>,
    body: Bytes,
) -> Response {
    let event_json = match std::str::from_utf8(&body) {
        Ok(value) => value,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let now = (state.clock)();
    match state
        .handle(
            event_json,
            now,
            admission.as_ref().map(|admission| &admission.0),
        )
        .await
    {
        Ok(response) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            response,
        )
            .into_response(),
        Err(PeerRpcError::Unauthorized) => StatusCode::FORBIDDEN.into_response(),
        Err(PeerRpcError::Replay) => StatusCode::CONFLICT.into_response(),
        Err(PeerRpcError::Time) => StatusCode::UNAUTHORIZED.into_response(),
        Err(PeerRpcError::Trust | PeerRpcError::Storage) => {
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
        Err(_) => StatusCode::BAD_REQUEST.into_response(),
    }
}

// Admission precedes body extraction and signature verification. Four permits
// bound buffered unauthenticated bodies to 24 MiB and verify/decrypt concurrency
// to four. /peer-rpc releases its permit once the request authenticates, so slow
// authenticated work cannot starve admission for every other owner device.
// Streaming authenticated responses do not have a body-read deadline.
#[derive(Clone)]
struct PeerRequestLimits {
    permits: Arc<tokio::sync::Semaphore>,
    body_timeout: std::time::Duration,
}
async fn limit_peer_request(
    State(limits): State<PeerRequestLimits>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let Ok(permit) = limits.permits.try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    // Held until the handler releases it or the request completes.
    let admission = AdmissionPermit {
        permit: Arc::new(Mutex::new(Some(permit))),
        endpoint_event: request
            .headers()
            .get(crate::federation::reach::http::ENDPOINT_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        binding: request
            .extensions()
            .get::<crate::federation::reach::Binding>()
            .cloned(),
    };
    let (mut parts, body) = request.into_parts();
    parts.extensions.insert(admission.clone());
    let bytes = match tokio::time::timeout(
        limits.body_timeout,
        axum::body::to_bytes(body, MAX_PEER_EVENT_BYTES),
    )
    .await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
    };
    next.run(axum::extract::Request::from_parts(
        parts,
        axum::body::Body::from(bytes),
    ))
    .await
}

/// One admission permit, shared between the limiter and the request handler.
#[derive(Clone)]
struct AdmissionPermit {
    permit: Arc<Mutex<Option<tokio::sync::OwnedSemaphorePermit>>>,
    binding: Option<crate::federation::reach::Binding>,
    endpoint_event: Option<String>,
}

impl AdmissionPermit {
    fn release(&self) {
        if let Ok(mut permit) = self.permit.lock() {
            permit.take();
        }
    }
}

async fn reject_plaintext() -> StatusCode {
    StatusCode::UPGRADE_REQUIRED
}

struct ReplayGuard {
    seen: Mutex<HashMap<(String, String), u64>>,
    persistent_directory: PathBuf,
}

impl ReplayGuard {
    fn new(private_state_root: &Path) -> Result<Self, PeerRpcError> {
        let persistent_directory = private_state_root.join("identity/security-replay");
        prepare_private_directory(&persistent_directory)?;
        Ok(Self {
            seen: Mutex::new(HashMap::new()),
            persistent_directory,
        })
    }

    fn consume(
        &self,
        sender: &str,
        nonce: &str,
        created_at: u64,
        now: u64,
        persist: bool,
    ) -> Result<(), PeerRpcError> {
        if persist {
            let digest = Sha256::digest(format!("{sender}:{nonce}").as_bytes());
            let path = self.persistent_directory.join(hex::encode(digest));
            OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(path)
                .map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        PeerRpcError::Replay
                    } else {
                        PeerRpcError::Storage
                    }
                })?;
        }
        let mut seen = self.seen.lock().map_err(|_| PeerRpcError::Storage)?;
        seen.retain(|_, time| now.saturating_sub(*time) <= CLOCK_WINDOW_SECONDS);
        if seen
            .insert((sender.into(), nonce.into()), created_at)
            .is_some()
        {
            return Err(PeerRpcError::Replay);
        }
        Ok(())
    }
}

fn has_exact_recipient(tags: &[Vec<String>], expected: &str) -> bool {
    tags.len() == 1 && tags[0].as_slice() == ["p", expected]
}

fn prepare_private_directory(path: &Path) -> Result<(), PeerRpcError> {
    if path.exists() {
        let metadata = fs::symlink_metadata(path).map_err(|_| PeerRpcError::Storage)?;
        if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(PeerRpcError::Storage);
        }
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(path).map_err(|_| PeerRpcError::Storage)
}

fn random_token() -> String {
    let bytes: [u8; TOKEN_BYTES] = rand::random();
    hex::encode(bytes)
}

fn validate_token(token: &str) -> Result<(), PeerRpcError> {
    if token.len() != TOKEN_BYTES * 2
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(PeerRpcError::Invalid);
    }
    Ok(())
}

fn check_time(created_at: u64, now: u64) -> Result<(), PeerRpcError> {
    if created_at.abs_diff(now) > CLOCK_WINDOW_SECONDS {
        return Err(PeerRpcError::Time);
    }
    Ok(())
}

pub fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
pub(crate) fn test_owned_identity(
    private_state_root: &Path,
    device_secret: &str,
    owner_secret: &str,
) -> DeviceIdentity {
    use nostr::{
        event::{EventBuilder, FinalizeEvent, Kind, Tag},
        key::Keys,
        types::Timestamp,
    };
    let directory = private_state_root.join("identity");
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(&directory).unwrap();
    let mut key = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(directory.join("device.key"))
        .unwrap();
    writeln!(key, "{device_secret}").unwrap();
    key.sync_all().unwrap();
    let mut identity = DeviceIdentity::load_or_create(private_state_root).unwrap();
    let device = identity.device_public_key().unwrap().to_owned();
    let owner = Keys::parse(owner_secret).unwrap();
    let event = EventBuilder::new(Kind::Custom(30_078), "")
        .tags([
            Tag::parse(["d", &format!("org.korri.device-owner:{device}")]).unwrap(),
            Tag::parse(["device", &device]).unwrap(),
            Tag::parse(["status", "owned"]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(100))
        .finalize(&owner)
        .unwrap();
    identity.apply_owner_statement(&event.as_json()).unwrap();
    identity
}

#[cfg(test)]
pub(crate) fn test_owned_credentials(
    private_state_root: &Path,
    device_secret: &str,
    owner_secret: &str,
) -> PeerCredentials {
    PeerCredentials::from_identity(test_owned_identity(
        private_state_root,
        device_secret,
        owner_secret,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::{
        event::{EventBuilder, FinalizeEvent, Kind, Tag},
        key::Keys,
        nips::nip44::{self, Version as Nip44Version},
        types::Timestamp,
    };

    #[test]
    fn replay_retention_uses_server_time_not_the_newest_request_timestamp() {
        let root = tempfile::tempdir().unwrap();
        let guard = ReplayGuard::new(root.path()).unwrap();
        guard.consume("sender", "old", 880, 1000, false).unwrap();
        guard.consume("sender", "new", 1001, 1000, false).unwrap();
        assert!(matches!(
            guard.consume("sender", "old", 880, 1000, false),
            Err(PeerRpcError::Replay)
        ));
        guard
            .consume("sender", "future", 1120, 1000, false)
            .unwrap();
        assert!(matches!(
            guard.consume("sender", "old", 880, 1000, false),
            Err(PeerRpcError::Replay)
        ));
    }

    #[tokio::test]
    async fn peer_admission_bounds_concurrency_body_time_and_size_before_authentication() {
        use axum::{body::Body, http::Request};
        use std::time::Duration;
        use tower::ServiceExt;
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let limits = PeerRequestLimits {
            permits: permits.clone(),
            body_timeout: Duration::from_millis(20),
        };
        let app = Router::new()
            .route(
                "/peer-rpc",
                axum::routing::post(|| async { StatusCode::OK }),
            )
            .route(
                "/peer-saves-object",
                axum::routing::post(|| async { StatusCode::OK }),
            )
            .layer(axum::middleware::from_fn_with_state(
                limits,
                limit_peer_request,
            ));
        for path in ["/peer-rpc", "/peer-saves-object"] {
            let occupied = permits.acquire().await.unwrap();
            let request = Request::builder()
                .method("POST")
                .uri(path)
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                StatusCode::SERVICE_UNAVAILABLE
            );
            drop(occupied);
            let stalled = futures::stream::pending::<Result<Bytes, std::io::Error>>();
            let request = Request::builder()
                .method("POST")
                .uri(path)
                .body(Body::from_stream(stalled))
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                StatusCode::REQUEST_TIMEOUT
            );
            let request = Request::builder()
                .method("POST")
                .uri(path)
                .body(Body::from(vec![0; MAX_PEER_EVENT_BYTES + 1]))
                .unwrap();
            assert_eq!(
                app.clone().oneshot(request).await.unwrap().status(),
                StatusCode::PAYLOAD_TOO_LARGE
            );
            assert_eq!(permits.available_permits(), 1);
        }
        assert_eq!(
            MAX_PEER_EVENT_BYTES,
            crate::identity::MAX_ENCRYPTED_PAYLOAD_BYTES
        );
    }

    #[tokio::test]
    async fn released_admission_lets_other_peers_in_while_slow_work_continues() {
        use axum::{body::Body, http::Request};
        use std::time::Duration;
        use tower::ServiceExt;
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let limits = PeerRequestLimits {
            permits: permits.clone(),
            body_timeout: Duration::from_millis(200),
        };
        let (finish, finished) = tokio::sync::oneshot::channel::<()>();
        let finished = Arc::new(tokio::sync::Mutex::new(Some(finished)));
        let (released_tx, released) = tokio::sync::oneshot::channel::<()>();
        let released_tx = Arc::new(Mutex::new(Some(released_tx)));
        let app = Router::new()
            .route(
                "/peer-rpc",
                axum::routing::post(
                    move |axum::Extension(admission): axum::Extension<AdmissionPermit>| {
                        let finished = finished.clone();
                        let released_tx = released_tx.clone();
                        async move {
                            // Authenticated work: release, then keep running.
                            admission.release();
                            if let Some(sender) = released_tx.lock().unwrap().take() {
                                let _ = sender.send(());
                            }
                            let pending = finished.lock().await.take();
                            if let Some(pending) = pending {
                                let _ = pending.await;
                            }
                            StatusCode::OK
                        }
                    },
                ),
            )
            .layer(axum::middleware::from_fn_with_state(
                limits,
                limit_peer_request,
            ));
        let request = || {
            Request::builder()
                .method("POST")
                .uri("/peer-rpc")
                .body(Body::empty())
                .unwrap()
        };
        let slow = tokio::spawn(app.clone().oneshot(request()));
        released.await.unwrap();
        assert_eq!(permits.available_permits(), 1);
        assert_eq!(
            app.clone().oneshot(request()).await.unwrap().status(),
            StatusCode::OK
        );
        finish.send(()).unwrap();
        assert_eq!(slow.await.unwrap().unwrap().status(), StatusCode::OK);
    }

    const NOW: u64 = 1_700_000_000;

    #[test]
    fn credential_reload_updates_existing_clones_and_rejects_identity_replacement() {
        let root = tempfile::tempdir().unwrap();
        let credentials = PeerCredentials::load(root.path()).unwrap();
        let clone = credentials.with_person_pass(None).with_revocations(vec![]);
        let mut identity = DeviceIdentity::load_or_create(root.path()).unwrap();
        let owner = Keys::generate();
        let event = EventBuilder::new(Kind::Custom(30_078), "")
            .tags([
                Tag::parse([
                    "d",
                    &format!(
                        "org.korri.device-owner:{}",
                        credentials.public_key().unwrap()
                    ),
                ])
                .unwrap(),
                Tag::parse(["device", &credentials.public_key().unwrap()]).unwrap(),
                Tag::parse(["status", "owned"]).unwrap(),
            ])
            .custom_created_at(Timestamp::from(NOW))
            .finalize(&owner)
            .unwrap()
            .as_json();
        identity.apply_owner_statement(&event).unwrap();
        credentials.reload_identity(root.path()).unwrap();
        assert!(matches!(
            clone.identity_snapshot().unwrap().state(),
            IdentityState::Owned { .. }
        ));
        let other = tempfile::tempdir().unwrap();
        assert!(credentials.reload_identity(other.path()).is_err());
        assert!(matches!(
            clone.identity_snapshot().unwrap().state(),
            IdentityState::Owned { .. }
        ));
        let revoked = EventBuilder::new(Kind::Custom(30_078), "")
            .tags([
                Tag::parse([
                    "d",
                    &format!(
                        "org.korri.device-owner:{}",
                        credentials.public_key().unwrap()
                    ),
                ])
                .unwrap(),
                Tag::parse(["device", &credentials.public_key().unwrap()]).unwrap(),
                Tag::parse(["status", "revoked"]).unwrap(),
            ])
            .custom_created_at(Timestamp::from(NOW + 1))
            .finalize(&owner)
            .unwrap()
            .as_json();
        identity.apply_owner_statement(&revoked).unwrap();
        credentials.reload_identity(root.path()).unwrap();
        assert!(matches!(
            clone.identity_snapshot().unwrap().state(),
            IdentityState::Revoked { .. }
        ));
        std::fs::write(root.path().join("identity/owner.event.json"), event).unwrap();
        assert!(credentials.reload_identity(root.path()).is_err());
        assert!(matches!(
            clone.identity_snapshot().unwrap().state(),
            IdentityState::Revoked { .. }
        ));
    }

    fn token(byte: u8) -> String {
        hex::encode([byte; TOKEN_BYTES])
    }

    fn encrypted_event_with_recipients(
        sender_secret: &str,
        recipient_secret: &str,
        additional_recipient_secret: &str,
        kind: u16,
        plaintext: &str,
    ) -> String {
        let sender = Keys::parse(sender_secret).unwrap();
        let recipient = Keys::parse(recipient_secret).unwrap().public_key();
        let additional_recipient = Keys::parse(additional_recipient_secret)
            .unwrap()
            .public_key();
        let content = nip44::encrypt(
            sender.secret_key(),
            &recipient,
            plaintext.as_bytes(),
            Nip44Version::V2,
        )
        .unwrap();
        EventBuilder::new(Kind::Custom(kind), content)
            .tags([
                Tag::public_key(recipient),
                Tag::public_key(additional_recipient),
            ])
            .custom_created_at(Timestamp::from(NOW))
            .finalize(&sender)
            .unwrap()
            .as_json()
    }

    #[test]
    fn envelope_tokens_are_exact_lowercase_hex() {
        let value = random_token();
        assert_eq!(value.len(), TOKEN_BYTES * 2);
        validate_token(&value).unwrap();
        assert!(validate_token(&value.to_uppercase()).is_err());
        assert!(validate_token("short").is_err());
    }

    #[test]
    fn accepted_time_window_is_bounded_in_both_directions() {
        check_time(880, 1_000).unwrap();
        check_time(1_120, 1_000).unwrap();
        assert!(matches!(check_time(879, 1_000), Err(PeerRpcError::Time)));
        assert!(matches!(check_time(1_121, 1_000), Err(PeerRpcError::Time)));
    }

    const OWNER: &str = "0000000000000000000000000000000000000000000000000000000000000003";
    const OTHER_OWNER: &str = "0000000000000000000000000000000000000000000000000000000000000004";
    const HOST: &str = "0000000000000000000000000000000000000000000000000000000000000005";
    const CLIENT: &str = "0000000000000000000000000000000000000000000000000000000000000006";
    const OTHER: &str = "0000000000000000000000000000000000000000000000000000000000000007";

    fn host_config(root: &Path) -> PathBuf {
        let path = root.join("host.toml");
        fs::write(
            &path,
            "label = \"zao\"\n[[games]]\nid = \"neverball\"\ntitle = \"Neverball\"\ncommand = [\"neverball\"]\n",
        )
        .unwrap();
        path
    }

    async fn serve(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    }

    async fn post(base: &str, path: &str, body: String) -> reqwest::Response {
        reqwest::Client::new()
            .post(format!("{base}{path}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .unwrap()
    }

    fn setup() -> (
        tempfile::TempDir,
        tempfile::TempDir,
        PeerCredentials,
        String,
        PathBuf,
    ) {
        let host_root = tempfile::tempdir().unwrap();
        let client_root = tempfile::tempdir().unwrap();
        let host = test_owned_identity(host_root.path(), HOST, OWNER);
        let host_key = host.device_public_key().unwrap().to_owned();
        let client = test_owned_credentials(client_root.path(), CLIENT, OWNER);
        let config = host_config(host_root.path());
        (host_root, client_root, client, host_key, config)
    }

    #[tokio::test]
    async fn same_owner_round_trips_and_plaintext_has_no_fallback() {
        let (host_root, _client_root, credentials, host_key, config) = setup();
        let app = crate::secure_host_router_with_in_memory_units_at(&config, host_root.path(), NOW);
        let base = serve(app).await;
        let catalog_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(1),
            token(2),
        );
        let catalog = catalog_client.catalog_snapshot().await.unwrap();
        assert_eq!(catalog.games[0].id, "neverball");
        assert_eq!(
            catalog.games[0].source.device_public_key.as_deref(),
            Some(host_key.as_str())
        );

        let source_status_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(17),
            token(18),
        );
        let status = source_status_client.source_status(&host_key).await.unwrap();
        assert_eq!(status.catalog, crate::SourceCatalogState::Available);
        // The secure test host has no certificate socket configured.
        assert_eq!(
            status.stream_control,
            crate::SourceStreamControlState::Disabled
        );

        let prepare_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(3),
            token(4),
        );
        let prepared = prepare_client
            .prepare_stream("neverball", None)
            .await
            .unwrap();
        let status_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(5),
            token(6),
        );
        let crate::upstream::UpstreamSessionStatus::SessionStatus {
            active: Some(active),
        } = status_client.session_status().await.unwrap()
        else {
            panic!("secure peer status must report the prepared session")
        };
        assert_eq!(active.launch_id, prepared.session.launch_id);
        assert_eq!(active.game_id.as_deref(), Some("neverball"));
        let freeze_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(11),
            token(12),
        );
        let frozen = freeze_client
            .session_freeze(&prepared.session.launch_id)
            .await
            .unwrap();
        assert_eq!(frozen.launch_id, prepared.session.launch_id);
        assert_eq!(frozen.state, crate::SessionFreezerState::Frozen);
        assert!(frozen.changed);
        let stale_thaw_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(13),
            token(14),
        );
        assert!(matches!(
            stale_thaw_client
                .session_thaw("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
                .await,
            Err(crate::upstreams::UpstreamError::Tagged { code, .. })
                if code == "StaleLaunchIdentity"
        ));
        let thaw_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(15),
            token(16),
        );
        assert!(matches!(
            thaw_client.session_thaw(&prepared.session.launch_id).await,
            Err(crate::upstreams::UpstreamError::Tagged { code, message, .. })
                if code == "HostFocusFailed"
                    && message == "compositor focus authority is not configured"
        ));
        let stale_stop_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(7),
            token(8),
        );
        assert!(matches!(
            stale_stop_client
                .session_stop("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", false)
                .await,
            Err(crate::upstreams::UpstreamError::Tagged { code, .. })
                if code == "StaleLaunchIdentity"
        ));
        let stop_client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key,
            credentials,
            NOW,
            token(9),
            token(10),
        );
        assert!(matches!(
            stop_client
                .session_stop(&prepared.session.launch_id, false)
                .await
                .unwrap(),
            crate::upstream::UpstreamSessionStop::Stopped { .. }
        ));

        let plaintext =
            serde_json::to_string(&RpcRequest::Health(crate::HealthRequest {})).unwrap();
        assert_eq!(
            post(&base, "/rpc", plaintext).await.status(),
            StatusCode::UPGRADE_REQUIRED
        );
    }

    #[tokio::test]
    async fn session_events_are_authorized_and_bound_to_one_launch() {
        let (host_root, _client_root, credentials, host_key, config) = setup();
        let base = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        let client = crate::upstream_native::NativeClient::new_secure_at(
            base.clone(),
            host_key.clone(),
            credentials.clone(),
            NOW,
            token(80),
            token(81),
        );
        client.prepare_stream("neverball", None).await.unwrap();
        let request = RpcRequest::SessionEvents(crate::session_events::SessionEventsRequest {
            launch_id: "ffffffffffffffffffffffffffffffff".into(),
        });
        let encoded = credentials
            .encode_request_with_tokens(&host_key, request.clone(), NOW, token(82), token(83))
            .unwrap();
        let response = post(&base, "/peer-session-events", encoded.event_json.clone()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let record = tokio::time::timeout(std::time::Duration::from_secs(1), response.text())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            record.lines().count(),
            1,
            "a replaced launch terminates after one record"
        );
        assert!(
            matches!(credentials.decode_response(&host_key, &encoded, record.trim(), NOW).unwrap(),
            RpcResponse::SessionStatus(crate::SessionStatusOutcome::Err(failure)) if failure.code == "StaleLaunchIdentity")
        );
        assert_eq!(
            post(&base, "/peer-session-events", encoded.event_json)
                .await
                .status(),
            StatusCode::CONFLICT
        );
        let stranger_root = tempfile::tempdir().unwrap();
        let stranger = test_owned_credentials(stranger_root.path(), OTHER, OTHER_OWNER);
        let denied = stranger
            .encode_request_with_tokens(&host_key, request, NOW, token(84), token(85))
            .unwrap();
        assert_eq!(
            post(&base, "/peer-session-events", denied.event_json)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        let health = credentials
            .encode_request_with_tokens(
                &host_key,
                RpcRequest::Health(crate::HealthRequest {}),
                NOW,
                token(86),
                token(87),
            )
            .unwrap();
        assert_eq!(
            post(&base, "/peer-session-events", health.event_json)
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn peer_router_rejects_oversized_events_before_parsing() {
        let (host_root, _client_root, _credentials, _host_key, config) = setup();
        let base = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        assert_eq!(
            post(&base, "/peer-rpc", "x".repeat(MAX_PEER_EVENT_BYTES + 1))
                .await
                .status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    #[tokio::test]
    async fn rejects_tamper_wrong_recipient_stale_future_reflection_and_unknown_owner() {
        let (host_root, _client_root, credentials, host_key, config) = setup();
        let base = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        let now = NOW;
        let health = || RpcRequest::Health(crate::HealthRequest {});

        for (index, timestamp) in [
            now - CLOCK_WINDOW_SECONDS - 10,
            now + CLOCK_WINDOW_SECONDS + 10,
        ]
        .into_iter()
        .enumerate()
        {
            let encoded = credentials
                .encode_request_with_tokens(
                    &host_key,
                    health(),
                    timestamp,
                    token(10 + index as u8),
                    token(20 + index as u8),
                )
                .unwrap();
            assert_eq!(
                post(&base, "/peer-rpc", encoded.event_json).await.status(),
                StatusCode::UNAUTHORIZED
            );
        }

        let other_root = tempfile::tempdir().unwrap();
        let other = test_owned_identity(other_root.path(), OTHER, OWNER);
        let wrong_recipient = credentials
            .encode_request_with_tokens(
                other.device_public_key().unwrap(),
                health(),
                now,
                token(30),
                token(31),
            )
            .unwrap();
        assert_eq!(
            post(&base, "/peer-rpc", wrong_recipient.event_json)
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );

        let owner_statement = credentials.identity.lock().unwrap().owner_statement_json();
        let multiple_recipients = encrypted_event_with_recipients(
            CLIENT,
            HOST,
            OTHER,
            PEER_REQUEST_KIND,
            &serde_json::to_string(&PeerRequestEnvelope {
                version: PEER_RPC_VERSION,
                recipient: host_key.clone(),
                request_id: token(35),
                nonce: token(36),
                owner_statement,
                person_pass: None,
                revocations: Vec::new(),
                request: health(),
            })
            .unwrap(),
        );
        assert_eq!(
            post(&base, "/peer-rpc", multiple_recipients).await.status(),
            StatusCode::BAD_REQUEST
        );

        let encoded = credentials
            .encode_request_with_tokens(&host_key, health(), now, token(40), token(41))
            .unwrap();
        let mut tampered: serde_json::Value = serde_json::from_str(&encoded.event_json).unwrap();
        tampered["content"] = serde_json::Value::String("changed".into());
        assert_eq!(
            post(&base, "/peer-rpc", tampered.to_string())
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );

        let replay = credentials
            .encode_request_with_tokens(&host_key, health(), now, token(42), token(43))
            .unwrap();
        assert_eq!(
            post(&base, "/peer-rpc", replay.event_json.clone())
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            post(&base, "/peer-rpc", replay.event_json).await.status(),
            StatusCode::CONFLICT
        );

        let reflection = {
            let host = DeviceIdentity::load_or_create(host_root.path()).unwrap();
            host.encrypt_event(
                credentials.public_key().unwrap().as_str(),
                PEER_RESPONSE_KIND,
                "{}",
                now,
            )
            .unwrap()
            .json
        };
        assert_eq!(
            post(&base, "/peer-rpc", reflection).await.status(),
            StatusCode::BAD_REQUEST
        );

        let stranger_root = tempfile::tempdir().unwrap();
        let stranger = test_owned_credentials(stranger_root.path(), OTHER, OTHER_OWNER);
        let unknown = stranger
            .encode_request_with_tokens(&host_key, health(), now, token(50), token(51))
            .unwrap();
        assert_eq!(
            post(&base, "/peer-rpc", unknown.event_json).await.status(),
            StatusCode::FORBIDDEN
        );
    }

    /// A Sunshine channel whose provision ends in one exact failure.
    struct ProvisionEndsIn(&'static str);

    impl crate::host::moonlight_certificate::MoonlightCertificateAdapter for ProvisionEndsIn {
        fn available(&self) -> bool {
            true
        }

        fn attest(&self, _host_uuid: &str) -> Result<bool, crate::RpcFailure> {
            Ok(true)
        }

        fn provision(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<crate::MoonlightCertificateProvisioned, crate::RpcFailure> {
            Err(crate::RpcFailure::new(self.0, "failed"))
        }

        fn revoke(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<bool, crate::RpcFailure> {
            Ok(true)
        }

        fn resize(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
            _display: &crate::launcher::plugin_launch::PluginDisplay,
        ) -> Result<crate::live_display::ViewerResize, crate::RpcFailure> {
            unreachable!("no resize in the provision tests")
        }
    }

    /// korrid may give up on a provision whose frame Sunshine still applies
    /// (no answer read, or one korrid cannot read). The grant must then stay,
    /// or Sunshine would trust a certificate that no grant names: no
    /// reconciliation could revoke it. A failure that proves Sunshine did not
    /// apply the frame records nothing.
    #[tokio::test]
    async fn a_provision_that_may_have_reached_sunshine_keeps_its_certificate_grant() {
        let (host_root, client_root, credentials, host_key, config) = setup();
        let client_key = DeviceIdentity::load_or_create(client_root.path())
            .unwrap()
            .device_public_key()
            .unwrap()
            .to_owned();
        let pem = "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n";
        for (at, (code, granted)) in [
            ("StreamCertificateControlTimeout", true),
            ("StreamCertificateControlFailed", true),
            ("StreamCertificateControlProtocol", true),
            ("StreamCertificateControlBusy", false),
            ("StreamCertificateControlUnavailable", false),
            ("StreamCertificateControlInvalid", false),
            ("HostMismatch", false),
            ("InvalidMoonlightClientCertificate", false),
            ("InvalidMoonlightHostUuid", false),
            ("StreamCertificateControlPersistenceFailed", false),
            ("StreamCertificateControlStateIntegrityFailed", false),
        ]
        .into_iter()
        .enumerate()
        {
            let app = crate::tests::secure_host_router_with_certificate_adapter_at(
                &config,
                host_root.path(),
                Arc::new(ProvisionEndsIn(code)),
                NOW,
            );
            let client = crate::upstream_native::NativeClient::new_secure_at(
                serve(app).await,
                host_key.clone(),
                credentials.clone(),
                NOW,
                token(100 + 2 * at as u8),
                token(101 + 2 * at as u8),
            );
            assert!(client
                .moonlight_certificate_provision("sunshine-host", pem)
                .await
                .is_err());
            let grant = Authorization::stream_client_grant(host_root.path(), &client_key).unwrap();
            assert_eq!(grant.is_some(), granted, "{code}");
            if let Some((host_uuid, certificate)) = grant {
                assert_eq!(
                    (host_uuid.as_str(), certificate.as_str()),
                    ("sunshine-host", pem)
                );
                Authorization::load(host_root.path())
                    .unwrap()
                    .remove_certificate_grant(&client_key)
                    .unwrap();
            }
        }
    }

    /// The grant always names the certificate that Sunshine trusts for the
    /// device. The same certificate again with a proven failure puts back
    /// the grant it replaced. Another certificate first retires the earlier
    /// one in Sunshine (#502): a proven failure then leaves no grant and no
    /// trust; an unknown outcome keeps the new grant.
    #[tokio::test]
    async fn a_proven_failure_leaves_the_grant_of_the_certificate_that_sunshine_trusts() {
        let earlier = "-----BEGIN CERTIFICATE-----\nearlier\n-----END CERTIFICATE-----\n";
        let newer = "-----BEGIN CERTIFICATE-----\nnewer\n-----END CERTIFICATE-----\n";
        for (code, asked, kept) in [
            ("HostMismatch", earlier, Some(earlier)),
            ("HostMismatch", newer, None),
            ("StreamCertificateControlTimeout", newer, Some(newer)),
        ] {
            let (host_root, client_root, credentials, host_key, config) = setup();
            let client_key = DeviceIdentity::load_or_create(client_root.path())
                .unwrap()
                .device_public_key()
                .unwrap()
                .to_owned();
            // The earlier certificate, applied: the device's grant names it.
            let applies = Arc::new(HeldProvision::default());
            applies.release();
            let app = crate::tests::secure_host_router_with_certificate_adapter_at(
                &config,
                host_root.path(),
                applies,
                NOW,
            );
            crate::upstream_native::NativeClient::new_secure_at(
                serve(app).await,
                host_key.clone(),
                credentials.clone(),
                NOW,
                token(130),
                token(131),
            )
            .moonlight_certificate_provision("sunshine-host", earlier)
            .await
            .unwrap();
            let app = crate::tests::secure_host_router_with_certificate_adapter_at(
                &config,
                host_root.path(),
                Arc::new(ProvisionEndsIn(code)),
                NOW,
            );
            let client = crate::upstream_native::NativeClient::new_secure_at(
                serve(app).await,
                host_key.clone(),
                credentials.clone(),
                NOW,
                token(132),
                token(133),
            );
            assert!(client
                .moonlight_certificate_provision("sunshine-host", asked)
                .await
                .is_err());
            assert_eq!(
                Authorization::stream_client_grant(host_root.path(), &client_key).unwrap(),
                kept.map(|kept| ("sunshine-host".to_owned(), kept.to_owned())),
                "{code} {asked}"
            );
        }
    }

    /// A Sunshine channel that records each certificate operation. The first
    /// provision can be held until the test lets it end, and can then fail;
    /// a revocation can fail. Everything else is applied.
    #[derive(Default)]
    struct ScriptedSunshine {
        calls: Mutex<Vec<String>>,
        hold_first_provision: bool,
        first_provision_fails: Option<&'static str>,
        revoke_fails: Option<&'static str>,
        // (the first provision is on its way, the test let it end)
        held: Mutex<(bool, bool)>,
        changed: std::sync::Condvar,
    }

    impl ScriptedSunshine {
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        async fn until_held(&self) {
            while !self.held.lock().unwrap().0 {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        }

        fn release(&self) {
            self.held.lock().unwrap().1 = true;
            self.changed.notify_all();
        }

        fn failure(code: &str) -> crate::RpcFailure {
            crate::RpcFailure::new(code, "failed")
        }
    }

    fn certificate_name(pem: &str) -> &str {
        pem.lines().nth(1).unwrap_or_default()
    }

    impl crate::host::moonlight_certificate::MoonlightCertificateAdapter for ScriptedSunshine {
        fn available(&self) -> bool {
            true
        }

        fn attest(&self, _host_uuid: &str) -> Result<bool, crate::RpcFailure> {
            Ok(true)
        }

        fn provision(
            &self,
            _host_uuid: &str,
            client_certificate: &str,
        ) -> Result<crate::MoonlightCertificateProvisioned, crate::RpcFailure> {
            let first = {
                let mut calls = self.calls.lock().unwrap();
                calls.push(format!(
                    "provision:{}",
                    certificate_name(client_certificate)
                ));
                calls
                    .iter()
                    .filter(|call| call.starts_with("provision:"))
                    .count()
                    == 1
            };
            if first && self.hold_first_provision {
                let mut held = self.held.lock().unwrap();
                held.0 = true;
                while !held.1 {
                    held = self.changed.wait(held).unwrap();
                }
            }
            match self.first_provision_fails.filter(|_| first) {
                Some(code) => Err(Self::failure(code)),
                None => Ok(crate::MoonlightCertificateProvisioned {
                    server_certificate:
                        "-----BEGIN CERTIFICATE-----\nserver\n-----END CERTIFICATE-----\n".into(),
                }),
            }
        }

        fn revoke(
            &self,
            host_uuid: &str,
            client_certificate: &str,
        ) -> Result<bool, crate::RpcFailure> {
            self.calls.lock().unwrap().push(format!(
                "revoke:{host_uuid}:{}",
                certificate_name(client_certificate)
            ));
            match self.revoke_fails {
                Some(code) => Err(Self::failure(code)),
                None => Ok(true),
            }
        }

        fn resize(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
            _display: &crate::launcher::plugin_launch::PluginDisplay,
        ) -> Result<crate::live_display::ViewerResize, crate::RpcFailure> {
            unreachable!("no resize in the provision tests")
        }
    }

    fn certificate_event(
        credentials: &PeerCredentials,
        host_key: &str,
        request: RpcRequest,
        at: u8,
    ) -> String {
        credentials
            .encode_request_with_tokens(host_key, request, NOW, token(at), token(at + 1))
            .unwrap()
            .event_json
    }

    fn provision_request(pem: &str) -> RpcRequest {
        RpcRequest::MoonlightCertificateProvision(crate::MoonlightCertificateProvisionRequest {
            host_uuid: "sunshine-host".into(),
            client_certificate: pem.into(),
        })
    }

    fn revoke_request(pem: &str) -> RpcRequest {
        RpcRequest::MoonlightCertificateRevoke(MoonlightCertificateRevokeRequest {
            host_uuid: "sunshine-host".into(),
            client_certificate: pem.into(),
        })
    }

    /// One device's certificate requests do not queue: while one runs, the
    /// next is answered busy at once and changes nothing. A queue would have
    /// no limit, and its waiting tasks would outlive their callers. Here the
    /// first provision is held and then fails with proof, so it undoes its
    /// grant; a second one of the same certificate must not have run between.
    #[tokio::test]
    async fn a_devices_certificate_request_is_busy_while_another_runs() {
        let (host_root, client_root, credentials, host_key, config) = setup();
        let client_key = DeviceIdentity::load_or_create(client_root.path())
            .unwrap()
            .device_public_key()
            .unwrap()
            .to_owned();
        let pem = "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n";
        let sunshine = Arc::new(ScriptedSunshine {
            hold_first_provision: true,
            first_provision_fails: Some("HostMismatch"),
            ..Default::default()
        });
        let server = crate::tests::secure_host_peer_server_with_certificate_adapter_at(
            &config,
            host_root.path(),
            sunshine.clone(),
            NOW,
        );
        let first = {
            let server = server.clone();
            let event = certificate_event(&credentials, &host_key, provision_request(pem), 160);
            tokio::spawn(async move { server.handle(&event, NOW, None).await })
        };
        sunshine.until_held().await;
        // Sunshine holds the first provision on a blocking thread until it is
        // released, so the answers are read first and checked after.
        let mut answers = Vec::new();
        for (at, request) in [(162, provision_request(pem)), (164, revoke_request(pem))] {
            let encoded = credentials
                .encode_request_with_tokens(&host_key, request, NOW, token(at), token(at + 1))
                .unwrap();
            let answer = tokio::time::timeout(
                std::time::Duration::from_secs(1),
                server.handle(&encoded.event_json, NOW, None),
            )
            .await;
            answers.push((encoded, answer));
        }
        sunshine.release();
        first.await.unwrap().unwrap();
        for (encoded, answer) in answers {
            let answer = answer
                .expect("answered at once, not queued behind the first")
                .unwrap();
            let failure = match credentials
                .decode_response(&host_key, &encoded, &answer, NOW)
                .unwrap()
            {
                RpcResponse::MoonlightCertificateProvision(
                    MoonlightCertificateProvisionOutcome::Err(failure),
                )
                | RpcResponse::MoonlightCertificateRevoke(
                    MoonlightCertificateRevokeOutcome::Err(failure),
                ) => failure,
                other => panic!("expected busy, got {other:?}"),
            };
            assert_eq!(failure.code, "StreamCertificateControlBusy");
        }
        // Only the first reached Sunshine; it failed with proof and undid its
        // grant. Sunshine trusts nothing, and no grant names anything.
        assert_eq!(sunshine.calls(), ["provision:client"]);
        assert_eq!(
            Authorization::stream_client_grant(host_root.path(), &client_key).unwrap(),
            None
        );
    }

    /// #502: a device has one grant. Before Sunshine trusts another of its
    /// certificates, it stops trusting the one that the grant names; only a
    /// confirmed revocation lets the new provision go.
    #[tokio::test]
    async fn another_certificate_is_trusted_only_after_the_earlier_one_is_revoked() {
        let earlier = "-----BEGIN CERTIFICATE-----\nearlier\n-----END CERTIFICATE-----\n";
        let newer = "-----BEGIN CERTIFICATE-----\nnewer\n-----END CERTIFICATE-----\n";
        for revoke_fails in [
            None,
            Some("StreamCertificateControlTimeout"),
            Some("StreamCertificateControlBusy"),
        ] {
            let (host_root, client_root, credentials, host_key, config) = setup();
            let client_key = DeviceIdentity::load_or_create(client_root.path())
                .unwrap()
                .device_public_key()
                .unwrap()
                .to_owned();
            let sunshine = Arc::new(ScriptedSunshine {
                revoke_fails,
                ..Default::default()
            });
            let server = crate::tests::secure_host_peer_server_with_certificate_adapter_at(
                &config,
                host_root.path(),
                sunshine.clone(),
                NOW,
            );
            for (at, pem) in [(170, earlier), (172, newer)] {
                server
                    .handle(
                        &certificate_event(&credentials, &host_key, provision_request(pem), at),
                        NOW,
                        None,
                    )
                    .await
                    .unwrap();
            }
            let (calls, kept) = match revoke_fails {
                None => (
                    vec![
                        "provision:earlier",
                        "revoke:sunshine-host:earlier",
                        "provision:newer",
                    ],
                    newer,
                ),
                // Unknown or refused: Sunshine may still trust the earlier
                // certificate, so its grant stays and the newer one waits.
                Some(_) => (
                    vec!["provision:earlier", "revoke:sunshine-host:earlier"],
                    earlier,
                ),
            };
            assert_eq!(sunshine.calls(), calls, "{revoke_fails:?}");
            assert_eq!(
                Authorization::stream_client_grant(host_root.path(), &client_key).unwrap(),
                Some(("sunshine-host".into(), kept.into())),
                "{revoke_fails:?}"
            );
        }
    }

    /// A revocation removes the caller's grant only when the grant names the
    /// certificate that it revoked.
    #[tokio::test]
    async fn a_revocation_removes_only_the_grant_of_the_certificate_it_revoked() {
        let (host_root, client_root, credentials, host_key, config) = setup();
        let client_key = DeviceIdentity::load_or_create(client_root.path())
            .unwrap()
            .device_public_key()
            .unwrap()
            .to_owned();
        let granted = "-----BEGIN CERTIFICATE-----\ngranted\n-----END CERTIFICATE-----\n";
        let other = "-----BEGIN CERTIFICATE-----\nother\n-----END CERTIFICATE-----\n";
        let sunshine = Arc::new(ScriptedSunshine::default());
        let server = crate::tests::secure_host_peer_server_with_certificate_adapter_at(
            &config,
            host_root.path(),
            sunshine.clone(),
            NOW,
        );
        let grant = || Authorization::stream_client_grant(host_root.path(), &client_key).unwrap();
        let send = |request, at| {
            let server = server.clone();
            let event = certificate_event(&credentials, &host_key, request, at);
            async move { server.handle(&event, NOW, None).await.unwrap() }
        };
        send(provision_request(granted), 180).await;
        send(revoke_request(other), 182).await;
        assert_eq!(grant(), Some(("sunshine-host".into(), granted.into())));
        send(revoke_request(granted), 184).await;
        assert_eq!(grant(), None);
    }

    /// #503: the identity switch revokes a device's grant with the device's
    /// lock held, as a provision does. A provision that Sunshine holds runs
    /// as one: the switch's revoke waits until it ends, and then revokes the
    /// certificate that the provision granted.
    #[tokio::test]
    async fn the_identity_switch_waits_for_a_provision_that_sunshine_holds() {
        let (host_root, client_root, credentials, host_key, config) = setup();
        let client_key = DeviceIdentity::load_or_create(client_root.path())
            .unwrap()
            .device_public_key()
            .unwrap()
            .to_owned();
        let pem = "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n";
        let sunshine = Arc::new(ScriptedSunshine {
            hold_first_provision: true,
            ..Default::default()
        });
        let server = crate::tests::secure_host_peer_server_with_certificate_adapter_at(
            &config,
            host_root.path(),
            sunshine.clone(),
            NOW,
        );
        let provision = {
            let server = server.clone();
            let event = certificate_event(&credentials, &host_key, provision_request(pem), 190);
            tokio::spawn(async move { server.handle(&event, NOW, None).await })
        };
        sunshine.until_held().await;
        let mut switch = tokio::spawn(crate::identity_switch::revoke_stream_client_trust(
            server.authorization.clone(),
            sunshine.clone(),
        ));
        // Sunshine holds the provision on a blocking thread until it is
        // released, so what happened meanwhile is read first and checked after.
        let early = tokio::time::timeout(std::time::Duration::from_millis(300), &mut switch)
            .await
            .ok();
        let while_held = sunshine.calls();
        sunshine.release();
        provision.await.unwrap().unwrap();
        let waited = early.is_none();
        match early {
            Some(switched) => switched,
            None => switch.await,
        }
        .unwrap()
        .unwrap();
        assert!(
            waited,
            "the switch waits for the device while it provisions"
        );
        assert_eq!(while_held, ["provision:client"]);
        assert_eq!(
            sunshine.calls(),
            ["provision:client", "revoke:sunshine-host:client"]
        );
        assert_eq!(
            Authorization::stream_client_grant(host_root.path(), &client_key).unwrap(),
            None
        );
    }

    /// #503: the identity switch removes a grant only after Sunshine
    /// confirmed its revoke. The reset that follows the switch removes no
    /// grant: a grant that is still there names a certificate that Sunshine
    /// may trust, and reconciliation revokes it under the new owner.
    #[tokio::test]
    async fn the_identity_switch_keeps_a_grant_that_sunshine_did_not_revoke() {
        let (host_root, client_root, credentials, host_key, config) = setup();
        let client_key = DeviceIdentity::load_or_create(client_root.path())
            .unwrap()
            .device_public_key()
            .unwrap()
            .to_owned();
        let pem = "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n";
        let sunshine = Arc::new(ScriptedSunshine {
            revoke_fails: Some("StreamCertificateControlTimeout"),
            ..Default::default()
        });
        let server = crate::tests::secure_host_peer_server_with_certificate_adapter_at(
            &config,
            host_root.path(),
            sunshine.clone(),
            NOW,
        );
        server
            .handle(
                &certificate_event(&credentials, &host_key, provision_request(pem), 192),
                NOW,
                None,
            )
            .await
            .unwrap();
        let granted = Some(("sunshine-host".to_owned(), pem.to_owned()));
        assert!(crate::identity_switch::revoke_stream_client_trust(
            server.authorization.clone(),
            sunshine.clone(),
        )
        .await
        .is_err());
        assert_eq!(
            sunshine.calls(),
            ["provision:client", "revoke:sunshine-host:client"]
        );
        assert_eq!(
            Authorization::stream_client_grant(host_root.path(), &client_key).unwrap(),
            granted
        );
        server.authorization.reset_after_identity_switch().unwrap();
        assert_eq!(
            Authorization::stream_client_grant(host_root.path(), &client_key).unwrap(),
            granted
        );
    }

    /// A Sunshine channel whose provision runs until the test lets it end.
    #[derive(Default)]
    struct HeldProvision {
        // (the frame is on its way, the test let it end, Sunshine applied it)
        state: Mutex<(bool, bool, bool)>,
        changed: std::sync::Condvar,
    }

    impl HeldProvision {
        async fn until(&self, done: impl Fn(&(bool, bool, bool)) -> bool) {
            while !done(&self.state.lock().unwrap()) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        }

        fn release(&self) {
            self.state.lock().unwrap().1 = true;
            self.changed.notify_all();
        }
    }

    impl crate::host::moonlight_certificate::MoonlightCertificateAdapter for HeldProvision {
        fn available(&self) -> bool {
            true
        }

        fn attest(&self, _host_uuid: &str) -> Result<bool, crate::RpcFailure> {
            Ok(true)
        }

        fn provision(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<crate::MoonlightCertificateProvisioned, crate::RpcFailure> {
            let mut state = self.state.lock().unwrap();
            state.0 = true;
            while !state.1 {
                state = self.changed.wait(state).unwrap();
            }
            state.2 = true;
            Ok(crate::MoonlightCertificateProvisioned {
                server_certificate:
                    "-----BEGIN CERTIFICATE-----\nserver\n-----END CERTIFICATE-----\n".into(),
            })
        }

        fn revoke(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
        ) -> Result<bool, crate::RpcFailure> {
            Ok(true)
        }

        fn resize(
            &self,
            _host_uuid: &str,
            _client_certificate: &str,
            _display: &crate::launcher::plugin_launch::PluginDisplay,
        ) -> Result<crate::live_display::ViewerResize, crate::RpcFailure> {
            unreachable!("no resize in the provision tests")
        }
    }

    /// The caller gives up (NATIVE_RPC_TIMEOUT), and hyper or the iroh path
    /// drops the request's handler. The blocking provision still sends its
    /// frame, and Sunshine applies it. Its grant must already exist.
    #[tokio::test]
    async fn a_provision_whose_caller_went_away_keeps_its_certificate_grant() {
        let (host_root, client_root, credentials, host_key, config) = setup();
        let client_key = DeviceIdentity::load_or_create(client_root.path())
            .unwrap()
            .device_public_key()
            .unwrap()
            .to_owned();
        let pem = "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n";
        let held = Arc::new(HeldProvision::default());
        let server = crate::tests::secure_host_peer_server_with_certificate_adapter_at(
            &config,
            host_root.path(),
            held.clone(),
            NOW,
        );
        let event = credentials
            .encode_request_with_tokens(
                &host_key,
                RpcRequest::MoonlightCertificateProvision(
                    crate::MoonlightCertificateProvisionRequest {
                        host_uuid: "sunshine-host".into(),
                        client_certificate: pem.into(),
                    },
                ),
                NOW,
                token(150),
                token(151),
            )
            .unwrap()
            .event_json;
        let handling = tokio::spawn(async move { server.handle(&event, NOW, None).await });
        held.until(|state| state.0).await;
        handling.abort();
        assert!(handling.await.unwrap_err().is_cancelled());
        held.release();
        held.until(|state| state.2).await;
        assert_eq!(
            Authorization::stream_client_grant(host_root.path(), &client_key).unwrap(),
            Some(("sunshine-host".into(), pem.into()))
        );
    }

    #[tokio::test]
    async fn security_mutation_nonce_survives_server_restart() {
        let (host_root, _client_root, credentials, host_key, config) = setup();
        let now = NOW;
        let encoded = credentials
            .encode_request_with_tokens(
                &host_key,
                RpcRequest::MoonlightCertificateProvision(
                    crate::MoonlightCertificateProvisionRequest {
                        host_uuid: "sunshine-host".into(),
                        client_certificate:
                            "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n"
                                .into(),
                    },
                ),
                now,
                token(60),
                token(61),
            )
            .unwrap();
        let first = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        assert_eq!(
            post(&first, "/peer-rpc", encoded.event_json.clone())
                .await
                .status(),
            StatusCode::OK
        );
        let restarted = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        assert_eq!(
            post(&restarted, "/peer-rpc", encoded.event_json)
                .await
                .status(),
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn session_stop_nonce_survives_server_restart() {
        let (host_root, _client_root, credentials, host_key, config) = setup();
        let encoded = credentials
            .encode_request_with_tokens(
                &host_key,
                RpcRequest::SessionEnd(crate::SessionEndRequest {
                    force: None,
                    expected_launch_id: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
                }),
                NOW,
                token(62),
                token(63),
            )
            .unwrap();
        let first = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        assert_eq!(
            post(&first, "/peer-rpc", encoded.event_json.clone())
                .await
                .status(),
            StatusCode::OK
        );
        let restarted = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        assert_eq!(
            post(&restarted, "/peer-rpc", encoded.event_json)
                .await
                .status(),
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn launch_settings_set_nonce_survives_server_restart() {
        let (host_root, _client_root, credentials, host_key, config) = setup();
        let encoded = credentials
            .encode_request_with_tokens(
                &host_key,
                RpcRequest::LaunchSettingsSet(crate::launch_settings::LaunchSetRequest {
                    clear: false,
                    place: crate::launch_settings::LaunchPlace {
                        layer: crate::launch_settings::LaunchLayer::Game("neverball".into()),
                        scope: crate::launch_settings::LaunchRunnerScope::Any,
                    },
                    path: crate::launch_settings::LaunchPath::CpuMax,
                    value: Some(serde_json::json!(60)),
                    expected_revision: String::new(),
                    holder: None,
                }),
                NOW,
                token(64),
                token(65),
            )
            .unwrap();
        let first = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        assert_eq!(
            post(&first, "/peer-rpc", encoded.event_json.clone())
                .await
                .status(),
            StatusCode::OK
        );
        let restarted = serve(crate::secure_host_router_with_in_memory_units_at(
            &config,
            host_root.path(),
            NOW,
        ))
        .await;
        assert_eq!(
            post(&restarted, "/peer-rpc", encoded.event_json)
                .await
                .status(),
            StatusCode::CONFLICT
        );
    }

    #[test]
    fn response_must_bind_request_id_nonce_sender_and_recipient() {
        let (host_root, _client_root, credentials, host_key, _config) = setup();
        let now = NOW;
        let request = credentials
            .encode_request_with_tokens(
                &host_key,
                RpcRequest::Health(crate::HealthRequest {}),
                now,
                token(70),
                token(71),
            )
            .unwrap();
        let host = DeviceIdentity::load_or_create(host_root.path()).unwrap();
        let response = PeerResponseEnvelope {
            version: PEER_RPC_VERSION,
            recipient: credentials.public_key().unwrap(),
            request_id: request.request_id.clone(),
            request_event_id: request.event_id.clone(),
            request_nonce: request.nonce.clone(),
            response: RpcResponse::Health(crate::HealthOutcome::Ok(crate::Health {
                version: "test".into(),
            })),
        };
        let mut wrong_request_id = response.clone();
        wrong_request_id.request_id = token(72);
        let mut wrong_event_id = response.clone();
        wrong_event_id.request_event_id = token(73);
        let mut wrong_nonce = response.clone();
        wrong_nonce.request_nonce = token(74);
        let mut wrong_recipient = response.clone();
        wrong_recipient.recipient = host_key.clone();
        for invalid in [
            wrong_request_id,
            wrong_event_id,
            wrong_nonce,
            wrong_recipient,
        ] {
            let event = host
                .encrypt_event(
                    credentials.public_key().unwrap().as_str(),
                    PEER_RESPONSE_KIND,
                    &serde_json::to_string(&invalid).unwrap(),
                    now,
                )
                .unwrap();
            assert!(matches!(
                credentials.decode_response(&host_key, &request, &event.json, now),
                Err(PeerRpcError::Binding)
            ));
        }

        let multiple_recipients = encrypted_event_with_recipients(
            HOST,
            CLIENT,
            OTHER,
            PEER_RESPONSE_KIND,
            &serde_json::to_string(&response).unwrap(),
        );
        assert!(matches!(
            credentials.decode_response(&host_key, &request, &multiple_recipients, now),
            Err(PeerRpcError::Binding)
        ));

        let stranger = Keys::parse(OTHER).unwrap();
        let wrong_sender = EventBuilder::new(
            Kind::Custom(PEER_RESPONSE_KIND),
            nip44::encrypt(
                stranger.secret_key(),
                &Keys::parse(CLIENT).unwrap().public_key(),
                serde_json::to_string(&response).unwrap().as_bytes(),
                Nip44Version::V2,
            )
            .unwrap(),
        )
        .tag(Tag::public_key(Keys::parse(CLIENT).unwrap().public_key()))
        .custom_created_at(Timestamp::from(now))
        .finalize(&stranger)
        .unwrap()
        .as_json();
        assert!(matches!(
            credentials.decode_response(&host_key, &request, &wrong_sender, now),
            Err(PeerRpcError::WrongKind)
        ));
    }
}
