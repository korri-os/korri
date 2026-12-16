//! Offline peer authorization and Sunshine trust reconciliation.
//!
//! This module owns principal resolution, the exhaustive RPC policy, signed
//! revocation state, exact certificate grants, and the pure reconciliation
//! decision. Peer transport verifies and decrypts an envelope before calling
//! this boundary. RPC handlers receive only an authorized dispatch context.

mod standing;

use crate::{
    identity::{DeviceIdentity, IdentityState, OwnerStatementStatus, VerifiedOwnerStatement},
    RpcRequest,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub const PERSON_PASS_EVENT_KIND: u16 = 30_079;
pub const STREAM_LAUNCH_SCOPE: &str = "stream.launch";
pub const CATALOG_READ_SCOPE: &str = "catalog.read";
pub const MAX_PERSON_PASS_LIFETIME_SECONDS: u64 = 24 * 60 * 60;

const NIP_09_DELETION_KIND: u16 = 5;
const OWNER_EVENT_KIND: u16 = 30_078;
const PASS_ADDRESS_PREFIX: &str = "org.korri.person-pass:";
const REVOCATION_DIRECTORY: &str = "identity/authorization-revocations";
const CERTIFICATE_DIRECTORY: &str = "identity/peer-certificates";
const MAX_EVENT_BYTES: usize = 64 * 1024;
const MAX_GRANT_BYTES: usize = 128 * 1024;
const CLOCK_SKEW_SECONDS: u64 = 120;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Scope {
    CatalogRead,
    StreamLaunch,
}

impl Scope {
    fn parse(value: &str) -> Option<Self> {
        match value {
            CATALOG_READ_SCOPE => Some(Self::CatalogRead),
            STREAM_LAUNCH_SCOPE => Some(Self::StreamLaunch),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersonPass {
    pub event_id: String,
    pub event_json: String,
    pub expires_at: u64,
    pub scopes: Vec<Scope>,
    /// The person the pass names: the `d` tag address after
    /// `org.korri.person-pass:`, verified as 32-byte lowercase hex.
    pub person_public_key: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Principal {
    OwnerDevice {
        device_public_key: String,
        owner_statement: String,
        /// The verified person key of `owner_statement`: its author, or the
        /// person key its vouch chain ends in. It equals the local owner key
        /// by construction.
        owner_public_key: String,
    },
    Household {
        device_public_key: String,
        owner_statement: String,
        person_pass: PersonPass,
    },
    Guest {
        device_public_key: String,
        owner_statement: String,
        person_pass: PersonPass,
    },
    Unknown {
        device_public_key: String,
    },
}

impl Principal {
    pub fn device_public_key(&self) -> &str {
        match self {
            Self::OwnerDevice {
                device_public_key, ..
            }
            | Self::Household {
                device_public_key, ..
            }
            | Self::Guest {
                device_public_key, ..
            }
            | Self::Unknown { device_public_key } => device_public_key,
        }
    }

    /// The authenticated person behind this principal. An owner device acts
    /// for the owner; a pass holder acts for the person the pass names. An
    /// unknown peer has no person. This value never comes from an RPC
    /// payload.
    pub fn person_public_key(&self) -> Option<&str> {
        match self {
            Self::OwnerDevice {
                owner_public_key, ..
            } => Some(owner_public_key),
            Self::Household { person_pass, .. } | Self::Guest { person_pass, .. } => {
                Some(&person_pass.person_public_key)
            }
            Self::Unknown { .. } => None,
        }
    }

    fn has_scope(&self, expected: Scope) -> bool {
        match self {
            Self::Household { person_pass, .. } | Self::Guest { person_pass, .. } => {
                person_pass.scopes.contains(&expected)
            }
            Self::OwnerDevice { .. } | Self::Unknown { .. } => false,
        }
    }
}

/// Local sessions have no peer starter. Authority never falls back to owner.
pub(crate) fn require_session_starter(
    device: &str,
    starter: Option<&str>,
) -> Result<(), crate::RpcFailure> {
    if starter == Some(device) {
        Ok(())
    } else {
        Err(crate::RpcFailure::new(
            "NotSessionStarter",
            "Only the device that started this session can control it.",
        ))
    }
}

impl AuthorizationContext {
    pub(crate) fn starting_device(&self) -> Option<String> {
        match self {
            Self::Peer(principal) => Some(principal.device_public_key().into()),
            _ => None,
        }
    }

    /// The authenticated person for a call. Local surfaces act for the
    /// device owner, so they take the local owner key when the device is
    /// owned. Trust reconciliation is not a person.
    pub fn person_public_key<'a>(&'a self, local_owner: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::LocalSurfaceHost | Self::LocalCli | Self::LocalUnixControl => local_owner,
            Self::Peer(principal) => principal.person_public_key(),
            Self::TrustReconciliation => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuthorizationContext {
    LocalSurfaceHost,
    LocalCli,
    LocalUnixControl,
    Peer(Principal),
    TrustReconciliation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeerPolicy {
    LocalSurfaceHostOnly,
    /// Person surfaces and verified owner devices, never inputd or reconciliation.
    LocalSurfaceHostOrOwnerDevice,
    LocalOnly,
    OwnerDeviceOnly,
    /// ADR 0077 and ADR 0092: the owner's devices and family members'
    /// devices, with no prompt. Never a guest.
    OwnerOrHouseholdDevice,
    ExplicitScope(Scope),
    CatalogOrStreamScope,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("RPC request is not authorized")]
pub struct AuthorizationDenied;

#[derive(Debug, thiserror::Error)]
pub enum AuthorizationError {
    #[error("authorization evidence is invalid")]
    InvalidEvidence,
    #[error("authorization storage is unavailable")]
    Storage,
}

/// The complete peer policy table. A new `RpcRequest` variant cannot compile
/// until this mapping receives an explicit policy.
pub fn policy_for(request: &RpcRequest) -> PeerPolicy {
    match request {
        RpcRequest::SaveHeads(_)
        | RpcRequest::SaveRecords(_)
        | RpcRequest::SaveInUse(_)
        | RpcRequest::SaveObject(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::NetworkStatus(_)
        | RpcRequest::WifiScan(_)
        | RpcRequest::WifiConnect(_)
        | RpcRequest::WifiConnectHidden(_)
        | RpcRequest::OnboardingStatus(_)
        | RpcRequest::OnboardingFinish(_)
        | RpcRequest::OnboardingRestart(_) => PeerPolicy::LocalSurfaceHostOnly,
        RpcRequest::CatalogSnapshot(_) => PeerPolicy::CatalogOrStreamScope,
        RpcRequest::MoonlightCertificateAttest(_) | RpcRequest::MoonlightCertificateProvision(_) => {
            PeerPolicy::ExplicitScope(Scope::StreamLaunch)
        }
        RpcRequest::MoonlightCertificateRevoke(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::SessionStreamPlay(_) | RpcRequest::SessionNetplay(_) => {
            PeerPolicy::OwnerDeviceOnly
        }
        RpcRequest::InstallManifest(_) | RpcRequest::InstallPiece(_) => {
            PeerPolicy::OwnerOrHouseholdDevice
        }
        RpcRequest::InvitesList(_)
        | RpcRequest::InvitesNetplay(_)
        | RpcRequest::InvitesStreamPlay(_)
        | RpcRequest::InvitesDismiss(_) => PeerPolicy::LocalOnly,
        // One-launch values change how the holder runs the game (ADR 0066):
        // only a device of the holder's owner may send them, as with the
        // launch-settings calls below. A pass with the stream scope may not.
        RpcRequest::SessionPrepare(request) if request.launch.is_some() => {
            PeerPolicy::OwnerDeviceOnly
        }
        RpcRequest::SessionPrepare(_)
        | RpcRequest::SessionViewerDisplay(_)
        | RpcRequest::SessionViewerResize(_) => PeerPolicy::ExplicitScope(Scope::StreamLaunch),
        RpcRequest::SavesStatus(_)
        | RpcRequest::SavesHistory(_)
        | RpcRequest::SavesChoose(_)
        | RpcRequest::SavesRestore(_)
        | RpcRequest::SavesCheck(_)
        | RpcRequest::SavesCloud(_)
        | RpcRequest::LudusaviLocations(_)
        | RpcRequest::LibraryPaths(_)
        | RpcRequest::LibraryProgram(_) => PeerPolicy::LocalOnly,
        RpcRequest::AcquisitionStatus(_)
        | RpcRequest::AcquisitionStart(_)
        | RpcRequest::AcquisitionDownload(_)
        | RpcRequest::AcquisitionCancel(_)
        | RpcRequest::AcquisitionRemove(_)
        | RpcRequest::AcquisitionProviders(_)
        | RpcRequest::AcquisitionSearch(_)
        | RpcRequest::AcquisitionDetails(_)
        | RpcRequest::AcquisitionAcquire(_)
        | RpcRequest::AcquisitionAcquireStatus(_)
        | RpcRequest::AcquisitionAcquireCancel(_) => PeerPolicy::LocalSurfaceHostOnly,
        RpcRequest::SessionReserve(_)
        | RpcRequest::SessionStart(_)
        | RpcRequest::SessionCancel(_) => PeerPolicy::LocalOnly,
        RpcRequest::SessionStatus(_) | RpcRequest::SessionEvents(_) | RpcRequest::SessionControls(_) => {
            PeerPolicy::ExplicitScope(Scope::StreamLaunch)
        }
        RpcRequest::SessionControlInvoke(_) => PeerPolicy::ExplicitScope(Scope::StreamLaunch),
        RpcRequest::SessionEnd(request) if request.force.unwrap_or(false) => {
            PeerPolicy::OwnerDeviceOnly
        }
        RpcRequest::SessionEnd(_) => PeerPolicy::ExplicitScope(Scope::StreamLaunch),
        RpcRequest::SessionLeave(_) | RpcRequest::WatchingLeave(_) => {
            PeerPolicy::ExplicitScope(Scope::StreamLaunch)
        }
        RpcRequest::SessionResume(_) => PeerPolicy::ExplicitScope(Scope::StreamLaunch),
        RpcRequest::SessionViewer(_) => PeerPolicy::LocalSurfaceHostOnly,
        RpcRequest::SourceStatus(_) => PeerPolicy::CatalogOrStreamScope,
        RpcRequest::PeerList(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::GameRoutes(_)
        | RpcRequest::LaunchSettingsSnapshot(_)
        | RpcRequest::LaunchSettingsSet(_)
        | RpcRequest::LaunchProfileSave(_)
        | RpcRequest::LaunchProfileRemove(_)
        | RpcRequest::LaunchProfileSelect(_)
        | RpcRequest::SelectedGameLaunch(_)
        | RpcRequest::LibraryFolderAdd(_)
        | RpcRequest::LibraryFolderChange(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::LocalGamesList(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::DisplayWake(_) | RpcRequest::DisplayIdle(_) | RpcRequest::DisplaySwap(_) | RpcRequest::CompanionPower(_) => PeerPolicy::LocalOnly,
        RpcRequest::SurfaceDisplays(_)
        | RpcRequest::SurfaceModel(_)
        | RpcRequest::SurfaceRequest(_)
        | RpcRequest::SurfacePreferences(_)
        | RpcRequest::SurfaceDeclare(_) => PeerPolicy::LocalSurfaceHostOnly,
        RpcRequest::Health(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::LibraryFoldersSnapshot(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::AttentionList(_)
        | RpcRequest::AttentionAssign(_)
        | RpcRequest::AttentionIgnore(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::LibraryFolderRemove(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::LibraryFoldersRescan(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::SettingsSnapshot(_) => PeerPolicy::OwnerDeviceOnly,
        RpcRequest::SettingsUpdate(_) => PeerPolicy::OwnerDeviceOnly,
        // ADR 0034: a person's other device may set a device's plugin secret.
        RpcRequest::CredentialSet(_) | RpcRequest::CredentialClear(_) => {
            PeerPolicy::OwnerDeviceOnly
        }
        // ADR 0121: a question sends data to a third party and costs quota.
        // The first caller is the CLI on the device.
        RpcRequest::AiAsk(_) => PeerPolicy::LocalOnly,
        RpcRequest::SaveDetection(_) => PeerPolicy::LocalOnly,
        RpcRequest::OwnerBindingSnapshot(_) | RpcRequest::OwnerBindingStart(_) => {
            PeerPolicy::LocalSurfaceHostOnly
        }
        // Recovery words reach korrid only from a person at this device
        // (ADR 0082): the shell or the CLI, never inputd's control socket.
        RpcRequest::IdentityWordsSwitch(_)
        | RpcRequest::OnboardingRecoveryWords(_)
        | RpcRequest::OnboardingConfirmWords(_) => PeerPolicy::LocalSurfaceHostOnly,
        RpcRequest::IdentityStatus(_) | RpcRequest::IdentityNip46Switch(_) => {
            PeerPolicy::LocalOnly
        }
        // A join binds this device or vouches for another (ADR 0069). The
        // person does it at the device; no peer may start or answer it.
        RpcRequest::JoinStart(_)
        | RpcRequest::JoinEnter(_)
        | RpcRequest::JoinStatus(_)
        | RpcRequest::JoinAccept(_) => PeerPolicy::LocalOnly,
        // A removal is signed by this device for the person at it (ADR 0071).
        RpcRequest::DeviceRemove(_) => PeerPolicy::LocalOnly,
        // ADR 0031: root plugin administration also accepts verified owner
        // devices. The root host performs every install (ADR 0107, 0117).
        RpcRequest::PluginRepositories(_)
        | RpcRequest::PluginRepositoryAdd(_)
        | RpcRequest::PluginRepositoryRemove(_)
        | RpcRequest::PluginCatalog(_)
        | RpcRequest::PluginInspect(_)
        | RpcRequest::PluginInstall(_)
        | RpcRequest::PluginUpdate(_)
        // ADR 0094: this device's surface host reads a stored image on
        // `/game-assets-object`, and a device of this owner reads one on
        // `/peer-game-assets-object`. Art never leaves one owner's devices.
        | RpcRequest::GameAssetObject(_) => PeerPolicy::LocalSurfaceHostOrOwnerDevice,
    }
}

pub fn authorize(
    context: &AuthorizationContext,
    request: &RpcRequest,
) -> Result<(), AuthorizationDenied> {
    let allowed = match context {
        AuthorizationContext::LocalSurfaceHost | AuthorizationContext::LocalCli => true,
        // Installs are served to peer devices only (ADR 0092): neither
        // inputd's control socket nor trust reconciliation asks for one.
        AuthorizationContext::LocalUnixControl => !matches!(
            policy_for(request),
            PeerPolicy::LocalSurfaceHostOnly
                | PeerPolicy::LocalSurfaceHostOrOwnerDevice
                | PeerPolicy::OwnerOrHouseholdDevice
        ),
        AuthorizationContext::TrustReconciliation => !matches!(
            policy_for(request),
            PeerPolicy::LocalOnly
                | PeerPolicy::LocalSurfaceHostOnly
                | PeerPolicy::LocalSurfaceHostOrOwnerDevice
                | PeerPolicy::OwnerOrHouseholdDevice
        ),
        AuthorizationContext::Peer(Principal::OwnerDevice { .. }) => !matches!(
            policy_for(request),
            PeerPolicy::LocalOnly | PeerPolicy::LocalSurfaceHostOnly
        ),
        AuthorizationContext::Peer(principal @ Principal::Household { .. })
        | AuthorizationContext::Peer(principal @ Principal::Guest { .. }) => {
            match policy_for(request) {
                PeerPolicy::LocalOnly
                | PeerPolicy::LocalSurfaceHostOnly
                | PeerPolicy::LocalSurfaceHostOrOwnerDevice
                | PeerPolicy::OwnerDeviceOnly => false,
                PeerPolicy::OwnerOrHouseholdDevice => {
                    matches!(principal, Principal::Household { .. })
                }
                PeerPolicy::ExplicitScope(scope) => principal.has_scope(scope),
                PeerPolicy::CatalogOrStreamScope => {
                    principal.has_scope(Scope::CatalogRead)
                        || principal.has_scope(Scope::StreamLaunch)
                }
            }
        }
        AuthorizationContext::Peer(Principal::Unknown { .. }) => false,
    };
    allowed.then_some(()).ok_or(AuthorizationDenied)
}

pub fn is_security_mutation(request: &RpcRequest) -> bool {
    matches!(
        request,
        RpcRequest::WifiScan(_)
            | RpcRequest::WifiConnect(_)
            | RpcRequest::WifiConnectHidden(_)
            | RpcRequest::OnboardingFinish(_)
            | RpcRequest::OnboardingRestart(_)
            | RpcRequest::SelectedGameLaunch(_)
            | RpcRequest::SessionEnd(_)
            | RpcRequest::SessionControlInvoke(_)
            | RpcRequest::SessionLeave(_)
            | RpcRequest::WatchingLeave(_)
            | RpcRequest::SessionResume(_)
            | RpcRequest::MoonlightCertificateProvision(_)
            | RpcRequest::MoonlightCertificateRevoke(_)
            | RpcRequest::LibraryFolderAdd(_)
            | RpcRequest::LibraryFolderChange(_)
            | RpcRequest::AttentionAssign(_)
            | RpcRequest::AttentionIgnore(_)
            | RpcRequest::LibraryFolderRemove(_)
            | RpcRequest::LibraryFoldersRescan(_)
            | RpcRequest::SettingsUpdate(_)
            | RpcRequest::LaunchSettingsSet(_)
            | RpcRequest::LaunchProfileSave(_)
            | RpcRequest::LaunchProfileRemove(_)
            | RpcRequest::LaunchProfileSelect(_)
            | RpcRequest::CredentialSet(_)
            | RpcRequest::CredentialClear(_)
            | RpcRequest::OnboardingRecoveryWords(_)
            | RpcRequest::OnboardingConfirmWords(_)
            | RpcRequest::IdentityWordsSwitch(_)
            | RpcRequest::IdentityNip46Switch(_)
            | RpcRequest::JoinStart(_)
            | RpcRequest::JoinEnter(_)
            | RpcRequest::JoinAccept(_)
            | RpcRequest::DeviceRemove(_)
            | RpcRequest::PluginRepositoryAdd(_)
            | RpcRequest::PluginRepositoryRemove(_)
            | RpcRequest::PluginInspect(_)
            | RpcRequest::PluginInstall(_)
            | RpcRequest::PluginUpdate(_)
    )
}

#[derive(Clone)]
pub struct Authorization {
    state: Arc<Mutex<AuthorizationState>>,
    revocation_directory: PathBuf,
    certificate_directory: PathBuf,
    certificate_locks: DeviceCertificateLocks,
}

/// One lock for each device's certificate work: its provisions, its
/// revocations, their reconciliation, and the identity switch's revocation
/// of its grant. A device's grant write, the exchange with Sunshine and any
/// undo run as one, so that no other of its operations can come between
/// them. Everyone who shares an `Authorization` shares its locks. Take a
/// lock before the socket turn (`host/moonlight_certificate.rs`), never
/// while holding one, and hold one device's lock at a time.
#[derive(Clone, Default)]
pub(crate) struct DeviceCertificateLocks(Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>);

impl DeviceCertificateLocks {
    fn device(&self, device_public_key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A lock that no operation holds or waits for is not needed.
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        locks
            .entry(device_public_key.to_owned())
            .or_default()
            .clone()
    }

    /// Waits for the device. Reconciliation waits in the request's own
    /// handler, so its wait ends with that handler. The identity switch waits
    /// in its own task.
    pub(crate) async fn lock(&self, device_public_key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        self.device(device_public_key).lock_owned().await
    }

    /// The device, or None while another operation holds it.
    pub(crate) fn try_lock(
        &self,
        device_public_key: &str,
    ) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        self.device(device_public_key).try_lock_owned().ok()
    }
}

struct AuthorizationState {
    revocations: Vec<Revocation>,
    // Negative evidence takes effect before I/O. Only synced events leave this
    // in-memory set; duplicate inputs must still retry failed persistence.
    pending_revocations: HashSet<String>,
}

#[derive(Clone)]
pub struct AuthorizationAttempt {
    context: AuthorizationContext,
    revocations: Vec<Revocation>,
}

impl AuthorizationAttempt {
    pub fn context(&self) -> &AuthorizationContext {
        &self.context
    }

    /// Whether this attempt's own candidate revocations revoke the device
    /// of one owner statement, which may carry the person key's undo.
    pub fn revokes_device(&self, statement: &VerifiedOwnerStatement) -> bool {
        standing::statement_device_revoked(&self.revocations, statement)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CertificateRevocation {
    pub device_public_key: String,
    pub host_uuid: String,
    pub client_certificate: String,
}

#[derive(Clone, Debug)]
struct Revocation {
    event_id: String,
    event_json: String,
    author: String,
    target: RevocationTarget,
    /// Set for a removal that an owned device signed (ADR 0071).
    device_signed: Option<standing::DeviceSigned>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum RevocationTarget {
    OwnerDevice(String),
    PersonPass(String),
}

/// A grant written before its provision was sent (`begin_certificate_grant`).
#[derive(Debug)]
pub struct PendingCertificateGrant {
    device_public_key: String,
    written: Vec<u8>,
    replaced: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CertificateGrant {
    host_uuid: String,
    client_certificate: String,
    authorization: CertificateAuthorization,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum CertificateAuthorization {
    OwnerDevice {
        owner_statement: String,
    },
    PersonPass {
        owner_statement: String,
        person_pass: String,
    },
}

impl Authorization {
    pub fn load(private_state_root: &Path) -> Result<Self, AuthorizationError> {
        let revocation_directory = private_state_root.join(REVOCATION_DIRECTORY);
        let certificate_directory = private_state_root.join(CERTIFICATE_DIRECTORY);
        prepare_private_directory(&revocation_directory)?;
        prepare_private_directory(&certificate_directory)?;
        let revocations = load_revocations(&revocation_directory)?;
        Ok(Self {
            state: Arc::new(Mutex::new(AuthorizationState {
                revocations,
                pending_revocations: HashSet::new(),
            })),
            revocation_directory,
            certificate_directory,
            certificate_locks: DeviceCertificateLocks::default(),
        })
    }

    pub(crate) fn certificate_locks(&self) -> &DeviceCertificateLocks {
        &self.certificate_locks
    }

    /// Outbound static routes lack an owner statement, but cannot override
    /// terminal device revocations accepted by this shared authority. With
    /// no statement there is no undo of a removal a device signed either.
    pub fn is_device_revoked(&self, owner: &str, device: &str) -> Result<bool, AuthorizationError> {
        let state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        Ok(standing::device_revoked(
            &state.revocations,
            owner,
            device,
            None,
        ))
    }

    /// Whether the device of a verified owner statement is revoked. The
    /// statement may carry the person key's undo; its vouchers are not checked.
    pub fn is_statement_device_revoked(
        &self,
        statement: &VerifiedOwnerStatement,
    ) -> Result<bool, AuthorizationError> {
        let state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        Ok(standing::statement_device_revoked(
            &state.revocations,
            statement,
        ))
    }

    /// Whether a verified owner statement no longer binds its device.
    pub fn is_statement_revoked(
        &self,
        statement: &VerifiedOwnerStatement,
    ) -> Result<bool, AuthorizationError> {
        let state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        Ok(standing::statement_revoked(&state.revocations, statement))
    }

    /// The removals `remover` signed (ADR 0071), each as the removal event
    /// alone, so the remover can publish them again.
    pub fn removals_by(&self, remover: &str) -> Result<Vec<String>, AuthorizationError> {
        let state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        Ok(standing::removals_by(&state.revocations, remover))
    }

    /// The devices that have a certificate grant, in the order of their keys.
    pub fn certificate_grant_devices(&self) -> Result<Vec<String>, AuthorizationError> {
        self.certificate_grants()
            .map(|grants| grants.into_iter().map(|(device, _)| device).collect())
    }

    /// Forgets the revocations. It removes no certificate grant: a grant goes
    /// only after Sunshine confirmed the revoke of its certificate, which the
    /// identity switch does for each device before this. A grant that is
    /// still here names a certificate that Sunshine may trust, and
    /// reconciliation revokes it under the new owner.
    pub fn reset_after_identity_switch(&self) -> Result<(), AuthorizationError> {
        let mut state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        clear_private_directory(&self.revocation_directory)?;
        state.revocations.clear();
        state.pending_revocations.clear();
        Ok(())
    }

    pub fn attempt(
        &self,
        local: &IdentityState,
        sender_device_public_key: &str,
        sender_owner_statement: Option<&str>,
        person_pass: Option<&str>,
        revocation_events: &[String],
        now: u64,
    ) -> Result<AuthorizationAttempt, AuthorizationError> {
        let candidate_revocations = revocation_events
            .iter()
            .map(|event| parse_revocation(event))
            .collect::<Result<Vec<_>, _>>()?;
        if candidate_revocations
            .iter()
            .any(|revocation| standing::from_the_future(revocation, now))
        {
            return Err(AuthorizationError::InvalidEvidence);
        }
        let mut revocations = self
            .state
            .lock()
            .map_err(|_| AuthorizationError::Storage)?
            .revocations
            .clone();
        revocations.extend(candidate_revocations.iter().cloned());
        let principal = principal_for(
            local,
            sender_device_public_key,
            sender_owner_statement,
            person_pass,
            now,
            &revocations,
        );
        Ok(AuthorizationAttempt {
            context: AuthorizationContext::Peer(principal),
            revocations: candidate_revocations,
        })
    }

    /// Accept already-verified revocations only after the carrying request is
    /// authorized and its replay nonce is accepted. Shared denial takes effect
    /// even if persistence fails; every commit retries pending writes. Restart
    /// durability requires successful file and directory sync.
    pub fn commit_revocations(
        &self,
        attempt: &AuthorizationAttempt,
    ) -> Result<(), AuthorizationError> {
        let mut state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        for revocation in &attempt.revocations {
            if state
                .revocations
                .iter()
                .any(|known| known.event_id == revocation.event_id)
            {
                continue;
            }
            state
                .pending_revocations
                .insert(revocation.event_id.clone());
            state.revocations.push(revocation.clone());
        }
        // Install the whole verified batch before attempting the first write.
        // A storage error must not leave the remaining targets authorized.
        let AuthorizationState {
            revocations,
            pending_revocations,
        } = &mut *state;
        for revocation in revocations {
            if !pending_revocations.contains(&revocation.event_id) {
                continue;
            }
            write_private_atomically(
                &self
                    .revocation_directory
                    .join(format!("{}.json", revocation.event_id)),
                revocation.event_json.as_bytes(),
            )?;
            pending_revocations.remove(&revocation.event_id);
        }
        Ok(())
    }

    pub fn record_certificate(
        &self,
        principal: &Principal,
        host_uuid: &str,
        client_certificate: &str,
    ) -> Result<(), AuthorizationError> {
        let (device_public_key, bytes) =
            certificate_grant_record(principal, host_uuid, client_certificate)?;
        write_private_atomically(&self.certificate_path(&device_public_key), &bytes)
    }

    /// The host UUID and certificate of one device's grant, if it has one.
    pub fn device_certificate_grant(
        &self,
        device_public_key: &str,
    ) -> Result<Option<(String, String)>, AuthorizationError> {
        let path = self.certificate_path(device_public_key);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(AuthorizationError::Storage),
            Ok(_) => {
                let grant = read_certificate_grant(&path)?;
                Ok(Some((grant.host_uuid, grant.client_certificate)))
            }
        }
    }

    /// Writes a provision's grant before the provision is sent, so that trust
    /// which Sunshine applies has a grant even when the caller goes away
    /// before the answer. Undo it with `abandon_certificate_grant`, and only
    /// after a failure that proves Sunshine did not apply the provision.
    ///
    /// An error can come after the grant's rename, when the directory sync
    /// fails: the grant may then be in place. The caller treats it as
    /// written: it sends nothing and undoes nothing. A grant whose provision
    /// was never sent names a certificate that Sunshine does not trust, which
    /// is harmless. An undo would be one more write that can fail the same
    /// way.
    pub fn begin_certificate_grant(
        &self,
        principal: &Principal,
        host_uuid: &str,
        client_certificate: &str,
    ) -> Result<PendingCertificateGrant, AuthorizationError> {
        let (device_public_key, written) =
            certificate_grant_record(principal, host_uuid, client_certificate)?;
        let _state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        let path = self.certificate_path(&device_public_key);
        let replaced = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(AuthorizationError::Storage),
            Ok(_) => Some(read_certificate_grant_bytes(&path)?),
        };
        write_private_atomically(&path, &written)?;
        Ok(PendingCertificateGrant {
            device_public_key,
            written,
            replaced,
        })
    }

    /// Puts back the grant that `begin_certificate_grant` replaced, or removes
    /// the one it wrote. A grant that another provision has written since is
    /// left as it is.
    pub fn abandon_certificate_grant(
        &self,
        pending: PendingCertificateGrant,
    ) -> Result<(), AuthorizationError> {
        let _state = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        let path = self.certificate_path(&pending.device_public_key);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(AuthorizationError::Storage),
            Ok(_) => {}
        }
        if read_certificate_grant_bytes(&path)? != pending.written {
            return Ok(());
        }
        match pending.replaced {
            Some(replaced) => write_private_atomically(&path, &replaced),
            None => self.complete_certificate_revocation(&pending.device_public_key),
        }
    }

    pub fn certificate_revocations(
        &self,
        local: &IdentityState,
        now: u64,
    ) -> Result<Vec<CertificateRevocation>, AuthorizationError> {
        let revocations = self
            .state
            .lock()
            .map_err(|_| AuthorizationError::Storage)?
            .revocations
            .clone();
        Ok(plan_certificate_revocations(
            local,
            now,
            &revocations,
            self.certificate_grants()?,
        ))
    }

    fn certificate_grants(&self) -> Result<Vec<(String, CertificateGrant)>, AuthorizationError> {
        let mut grants = Vec::new();
        for entry in
            fs::read_dir(&self.certificate_directory).map_err(|_| AuthorizationError::Storage)?
        {
            let entry = entry.map_err(|_| AuthorizationError::Storage)?;
            let file_name = entry
                .file_name()
                .into_string()
                .map_err(|_| AuthorizationError::Storage)?;
            if file_name.starts_with('.') {
                return Err(AuthorizationError::Storage);
            }
            validate_hex_32(&file_name)?;
            let grant = read_certificate_grant(&entry.path())?;
            grants.push((file_name, grant));
        }
        grants.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(grants)
    }

    /// The host UUID and client certificate that this holder provisioned for
    /// one peer device, from the grant `record_certificate` wrote. None when
    /// the device has no grant, as a device paired with a PIN has none.
    pub fn stream_client_grant(
        private_state_root: &Path,
        device_public_key: &str,
    ) -> Result<Option<(String, String)>, AuthorizationError> {
        validate_hex_32(device_public_key)?;
        let path = private_state_root
            .join(CERTIFICATE_DIRECTORY)
            .join(device_public_key);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(AuthorizationError::Storage),
            Ok(_) => {}
        }
        let grant = read_certificate_grant(&path)?;
        Ok(Some((grant.host_uuid, grant.client_certificate)))
    }

    /// Offline only: the caller holds the identity directory lock and external
    /// exclusive authority. Unlike startup, missing directories are an error.
    /// Strict file checks precede the existing bounded parsers. The second read
    /// is safe only under that external exclusion of all administrative writers.
    pub(crate) fn open_offline(private_state_root: &Path) -> Result<Self, AuthorizationError> {
        use crate::identity::offline::Directory;
        let identity = Directory::open(private_state_root)
            .and_then(|directory| directory.child(std::ffi::OsStr::new("identity")))
            .map_err(|_| AuthorizationError::Storage)?;
        for (relative, limit) in [
            (REVOCATION_DIRECTORY, MAX_EVENT_BYTES),
            (CERTIFICATE_DIRECTORY, MAX_GRANT_BYTES),
        ] {
            let path = private_state_root.join(relative);
            let directory = identity
                .child(path.file_name().ok_or(AuthorizationError::Storage)?)
                .map_err(|_| AuthorizationError::Storage)?;
            for entry in fs::read_dir(&path).map_err(|_| AuthorizationError::Storage)? {
                let entry = entry.map_err(|_| AuthorizationError::Storage)?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| AuthorizationError::Storage)?;
                directory
                    .read(&name, limit)
                    .map_err(|_| AuthorizationError::Storage)?;
            }
        }
        let revocation_directory = private_state_root.join(REVOCATION_DIRECTORY);
        let certificate_directory = private_state_root.join(CERTIFICATE_DIRECTORY);
        let revocations = load_revocations(&revocation_directory)?;
        Ok(Self {
            state: Arc::new(Mutex::new(AuthorizationState {
                revocations,
                pending_revocations: HashSet::new(),
            })),
            revocation_directory,
            certificate_directory,
            certificate_locks: DeviceCertificateLocks::default(),
        })
    }

    /// The ordinary planner also revokes invalid evidence. The offline cut must
    /// instead stop on malformed state, and must cover every retained grant.
    pub(crate) fn all_stale_certificate_revocations(
        &self,
        local: &IdentityState,
        now: u64,
    ) -> Result<Vec<CertificateRevocation>, AuthorizationError> {
        let grants = self.certificate_grants()?;
        for (device, grant) in &grants {
            let (owner_statement, pass) = match &grant.authorization {
                CertificateAuthorization::OwnerDevice { owner_statement } => {
                    (owner_statement, None)
                }
                CertificateAuthorization::PersonPass {
                    owner_statement,
                    person_pass,
                } => (owner_statement, Some(person_pass)),
            };
            let owner = DeviceIdentity::verify_owner_statement(owner_statement, device)
                .map_err(|_| AuthorizationError::InvalidEvidence)?;
            if owner.status != OwnerStatementStatus::Owned {
                return Err(AuthorizationError::InvalidEvidence);
            }
            if let Some(pass) = pass {
                let event = DeviceIdentity::verify_event(pass)
                    .map_err(|_| AuthorizationError::InvalidEvidence)?;
                // Validate the original signed pass shape at issuance, not its
                // current validity. Expiry and revocation still belong to the
                // unchanged planner below, including old-owner pass retirement.
                parse_person_pass(pass, &event.author, device, event.created_at, &[])
                    .ok_or(AuthorizationError::InvalidEvidence)?;
            }
        }
        let count = grants.len();
        let revocations = self.state.lock().map_err(|_| AuthorizationError::Storage)?;
        let plan = plan_certificate_revocations(local, now, &revocations.revocations, grants);
        if plan.len() != count {
            return Err(AuthorizationError::InvalidEvidence);
        }
        Ok(plan)
    }

    pub(crate) fn confirm_offline_reconciliation(&self) -> Result<(), AuthorizationError> {
        if !self.certificate_grants()?.is_empty() {
            return Err(AuthorizationError::Storage);
        }
        // An interrupted unlink can leave an empty directory before its sync.
        // Even an empty retry must establish durable absence before success.
        sync_directory(&self.certificate_directory)
    }

    pub fn complete_certificate_revocation(
        &self,
        device_public_key: &str,
    ) -> Result<(), AuthorizationError> {
        match fs::remove_file(self.certificate_path(device_public_key)) {
            Ok(()) => sync_directory(&self.certificate_directory),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(AuthorizationError::Storage),
        }
    }

    pub fn remove_certificate_grant(
        &self,
        device_public_key: &str,
    ) -> Result<(), AuthorizationError> {
        self.complete_certificate_revocation(device_public_key)
    }

    fn certificate_path(&self, device_public_key: &str) -> PathBuf {
        self.certificate_directory.join(device_public_key)
    }
}

fn principal_for(
    local: &IdentityState,
    sender_device_public_key: &str,
    sender_owner_statement: Option<&str>,
    person_pass: Option<&str>,
    now: u64,
    revocations: &[Revocation],
) -> Principal {
    let unknown = || Principal::Unknown {
        device_public_key: sender_device_public_key.into(),
    };
    let IdentityState::Owned {
        owner_public_key: local_owner,
        ..
    } = local
    else {
        return unknown();
    };
    let Some(owner_statement_json) = sender_owner_statement else {
        return unknown();
    };
    let Ok(owner_statement) =
        DeviceIdentity::verify_owner_statement(owner_statement_json, sender_device_public_key)
    else {
        return unknown();
    };
    // A removed voucher leaves its vouches without support (ADR 0071). A
    // removal that lists the devices it keeps is a later slice; until then a
    // revoked voucher ends every chain that passes through it.
    if owner_statement.status != OwnerStatementStatus::Owned
        || standing::statement_revoked(revocations, &owner_statement)
    {
        return unknown();
    }
    if owner_statement.owner_public_key == *local_owner {
        return Principal::OwnerDevice {
            device_public_key: sender_device_public_key.into(),
            owner_statement: owner_statement_json.into(),
            owner_public_key: owner_statement.owner_public_key,
        };
    }
    let Some(pass_json) = person_pass else {
        return unknown();
    };
    let Some((tier, person_pass)) = parse_person_pass(
        pass_json,
        local_owner,
        sender_device_public_key,
        now,
        revocations,
    ) else {
        return unknown();
    };
    match tier {
        PassTier::Household => Principal::Household {
            device_public_key: sender_device_public_key.into(),
            owner_statement: owner_statement_json.into(),
            person_pass,
        },
        PassTier::Guest => Principal::Guest {
            device_public_key: sender_device_public_key.into(),
            owner_statement: owner_statement_json.into(),
            person_pass,
        },
    }
}

#[derive(Clone, Copy)]
enum PassTier {
    Household,
    Guest,
}

fn parse_person_pass(
    event_json: &str,
    expected_owner: &str,
    expected_device: &str,
    now: u64,
    revocations: &[Revocation],
) -> Option<(PassTier, PersonPass)> {
    let event = DeviceIdentity::verify_event(event_json).ok()?;
    if event.kind != PERSON_PASS_EVENT_KIND
        || event.author != expected_owner
        || !event.content.is_empty()
        || event.created_at > now.saturating_add(CLOCK_SKEW_SECONDS)
        || is_person_pass_revoked(revocations, expected_owner, &event.id)
    {
        return None;
    }
    if event.tags.len() < 5
        || event.tags[0].len() != 2
        || event.tags[0][0] != "d"
        || !event.tags[0][1].starts_with(PASS_ADDRESS_PREFIX)
        || event.tags[1].as_slice() != ["device", expected_device]
        || event.tags[2].len() != 2
        || event.tags[2][0] != "tier"
        || event.tags[3].len() != 2
        || event.tags[3][0] != "expires"
        || event.tags[4..]
            .iter()
            .any(|tag| tag.len() != 2 || tag[0] != "scope")
    {
        return None;
    }
    let address = event.tags[0][1].strip_prefix(PASS_ADDRESS_PREFIX)?;
    validate_hex_32(address).ok()?;
    let tier = match event.tags[2][1].as_str() {
        "household" => PassTier::Household,
        "guest" => PassTier::Guest,
        _ => return None,
    };
    let expires_at = event.tags[3][1].parse::<u64>().ok()?;
    if expires_at <= now
        || expires_at <= event.created_at
        || expires_at.saturating_sub(event.created_at) > MAX_PERSON_PASS_LIFETIME_SECONDS
    {
        return None;
    }
    let scopes = event.tags[4..]
        .iter()
        .map(|tag| Scope::parse(&tag[1]))
        .collect::<Option<Vec<_>>>()?;
    let unique = scopes.iter().copied().collect::<HashSet<_>>();
    if scopes.is_empty() || unique.len() != scopes.len() {
        return None;
    }
    Some((
        tier,
        PersonPass {
            event_id: event.id,
            event_json: event_json.into(),
            expires_at,
            scopes,
            person_public_key: address.to_owned(),
        },
    ))
}

fn parse_revocation(event_json: &str) -> Result<Revocation, AuthorizationError> {
    // A removal that a device signed travels with its remover's chain.
    if event_json.trim_start().starts_with('[') {
        return standing::parse_removal(event_json).ok_or(AuthorizationError::InvalidEvidence);
    }
    let event = DeviceIdentity::verify_event(event_json)
        .map_err(|_| AuthorizationError::InvalidEvidence)?;
    let target = match event.kind {
        OWNER_EVENT_KIND => {
            if !event.content.is_empty()
                || event.tags.len() != 3
                || event.tags[0].len() != 2
                || event.tags[1].len() != 2
                || event.tags[1][0] != "device"
                || event.tags[2].as_slice() != ["status", "revoked"]
            {
                return Err(AuthorizationError::InvalidEvidence);
            }
            let device = event.tags[1][1].clone();
            let expected_d = format!("org.korri.device-owner:{device}");
            if event.tags[0].as_slice() != ["d", expected_d.as_str()] {
                return Err(AuthorizationError::InvalidEvidence);
            }
            validate_hex_32(&device)?;
            RevocationTarget::OwnerDevice(device)
        }
        NIP_09_DELETION_KIND => {
            if !event.content.is_empty()
                || event.tags.len() != 2
                || event.tags[0].len() != 2
                || event.tags[0][0] != "e"
                || event.tags[1].as_slice() != ["k", PERSON_PASS_EVENT_KIND.to_string().as_str()]
            {
                return Err(AuthorizationError::InvalidEvidence);
            }
            let pass_id = event.tags[0][1].clone();
            validate_hex_32(&pass_id)?;
            RevocationTarget::PersonPass(pass_id)
        }
        _ => return Err(AuthorizationError::InvalidEvidence),
    };
    Ok(Revocation {
        event_id: event.id,
        event_json: event_json.into(),
        author: event.author,
        target,
        device_signed: None,
    })
}

fn is_person_pass_revoked(revocations: &[Revocation], owner: &str, pass_id: &str) -> bool {
    revocations.iter().any(|revocation| {
        revocation.author == owner
            && revocation.target == RevocationTarget::PersonPass(pass_id.into())
    })
}

fn plan_certificate_revocations(
    local: &IdentityState,
    now: u64,
    revocations: &[Revocation],
    grants: Vec<(String, CertificateGrant)>,
) -> Vec<CertificateRevocation> {
    grants
        .into_iter()
        .filter_map(|(device_public_key, grant)| {
            let principal = match &grant.authorization {
                CertificateAuthorization::OwnerDevice { owner_statement } => principal_for(
                    local,
                    &device_public_key,
                    Some(owner_statement),
                    None,
                    now,
                    revocations,
                ),
                CertificateAuthorization::PersonPass {
                    owner_statement,
                    person_pass,
                } => principal_for(
                    local,
                    &device_public_key,
                    Some(owner_statement),
                    Some(person_pass),
                    now,
                    revocations,
                ),
            };
            let context = AuthorizationContext::Peer(principal);
            let probe = crate::MoonlightCertificateProvisionRequest {
                host_uuid: grant.host_uuid.clone(),
                client_certificate: grant.client_certificate.clone(),
            };
            authorize(&context, &RpcRequest::MoonlightCertificateProvision(probe))
                .is_err()
                .then_some(CertificateRevocation {
                    device_public_key,
                    host_uuid: grant.host_uuid,
                    client_certificate: grant.client_certificate,
                })
        })
        .collect()
}

fn load_revocations(path: &Path) -> Result<Vec<Revocation>, AuthorizationError> {
    let mut revocations = Vec::new();
    for entry in fs::read_dir(path).map_err(|_| AuthorizationError::Storage)? {
        let entry = entry.map_err(|_| AuthorizationError::Storage)?;
        let metadata =
            fs::symlink_metadata(entry.path()).map_err(|_| AuthorizationError::Storage)?;
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.permissions().mode() & 0o077 != 0
            || metadata.len() > MAX_EVENT_BYTES as u64
        {
            return Err(AuthorizationError::Storage);
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| AuthorizationError::Storage)?;
        let event_id = name
            .strip_suffix(".json")
            .ok_or(AuthorizationError::Storage)?;
        validate_hex_32(event_id)?;
        let bytes = read_bounded(&entry.path(), MAX_EVENT_BYTES)?;
        let event_json = std::str::from_utf8(&bytes).map_err(|_| AuthorizationError::Storage)?;
        let revocation = parse_revocation(event_json)?;
        if revocation.event_id != event_id {
            return Err(AuthorizationError::Storage);
        }
        revocations.push(revocation);
    }
    revocations.sort_by(|left, right| left.event_id.cmp(&right.event_id));
    Ok(revocations)
}

fn prepare_private_directory(path: &Path) -> Result<(), AuthorizationError> {
    if !path.exists() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .map_err(|_| AuthorizationError::Storage)?;
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| AuthorizationError::Storage)?;
    if !metadata.is_dir()
        || metadata.file_type().is_symlink()
        || metadata.permissions().mode() & 0o077 != 0
    {
        return Err(AuthorizationError::Storage);
    }
    Ok(())
}

fn clear_private_directory(path: &Path) -> Result<(), AuthorizationError> {
    prepare_private_directory(path)?;
    let mut entries = Vec::new();
    for entry in fs::read_dir(path).map_err(|_| AuthorizationError::Storage)? {
        let entry = entry.map_err(|_| AuthorizationError::Storage)?;
        let metadata =
            fs::symlink_metadata(entry.path()).map_err(|_| AuthorizationError::Storage)?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(AuthorizationError::Storage);
        }
        entries.push(entry.path());
    }
    for entry in entries {
        fs::remove_file(entry).map_err(|_| AuthorizationError::Storage)?;
    }
    sync_directory(path)
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, AuthorizationError> {
    let file = File::open(path).map_err(|_| AuthorizationError::Storage)?;
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| AuthorizationError::Storage)?;
    if bytes.len() > limit {
        return Err(AuthorizationError::Storage);
    }
    Ok(bytes)
}

fn write_private_atomically(path: &Path, content: &[u8]) -> Result<(), AuthorizationError> {
    let parent = path.parent().ok_or(AuthorizationError::Storage)?;
    let digest = Sha256::digest(content);
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        hex::encode(digest),
        rand::random::<u64>()
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(|_| AuthorizationError::Storage)?;
        file.write_all(content)
            .map_err(|_| AuthorizationError::Storage)?;
        file.sync_all().map_err(|_| AuthorizationError::Storage)?;
        fs::rename(&temporary, path).map_err(|_| AuthorizationError::Storage)?;
        sync_directory(parent)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn sync_directory(path: &Path) -> Result<(), AuthorizationError> {
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|_| AuthorizationError::Storage)
}

/// One grant file, with the checks that every reader applies.
fn read_certificate_grant(path: &Path) -> Result<CertificateGrant, AuthorizationError> {
    serde_json::from_slice(&read_certificate_grant_bytes(path)?)
        .map_err(|_| AuthorizationError::Storage)
}

fn read_certificate_grant_bytes(path: &Path) -> Result<Vec<u8>, AuthorizationError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| AuthorizationError::Storage)?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.len() > MAX_GRANT_BYTES as u64
    {
        return Err(AuthorizationError::Storage);
    }
    read_bounded(path, MAX_GRANT_BYTES)
}

/// A principal's grant for one certificate, and the device it is filed under.
fn certificate_grant_record(
    principal: &Principal,
    host_uuid: &str,
    client_certificate: &str,
) -> Result<(String, Vec<u8>), AuthorizationError> {
    let (device_public_key, authorization) = match principal {
        Principal::OwnerDevice {
            device_public_key,
            owner_statement,
            ..
        } => (
            device_public_key,
            CertificateAuthorization::OwnerDevice {
                owner_statement: owner_statement.clone(),
            },
        ),
        Principal::Household {
            device_public_key,
            owner_statement,
            person_pass,
        }
        | Principal::Guest {
            device_public_key,
            owner_statement,
            person_pass,
        } => (
            device_public_key,
            CertificateAuthorization::PersonPass {
                owner_statement: owner_statement.clone(),
                person_pass: person_pass.event_json.clone(),
            },
        ),
        Principal::Unknown { .. } => return Err(AuthorizationError::InvalidEvidence),
    };
    let grant = CertificateGrant {
        host_uuid: host_uuid.into(),
        client_certificate: client_certificate.into(),
        authorization,
    };
    let bytes = serde_json::to_vec(&grant).map_err(|_| AuthorizationError::Storage)?;
    Ok((device_public_key.clone(), bytes))
}

fn validate_hex_32(value: &str) -> Result<(), AuthorizationError> {
    if value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        Ok(())
    } else {
        Err(AuthorizationError::InvalidEvidence)
    }
}

#[cfg(test)]
#[path = "authorization_tests.rs"]
mod tests;
