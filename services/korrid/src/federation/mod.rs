//! Verified peer memory and live state. Clone this aggregate, never open a
//! second writer. Callers do network work between begin_work and commit methods.
pub mod coordinator;
mod derived;
pub mod reach;
mod removal;
pub use removal::{
    device_remove_outcome, DeviceRemoveOutcome, DeviceRemoveRequest, DeviceRemoved, RemoveError,
};
mod store;

use crate::{
    authorization::{Authorization, AuthorizationContext, Principal},
    identity::{DeviceIdentity, IdentityState, OwnerStatementStatus, VerifiedOwnerStatement},
    peer_rpc::PeerCredentials,
    relay::{decode_endpoint, EndpointRecord},
};
use nostr::key::PublicKey;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use store::Store;

const MAX_MEMORY_BYTES: usize = 8 * 1024 * 1024;
const MAX_PEERS: usize = 1024;
const MAX_UPDATE_EVENTS: usize = 256;
const MAX_FUTURE_SECONDS: u64 = 300;

#[derive(Debug, thiserror::Error)]
pub enum FederationError {
    #[error("federation private storage is unavailable or changed")]
    Storage,
    #[error("federation evidence does not bind the current owned identity")]
    Identity,
    #[error("federation work is stale")]
    Stale,
    #[error("federation input exceeds its bound")]
    Bounds,
    #[error("endpoint publication progression exceeds the clock or counter bound")]
    Publication,
}

/// In-memory only; this is not the future PeerList wire contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PeerState {
    Loading,
    Ready,
    Failed { error: String },
}

#[derive(Clone, Debug)]
pub struct PeerSnapshot {
    pub device_public_key: String,
    pub membership: VerifiedOwnerStatement,
    pub remembered_endpoint: Option<EndpointRecord>,
    pub first_seen: u64,
    pub last_seen: u64,
    pub state: PeerState,
    pub updated_at: u64,
}

