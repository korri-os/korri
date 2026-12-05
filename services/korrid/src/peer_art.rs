//! ADR 0094 (#584): the art of a game that this device does not hold.
//!
//! korrid remembers which peer listed which image in its latest catalog,
//! keeps each image it showed in the peer art cache, and reads a missing
//! image from a peer that listed it. The read is `app.game-assets.object` on
//! the peer's `/peer-game-assets-object`, signed as every peer request is,
//! over the federation's route to the peer with this device's endpoint proof
//! (as `saves/peer/client.rs` reads `/peer-saves-object`).
use crate::{
    federation::FederationDirectory,
    game_assets::{
        cache::{PeerArtCache, PeerArtCacheError, PEER_ART_CACHE_CAP_BYTES},
        AssignedAsset, GameAssetObjectRequest, MAX_ASSET_BYTES,
    },
    identity::OwnerStatementStatus,
    peer_rpc::{unix_time, PeerCredentials},
    Game, RpcRequest,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time::timeout;

// First values, not measured. They bound how long one surface image request
// can wait for peers that listed an image but do not answer.
/// The longest a reachable peer may take to answer one image (at most
/// `MAX_ASSET_BYTES`).
const READ_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest korrid waits for a route to a peer that has no live
/// connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long korrid does not ask a peer again for an image it failed to give.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// The asset ids each peer's latest catalog listed, by the peer's device
/// key. Kept in memory only: the next catalog read replaces a peer's list,
/// and a peer whose read failed keeps its last one.
#[derive(Clone, Default)]
pub(crate) struct ArtListings(Arc<Mutex<BTreeMap<String, BTreeSet<String>>>>);

impl ArtListings {
    pub(crate) fn record(&self, device: &str, games: &[Game]) {
        let listed = games
            .iter()
            .flat_map(|game| {
                game.cover_asset_id
                    .iter()
                    .chain(game.media.iter().flatten().map(|media| &media.asset_id))
            })
            .cloned()
            .collect();
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(device.to_owned(), listed);
    }

    pub(crate) fn holders(&self, asset_id: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|(_, listed)| listed.contains(asset_id))
            .map(|(device, _)| device.clone())
            .collect()
    }
}

/// The federation this device reads peers' images over.
#[derive(Clone)]
struct Federation {
    directory: FederationDirectory,
    credentials: PeerCredentials,
}

/// One device's peer art: the cache, the listings, and the route to peers.
#[derive(Clone)]
pub(crate) struct PeerArt {
    cache: PeerArtCache,
    listings: ArtListings,
    /// (asset id, peer) pairs whose last read failed, and when.
    failed: Arc<Mutex<HashMap<(String, String), Instant>>>,
    federation: Option<Federation>,
}

impl PeerArt {
    /// None when the cache cannot be opened. Peers' images are then not
    /// shown, and the surface falls back as for a game with no art.
    pub(crate) fn open(private_state_root: &Path) -> Option<Self> {
        match PeerArtCache::open(private_state_root, PEER_ART_CACHE_CAP_BYTES) {
            Ok(cache) => Some(Self {
                cache,
                listings: ArtListings::default(),
                failed: Arc::default(),
                federation: None,
            }),
            Err(error) => {
                eprintln!("korrid peer art cache: {error}");
                None
            }
        }
    }

    /// The same cache and listings, read from peers over `directory`.
    pub(crate) fn with_federation(
        mut self,
        directory: FederationDirectory,
        credentials: PeerCredentials,
    ) -> Self {
        self.federation = Some(Federation {
            directory,
            credentials,
        });
        self
    }

    /// The same, read over this device's federation.
    pub(crate) fn with_resources(self, resources: &crate::FederationResources) -> Self {
        self.with_federation(resources.directory.clone(), resources.credentials.clone())
    }

    pub(crate) fn listings(&self) -> &ArtListings {
        &self.listings
    }

    /// The image from the cache. On a miss, from a peer that listed it; the
    /// cache checks the bytes against the id and keeps them.
    pub(crate) async fn asset(&self, asset_id: &str) -> Result<AssignedAsset, PeerArtCacheError> {
        let reader = self.clone();
        let id = asset_id.to_owned();
        self.cache
            .get_or_fetch(asset_id, move || async move { reader.read(&id).await })
            .await
    }

    /// Owner peers that listed the image: those with a live connection
    /// first, then those with a remembered endpoint. A peer that failed to
    /// give this image within `RETRY_AFTER` is not asked.
    async fn read(&self, asset_id: &str) -> Result<Vec<u8>, PeerArtCacheError> {
        let federation = self.federation.as_ref().ok_or(PeerArtCacheError::Fetch)?;
        let holders = self.listings.holders(asset_id);
        if holders.is_empty() {
            return Err(PeerArtCacheError::Fetch);
        }
        let members = federation
            .directory
            .snapshot()
            .map_err(|_| PeerArtCacheError::Fetch)?;
        let (mut connected, mut dialled) = (Vec::new(), Vec::new());
        for device in holders {
            if self.failed_recently(asset_id, &device) {
                continue;
            }
            let Some(member) = members
                .iter()
                .find(|member| member.device_public_key == device)
            else {
                continue;
            };
            if member.membership.status != OwnerStatementStatus::Owned {
                continue;
            }
            if federation.directory.has_peer_connection(&device) {
                connected.push(device);
            } else if member.remembered_endpoint.is_some() {
                dialled.push(device);
            }
        }
        for device in connected.into_iter().chain(dialled) {
            match read_from(federation, &device, asset_id).await {
                Some(bytes) => return Ok(bytes),
                None => self.remember_failure(asset_id, &device),
            }
        }
        Err(PeerArtCacheError::Fetch)
    }

    fn failed_recently(&self, asset_id: &str, device: &str) -> bool {
        self.failed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&(asset_id.to_owned(), device.to_owned()))
            .is_some_and(|at| at.elapsed() < RETRY_AFTER)
    }

    fn remember_failure(&self, asset_id: &str, device: &str) {
        let mut failed = self
            .failed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        failed.retain(|_, at| at.elapsed() < RETRY_AFTER);
        failed.insert((asset_id.to_owned(), device.to_owned()), Instant::now());
    }
}

/// One image from one peer, or None when the peer is not reached in
/// `CONNECT_TIMEOUT`, does not answer in `READ_TIMEOUT`, or refuses.
async fn read_from(federation: &Federation, device: &str, asset_id: &str) -> Option<Vec<u8>> {
    let encoded = federation
        .credentials
        .encode_request(
            device,
            RpcRequest::GameAssetObject(GameAssetObjectRequest {
                asset_id: asset_id.into(),
            }),
            unix_time(),
        )
        .ok()?;
    let connection = timeout(
        CONNECT_TIMEOUT,
        federation.directory.reach_connection(device),
    )
    .await
    .ok()?
    .ok()?;
    let proof = federation.directory.own_endpoint_event(device).ok()?;
    timeout(READ_TIMEOUT, async {
        let mut response = crate::federation::reach::http::post(
            &connection,
            "/peer-game-assets-object",
            encoded.event_json,
            None,
            Some(&proof),
        )
        .await
        .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if body.len().saturating_add(chunk.len()) > MAX_ASSET_BYTES {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        Some(body)
    })
    .await
    .ok()?
}