/// Must accompany results of asynchronous work. Identity and configuration
/// changes and membership changes invalidate old work. Peer attempts also carry
/// a per-peer sequence, so unrelated fan-out completions do not conflict.
#[derive(Clone, Debug)]
pub struct WorkToken {
    epoch: u64,
    identity: IdentityState,
    peer_attempt: Option<(String, u64)>,
    notify_contact: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Publication {
    pub generation: u64,
    pub created_at: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Memory {
    local_device_public_key: String,
    #[serde(deserialize_with = "required_option")]
    owner_public_key: Option<String>,
    #[serde(deserialize_with = "required_option")]
    publication: Option<Publication>,
    peers: BTreeMap<String, RememberedPeer>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RememberedPeer {
    // Signed sources avoid a second unverifiable copy of binding/generation fields.
    owner_statement: String,
    #[serde(deserialize_with = "required_option")]
    endpoint_event: Option<String>,
    first_seen: u64,
    last_seen: u64,
}

struct LivePeer {
    state: PeerState,
    updated_at: u64,
    attempt: u64,
}

struct DirectoryState {
    store: Store,
    memory: Memory,
    live: BTreeMap<String, LivePeer>,
    epoch: u64,
    /// Signature-checked results derived from each remembered peer's exact
    /// signed sources. Every save peer request reads a snapshot, and
    /// re-verifying each owner statement and decrypting each endpoint event
    /// took about a third of korrid's CPU on an RG353M. An entry is reused
    /// only for byte-identical sources under the same local identity, so it
    /// can never vouch for anything the full checks would reject.
    derived: BTreeMap<String, DerivedPeer>,
}

struct DerivedPeer {
    device_public_key: Option<String>,
    owner_public_key: Option<String>,
    owner_statement: String,
    endpoint_event: Option<String>,
    membership: VerifiedOwnerStatement,
    endpoint: Option<EndpointRecord>,
}

#[derive(Clone)]
pub struct FederationDirectory {
    reach: reach::Routes,
    publication: Arc<Mutex<Option<EndpointRecord>>>,
    /// This device's name for its own endpoint record; discovery keeps it current.
    label: Arc<Mutex<Option<String>>>,
    contacts: tokio::sync::broadcast::Sender<String>,
    roster: tokio::sync::watch::Sender<()>,
    state: Arc<Mutex<DirectoryState>>,
    credentials: PeerCredentials,
    authorization: Authorization,
    root: PathBuf,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    #[cfg(test)]
    reads: Arc<Reads>,
}

/// How often the directory was read with its files checked.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Reads {
    pub(crate) roster: std::sync::atomic::AtomicUsize,
    pub(crate) peer: std::sync::atomic::AtomicUsize,
}

impl FederationDirectory {
    /// Verified contact notifications for the owning host's replication task.
    pub(crate) fn save_contacts(&self) -> tokio::sync::broadcast::Receiver<String> {
        self.contacts.subscribe()
    }

    /// Signals each change of who is a member.
    pub(crate) fn roster_changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.roster.subscribe()
    }

    pub fn reset_persisted_after_identity_switch(root: &Path) -> Result<(), FederationError> {
        let identity =
            DeviceIdentity::load_or_create(root).map_err(|_| FederationError::Identity)?;
        let device = identity
            .device_public_key()
            .ok_or(FederationError::Identity)?;
        if matches!(
            identity.state(),
            IdentityState::Invalid { .. } | IdentityState::Revoked { .. }
        ) {
            return Err(FederationError::Identity);
        }
        store::validate_ancestors(root)?;
        store::private_directory(root)?;
        let mut store = Store::open(root)?;
        store.save(encode(&Memory {
            local_device_public_key: device.into(),
            owner_public_key: owner_key(&identity).map(str::to_owned),
            publication: None,
            peers: BTreeMap::new(),
        })?)
    }

    pub fn open(
        root: &Path,
        credentials: PeerCredentials,
        authorization: Authorization,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> Result<Self, FederationError> {
        let state = credentials
            .with_identity(|identity| {
                store::validate_ancestors(root)?;
                store::private_directory(root)?;
                let stored_identity =
                    DeviceIdentity::load_or_create(root).map_err(|_| FederationError::Identity)?;
                if stored_identity.state() != identity.state() {
                    return Err(FederationError::Identity);
                }
                let device = identity
                    .device_public_key()
                    .ok_or(FederationError::Identity)?;
                let owner = owner_key(identity);
                if matches!(
                    identity.state(),
                    IdentityState::Invalid { .. } | IdentityState::Revoked { .. }
                ) {
                    return Err(FederationError::Identity);
                }
                validate_authorization_paths(root)?;
                let mut store = Store::open(root)?;
                let mut memory: Memory = match store.bytes() {
                    Some(bytes) => {
                        serde_json::from_slice(bytes).map_err(|_| FederationError::Storage)?
                    }
                    None => Memory {
                        local_device_public_key: device.into(),
                        owner_public_key: owner.map(str::to_owned),
                        publication: None,
                        peers: BTreeMap::new(),
                    },
                };
                check_binding(&memory, identity)?;
                if memory.peers.len() > MAX_PEERS
                    || memory
                        .publication
                        .as_ref()
                        .is_some_and(|p| p.generation == 0)
                {
                    return Err(FederationError::Bounds);
                }
                for (key, peer) in &memory.peers {
                    let statement = verify_membership(identity, &peer.owner_statement)?;
                    if statement.device_public_key != *key
                        || statement.status != OwnerStatementStatus::Owned
                        || peer.first_seen > peer.last_seen
                    {
                        return Err(FederationError::Identity);
                    }
                    if let Some(event) = &peer.endpoint_event {
                        let endpoint = endpoint_from_event(identity, event, None)?;
                        check_endpoint_membership(&endpoint, &statement)?;
                    }
                }
                prune_revoked(&mut memory, identity, &authorization)?;
                store.save(encode(&memory)?)?;
                let now = clock();
                let live = memory
                    .peers
                    .keys()
                    .map(|key| {
                        (
                            key.clone(),
                            LivePeer {
                                state: PeerState::Loading,
                                updated_at: now,
                                attempt: 0,
                            },
                        )
                    })
                    .collect();
                Ok(DirectoryState {
                    store,
                    memory,
                    live,
                    epoch: 0,
                    derived: BTreeMap::new(),
                })
            })
            .map_err(|_| FederationError::Identity)??;
        Ok(Self {
            reach: reach::Routes::default(),
            publication: Arc::default(),
            label: Arc::default(),
            contacts: tokio::sync::broadcast::channel(64).0,
            roster: tokio::sync::watch::channel(()).0,
            state: Arc::new(Mutex::new(state)),
            credentials,
            authorization,
            root: root.into(),
            clock,
            #[cfg(test)]
            reads: Arc::default(),
        })
    }

    /// Static configuration supplies no owner statement. It still must not
    /// override terminal revocations held by the shared secure-RPC authority.
    /// Read the live authority without opening or creating identity storage.
    pub fn identity_state(&self) -> Result<IdentityState, FederationError> {
        self.credentials
            .with_identity(|identity| match identity.state() {
                IdentityState::Invalid { .. } => IdentityState::Invalid {
                    reason: "Device identity is invalid.".into(),
                },
                state => state.clone(),
            })
            .map_err(|_| FederationError::Identity)
    }

    /// Whether this device holds a revocation of the device, or of any
    /// device that vouched for it (ADR 0069). The chain is the local
    /// identity's own for the local device, and the remembered one for a
    /// peer. A static route with no remembered chain has only its device.
    pub fn peer_is_revoked(&self, device: &str) -> Result<bool, FederationError> {
        let state = self.state.lock().map_err(|_| FederationError::Storage)?;
        self.credentials
            .with_identity(|identity| {
                let Some(owner) = owner_key(identity) else {
                    return Ok(true);
                };
                let chain = if identity.device_public_key() == Some(device) {
                    identity.owner_statement_json()
                } else {
                    state
                        .memory
                        .peers
                        .get(device)
                        .map(|peer| peer.owner_statement.clone())
                };
                match chain {
                    // The chain may carry the person key's undo of a removal.
                    Some(statement) => {
                        let statement = DeviceIdentity::verify_owner_statement(&statement, device)
                            .map_err(|_| FederationError::Identity)?;
                        self.authorization.is_statement_revoked(&statement)
                    }
                    None => self.authorization.is_device_revoked(owner, device),
                }
                .map_err(|_| FederationError::Identity)
            })
            .map_err(|_| FederationError::Identity)?
    }

    /// The removals this device signed (ADR 0071), each as the event alone.
    pub(crate) fn own_removals(&self) -> Result<Vec<String>, FederationError> {
        let device = self
            .credentials
            .with_identity(|identity| identity.device_public_key().map(str::to_owned))
            .map_err(|_| FederationError::Identity)?
            .ok_or(FederationError::Identity)?;
        self.authorization
            .removals_by(&device)
            .map_err(|_| FederationError::Storage)
    }

    pub fn begin_work(&self) -> Result<WorkToken, FederationError> {
        let state = self.state.lock().map_err(|_| FederationError::Storage)?;
        let identity = self
            .credentials
            .identity_snapshot()
            .map_err(|_| FederationError::Identity)?;
        check_binding(&state.memory, &identity)?;
        Ok(WorkToken {
            epoch: state.epoch,
            identity: identity.state().clone(),
            peer_attempt: None,
            notify_contact: true,
        })
    }

    /// Start a peer operation before network I/O. A newer attempt supersedes
    /// older completions for this peer only, not parallel fan-out to other peers.
    pub fn begin_peer_work(&self, device: &str) -> Result<WorkToken, FederationError> {
        let token = self.begin_work()?;
        self.mutate(&token, |state, identity, authorization, _| {
            let peer = state
                .memory
                .peers
                .get(device)
                .ok_or(FederationError::Identity)?;
            if !is_authorized(identity, authorization, &peer.owner_statement)? {
                return Err(FederationError::Identity);
            }
            let live = state
                .live
                .get_mut(device)
                .ok_or(FederationError::Identity)?;
            live.attempt = next_epoch(live.attempt)?;
            Ok(WorkToken {
                peer_attempt: Some((device.into(), live.attempt)),
                ..token.clone()
            })
        })
    }

    /// Contact-driven work may update readiness, but must not enqueue itself.
    pub(crate) fn begin_peer_work_from_contact(
        &self,
        device: &str,
    ) -> Result<WorkToken, FederationError> {
        Ok(WorkToken {
            notify_contact: false,
            ..self.begin_peer_work(device)?
        })
    }

    /// Call before replacing a relay/config snapshot. No network is performed here.
    pub fn invalidate_work(&self) -> Result<(), FederationError> {
        let mut state = self.state.lock().map_err(|_| FederationError::Storage)?;
        state.epoch = next_epoch(state.epoch)?;
        Ok(())
    }

    /// Replace all remembered federation state after an atomic identity switch.
    ///
    /// This operation deliberately does not accept the directory's current
    /// credential identity: after the identity-directory exchange, this live
    /// object still holds the old credential snapshot until korrid restarts.
    /// Holding the directory state lock across validation and the durable write
    /// excludes every ordinary peer/publication mutation. Ordinary operations
    /// remain bound to the credential identity and fail after this reset.
    pub fn reset_after_identity_switch(
        &self,
        new_device_public_key: &str,
        new_owner_public_key: &str,
    ) -> Result<(), FederationError> {
        validate_reset_public_key(new_device_public_key)?;
        validate_reset_public_key(new_owner_public_key)?;
        if new_device_public_key == new_owner_public_key {
            return Err(FederationError::Identity);
        }
        let memory = Memory {
            local_device_public_key: new_device_public_key.into(),
            owner_public_key: Some(new_owner_public_key.into()),
            publication: None,
            peers: BTreeMap::new(),
        };
        let bytes = encode(&memory)?;
        let mut state = self.state.lock().map_err(|_| FederationError::Storage)?;
        let epoch = next_epoch(state.epoch)?;
        state.store.validate()?;
        state.store.save(bytes)?;
        state.memory = memory;
        state.live.clear();
        state.epoch = epoch;
        self.clear_address_cache();
        Ok(())
    }

    fn mutate<R>(
        &self,
        token: &WorkToken,
        update: impl FnOnce(
            &mut DirectoryState,
            &DeviceIdentity,
            &Authorization,
            u64,
        ) -> Result<R, FederationError>,
    ) -> Result<R, FederationError> {
        let mut state = self.state.lock().map_err(|_| FederationError::Storage)?;
        // Hold the EXISTING credential identity lock until commit. Reload cannot
        // race the final binding check; no network runs under either lock.
        self.credentials
            .with_identity(|identity| {
                if token.epoch != state.epoch || &token.identity != identity.state() {
                    return Err(FederationError::Stale);
                }
                check_binding(&state.memory, identity)?;
                state.store.validate()?;
                validate_authorization_paths(&self.root)?;
                update(&mut state, identity, &self.authorization, (self.clock)())
            })
            .map_err(|_| FederationError::Identity)?
    }

    /// Pass B1's latest.event_json AND each revocation.event_json, and each
    /// removal that a device signed, with its remover's chain (ADR 0071).
    /// Every source is verified again here; bounded/empty snapshots never
    /// remove membership.
    pub fn apply_membership(
        &self,
        token: &WorkToken,
        events: &[String],
    ) -> Result<(), FederationError> {
        if events.len() > MAX_UPDATE_EVENTS {
            return Err(FederationError::Bounds);
        }
        self.mutate(token, |state, identity, authorization, now| {
            let (removals, events): (Vec<String>, Vec<String>) = events
                .iter()
                .cloned()
                .partition(|event| DeviceIdentity::verify_device_removal(event).is_ok());
            for removal in &removals {
                verify_removal(identity, removal)?;
            }
            let statements = events
                .iter()
                .map(|event| verify_membership(identity, event))
                .collect::<Result<Vec<_>, _>>()?;
            let revocations: Vec<_> = events
                .iter()
                .zip(&statements)
                .filter(|(_, s)| s.status == OwnerStatementStatus::Revoked)
                .map(|(e, _)| e.clone())
                .chain(removals)
                .collect();
            if !revocations.is_empty() {
                // The owner signatures themselves authorize these terminal facts.
                // Reuse Authorization's verifier and exact signed-event storage;
                // this is relay evidence ingestion, not an RPC/replay-nonce path.
                // Only the local device's own standing gates the batch. A batch
                // that revokes one of its vouchers must still commit, or the
                // revoked voucher would stay a peer here.
                let (Some(owner), Some(device), Some(local_statement)) = (
                    owner_key(identity),
                    identity.device_public_key(),
                    identity.owner_statement_json(),
                ) else {
                    return Err(FederationError::Identity);
                };
                let attempt = authorization
                    .attempt(
                        identity.state(),
                        device,
                        Some(&local_statement),
                        None,
                        &revocations,
                        now,
                    )
                    .map_err(|_| FederationError::Identity)?;
                let local = DeviceIdentity::verify_owner_statement(&local_statement, device)
                    .map_err(|_| FederationError::Identity)?;
                if local.owner_public_key != owner
                    || attempt.revokes_device(&local)
                    || authorization
                        .is_statement_device_revoked(&local)
                        .map_err(|_| FederationError::Identity)?
                {
                    return Err(FederationError::Identity);
                }
                authorization
                    .commit_revocations(&attempt)
                    .map_err(|_| FederationError::Storage)?;
            }
            let mut memory = state.memory.clone();
            memory.owner_public_key = owner_key(identity).map(str::to_owned);
            let mut changed = prune_revoked(&mut memory, identity, authorization)?;
            for (event, statement) in events.iter().zip(statements) {
                if statement.status != OwnerStatementStatus::Owned
                    || !authorized_statement(identity, authorization, event, &statement)?
                {
                    continue;
                }
                match memory.peers.get_mut(&statement.device_public_key) {
                    Some(peer) => {
                        let current = verify_membership(identity, &peer.owner_statement)?;
                        if statement.supersedes(&current) {
                            peer.owner_statement = event.clone();
                            changed = true;
                        }
                        // Stale binding snapshots must not advance observation metadata.
                        if statement.event_id == current.event_id || statement.supersedes(&current)
                        {
                            peer.last_seen = peer.last_seen.max(now);
                        }
                    }
                    None => {
                        memory.peers.insert(
                            statement.device_public_key.clone(),
                            RememberedPeer {
                                owner_statement: event.clone(),
                                endpoint_event: None,
                                first_seen: now,
                                last_seen: now,
                            },
                        );
                        changed = true;
                    }
                }
            }
            if memory.peers.len() > MAX_PEERS {
                return Err(FederationError::Bounds);
            }
            let epoch = if changed || !revocations.is_empty() {
                next_epoch(state.epoch)?
            } else {
                state.epoch
            };
            state.store.save(encode(&memory)?)?;
            state.live.retain(|key, _| memory.peers.contains_key(key));
            for key in memory.peers.keys() {
                state.live.entry(key.clone()).or_insert(LivePeer {
                    state: PeerState::Loading,
                    updated_at: now,
                    attempt: 0,
                });
            }
            state.memory = memory;
            state.epoch = epoch;
            self.prune_address_cache(state, identity, authorization);
            if changed || !revocations.is_empty() {
                self.roster.send_replace(());
            }
            Ok(())
        })
    }

    /// Accept the original encrypted signed event, never a self-asserted record.
    /// A key binding has no expiry; generation and signed time order replacements.
    pub fn apply_endpoint_event(
        &self,
        token: &WorkToken,
        event: &str,
    ) -> Result<bool, FederationError> {
        self.mutate(token, |state, identity, authorization, now| {
            let endpoint = endpoint_from_event(identity, event, Some(now))?;
            let peer = state
                .memory
                .peers
                .get(&endpoint.device_public_key)
                .ok_or(FederationError::Identity)?;
            let membership = verify_membership(identity, &peer.owner_statement)?;
            if !authorized_statement(identity, authorization, &peer.owner_statement, &membership)? {
                return Err(FederationError::Identity);
            }
            check_endpoint_membership(&endpoint, &membership)?;
            if let Some(current) = &peer.endpoint_event {
                let current = endpoint_from_event(identity, current, None)?;
                // Exact source-protocol order: generation, then issued_at; first
                // accepted value wins an equal pair, including across restart.
                if endpoint.generation < current.generation
                    || (endpoint.generation == current.generation
                        && endpoint.issued_at <= current.issued_at)
                {
                    return Ok(false);
                }
            }
            let mut memory = state.memory.clone();
            let peer = memory
                .peers
                .get_mut(&endpoint.device_public_key)
                .ok_or(FederationError::Identity)?;
            peer.endpoint_event = Some(event.into());
            peer.last_seen = peer.last_seen.max(now);
            state.store.save(encode(&memory)?)?;
            state.memory = memory;
            self.prune_address_cache(state, identity, authorization);
            let _ = self.contacts.send(endpoint.device_public_key);
            Ok(true)
        })
    }

    /// The name the next endpoint record carries. A changed name makes
    /// `own_endpoint_record` reserve a new generation.
    pub(crate) fn set_own_label(&self, label: Option<String>) -> Result<(), FederationError> {
        *self.label.lock().map_err(|_| FederationError::Storage)? = label;
        Ok(())
    }

    /// One record for relay publication and in-band proof. Reserve once per
    /// identity/transport key and name, not once per RPC or recipient.
    pub(crate) fn own_endpoint_record(
        &self,
        endpoint_id: iroh::EndpointId,
    ) -> Result<EndpointRecord, FederationError> {
        let token = self.begin_work()?;
        let IdentityState::Owned {
            device_public_key,
            owner_public_key,
            ..
        } = &token.identity
        else {
            return Err(FederationError::Identity);
        };
        let label = self
            .label
            .lock()
            .map_err(|_| FederationError::Storage)?
            .clone();
        let mut publication = self
            .publication
            .lock()
            .map_err(|_| FederationError::Storage)?;
        if let Some(record) = publication.as_ref().filter(|record| {
            record.device_public_key == *device_public_key
                && record.owner_public_key == *owner_public_key
                && record.endpoint_id == endpoint_id.to_string()
                && record.label == label
        }) {
            return Ok(record.clone());
        }
        let reserved = self.reserve_publication(&token)?;
        let record = EndpointRecord {
            device_public_key: device_public_key.clone(),
            owner_public_key: owner_public_key.clone(),
            endpoint_id: endpoint_id.to_string(),
            generation: reserved.generation,
            issued_at: reserved.created_at,
            label,
        };
        *publication = Some(record.clone());
        Ok(record)
    }

    /// Reserve before constructing or publishing any event. B4 must use created_at
    /// as BOTH EndpointRecord.issued_at and publish_endpoint's NIP timestamp.
    /// Failed/partial publication burns the reservation, never rolls it back.
    pub fn reserve_publication(&self, token: &WorkToken) -> Result<Publication, FederationError> {
        self.mutate(token, |state, identity, _, now| {
            if owner_key(identity).is_none() {
                return Err(FederationError::Identity);
            }
            let publication = match &state.memory.publication {
                None => Publication {
                    generation: 1,
                    created_at: now,
                },
                Some(previous) => Publication {
                    generation: previous
                        .generation
                        .checked_add(1)
                        .ok_or(FederationError::Publication)?,
                    created_at: now.max(
                        previous
                            .created_at
                            .checked_add(1)
                            .ok_or(FederationError::Publication)?,
                    ),
                },
            };
            if publication.created_at > now.saturating_add(MAX_FUTURE_SECONDS) {
                return Err(FederationError::Publication);
            }
            let mut memory = state.memory.clone();
            memory.owner_public_key = owner_key(identity).map(str::to_owned);
            memory.publication = Some(publication.clone());
            state.store.save(encode(&memory)?)?;
            state.memory = memory;
            Ok(publication)
        })
    }

    /// A transport observation is not a new peer operation. Preserve the
    /// current attempt so a successful in-flight request can still publish Ready.
    pub(crate) fn note_peer_connection_closed(&self, device: &str) -> Result<(), FederationError> {
        self.mutate(
            &self.begin_work()?,
            |state, identity, authorization, now| {
                let peer = state
                    .memory
                    .peers
                    .get(device)
                    .ok_or(FederationError::Identity)?;
                if !is_authorized(identity, authorization, &peer.owner_statement)? {
                    return Err(FederationError::Identity);
                }
                let peer = state
                    .live
                    .get_mut(device)
                    .ok_or(FederationError::Identity)?;
                peer.state = PeerState::Failed {
                    error: "Peer connection is gone".into(),
                };
                peer.updated_at = peer.updated_at.max(now);
                Ok(())
            },
        )
    }

    pub fn set_peer_state(
        &self,
        token: &WorkToken,
        device: &str,
        value: PeerState,
    ) -> Result<(), FederationError> {
        if let PeerState::Failed { error } = &value {
            if error.is_empty() || error.len() > 512 || error.chars().any(char::is_control) {
                return Err(FederationError::Bounds);
            }
        }
        self.mutate(token, |state, identity, authorization, now| {
            let peer = state
                .memory
                .peers
                .get(device)
                .ok_or(FederationError::Identity)?;
            if !is_authorized(identity, authorization, &peer.owner_statement)? {
                return Err(FederationError::Identity);
            }
            let live = state
                .live
                .get_mut(device)
                .ok_or(FederationError::Identity)?;
            if token.peer_attempt.as_ref() != Some(&(device.to_owned(), live.attempt)) {
                return Err(FederationError::Stale);
            }
            let attempt = next_epoch(live.attempt)?;
            let contacted =
                matches!(value, PeerState::Ready) && !matches!(live.state, PeerState::Ready);
            live.state = value;
            live.updated_at = live.updated_at.max(now);
            live.attempt = attempt;
            if contacted && token.notify_contact {
                let _ = self.contacts.send(device.into());
            }
            Ok(())
        })
    }

    pub fn snapshot(&self) -> Result<Vec<PeerSnapshot>, FederationError> {
        #[cfg(test)]
        self.reads
            .roster
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut guard = self.state.lock().map_err(|_| FederationError::Storage)?;
        let state = &mut *guard;
        self.credentials
            .with_identity(|identity| {
                check_binding(&state.memory, identity)?;
                state.store.validate()?;
                validate_authorization_paths(&self.root)?;
                let mut peers = Vec::new();
                state.visit_authorized(
                    identity,
                    &self.authorization,
                    |key, peer, derived, live| {
                        peers.push(derived.snapshot(key, peer, live)?);
                        Ok(())
                    },
                )?;
                self.retain_address_cache(&peers);
                Ok(peers)
            })
            .map_err(|_| FederationError::Identity)?
    }

    /// One peer, with every check that `snapshot` makes of it and of the files.
    /// The cost does not grow with the roster. None: it is no member now.
    pub(crate) fn peer(&self, device: &str) -> Result<Option<PeerSnapshot>, FederationError> {
        #[cfg(test)]
        self.reads
            .peer
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut state = self.state.lock().map_err(|_| FederationError::Storage)?;
        self.credentials
            .with_identity(|identity| {
                check_binding(&state.memory, identity)?;
                state.store.validate()?;
                validate_authorization_paths(&self.root)?;
                state.authorized(identity, &self.authorization, device)
            })
            .map_err(|_| FederationError::Identity)?
    }

    /// Whether the device is a member at this moment, from the live roster and
    /// the live revocations. It reads no file, so it fits before and after
    /// each network step of work that began with `snapshot` or `peer`.
    pub(crate) fn is_member(&self, device: &str) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        self.credentials
            .with_identity(|identity| {
                check_binding(&state.memory, identity)?;
                state.authorized(identity, &self.authorization, device)
            })
            .is_ok_and(|peer| matches!(peer, Ok(Some(_))))
    }
}

fn owner_key(identity: &DeviceIdentity) -> Option<&str> {
    match identity.state() {
        IdentityState::Owned {
            owner_public_key, ..
        } => Some(owner_public_key),
        _ => None,
    }
}

fn check_binding(memory: &Memory, identity: &DeviceIdentity) -> Result<(), FederationError> {
    if identity.device_public_key() != Some(memory.local_device_public_key.as_str())
        || memory
            .owner_public_key
            .as_deref()
            .is_some_and(|owner| Some(owner) != owner_key(identity))
        || (memory.owner_public_key.is_none()
            && (!memory.peers.is_empty() || memory.publication.is_some()))
        || (owner_key(identity).is_none() && !memory.peers.is_empty())
        || matches!(
            identity.state(),
            IdentityState::Invalid { .. } | IdentityState::Revoked { .. }
        )
    {
        return Err(FederationError::Identity);
    }
    Ok(())
}

fn verify_membership(
    identity: &DeviceIdentity,
    event: &str,
) -> Result<VerifiedOwnerStatement, FederationError> {
    #[cfg(test)]
    MEMBERSHIPS.set(MEMBERSHIPS.get() + 1);
    let statement =
        DeviceIdentity::derive_owner_statement(event).map_err(|_| FederationError::Identity)?;
    if Some(statement.owner_public_key.as_str()) != owner_key(identity)
        || Some(statement.device_public_key.as_str()) == identity.device_public_key()
    {
        return Err(FederationError::Identity);
    }
    Ok(statement)
}

/// A removal that a device signed, for this device's person key. The
/// removal never names this device: that batch would end this device.
fn verify_removal(identity: &DeviceIdentity, chain: &str) -> Result<(), FederationError> {
    let removal =
        DeviceIdentity::verify_device_removal(chain).map_err(|_| FederationError::Identity)?;
    if Some(removal.owner_public_key.as_str()) != owner_key(identity)
        || Some(removal.device_public_key.as_str()) == identity.device_public_key()
    {
        return Err(FederationError::Identity);
    }
    Ok(())
}

fn endpoint_from_event(
    identity: &DeviceIdentity,
    event: &str,
    now: Option<u64>,
) -> Result<EndpointRecord, FederationError> {
    #[cfg(test)]
    ENDPOINTS.set(ENDPOINTS.get() + 1);
    let verified =
        DeviceIdentity::verify_encrypted_event(event).map_err(|_| FederationError::Identity)?;
    let at = match now {
        Some(now) => now,
        None => {
            let plaintext = identity
                .decrypt_event(event)
                .map_err(|_| FederationError::Identity)?;
            let endpoint: EndpointRecord =
                serde_json::from_str(&plaintext).map_err(|_| FederationError::Identity)?;
            endpoint.issued_at
        }
    };
    decode_endpoint(
        identity,
        event,
        &verified.author,
        identity
            .device_public_key()
            .ok_or(FederationError::Identity)?,
        at,
    )
    .map_err(|_| FederationError::Identity)
}

fn check_endpoint_membership(
    endpoint: &EndpointRecord,
    membership: &VerifiedOwnerStatement,
) -> Result<(), FederationError> {
    if endpoint.device_public_key != membership.device_public_key
        || endpoint.owner_public_key != membership.owner_public_key
        || membership.status != OwnerStatementStatus::Owned
    {
        return Err(FederationError::Identity);
    }
    Ok(())
}

fn validate_authorization_paths(root: &Path) -> Result<(), FederationError> {
    // The caller passes the SAME Authorization loaded for this private root as
    // secure RPC. Directory commits update all its clones, not a second cache.
    for path in [
        root.join("identity"),
        root.join("identity/authorization-revocations"),
        root.join("identity/peer-certificates"),
    ] {
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                store::validate_ancestors(&path)?;
                store::private_directory(&path)?;
            }
            Err(_) => return Err(FederationError::Storage),
        }
    }
    Ok(())
}

fn is_authorized(
    identity: &DeviceIdentity,
    authorization: &Authorization,
    statement: &str,
) -> Result<bool, FederationError> {
    let peer = verify_membership(identity, statement)?;
    authorized_statement(identity, authorization, statement, &peer)
}

fn authorized_statement(
    identity: &DeviceIdentity,
    authorization: &Authorization,
    statement: &str,
    peer: &VerifiedOwnerStatement,
) -> Result<bool, FederationError> {
    #[cfg(test)]
    ATTEMPTS.set(ATTEMPTS.get() + 1);
    let attempt = authorization
        .attempt(
            identity.state(),
            &peer.device_public_key,
            Some(statement),
            None,
            &[],
            0,
        )
        .map_err(|_| FederationError::Identity)?;
    Ok(matches!(
        attempt.context(),
        AuthorizationContext::Peer(Principal::OwnerDevice { .. })
    ))
}

fn prune_revoked(
    memory: &mut Memory,
    identity: &DeviceIdentity,
    authorization: &Authorization,
) -> Result<bool, FederationError> {
    let mut removed = Vec::new();
    for (key, peer) in &memory.peers {
        if !is_authorized(identity, authorization, &peer.owner_statement)? {
            removed.push(key.clone());
        }
    }
    for key in &removed {
        memory.peers.remove(key);
    }
    Ok(!removed.is_empty())
}

// Option fields are nullable, not optional: deleting security state is corruption.
fn required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

fn encode(memory: &Memory) -> Result<Vec<u8>, FederationError> {
    serde_json::to_vec(memory).map_err(|_| FederationError::Storage)
}
fn validate_reset_public_key(value: &str) -> Result<(), FederationError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || PublicKey::from_hex(value).is_err()
    {
        return Err(FederationError::Identity);
    }
    Ok(())
}

fn next_epoch(epoch: u64) -> Result<u64, FederationError> {
    epoch.checked_add(1).ok_or(FederationError::Bounds)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    static MEMBERSHIPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ENDPOINTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
