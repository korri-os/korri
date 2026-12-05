//! The images this device read from peers, by content address (#584,
//! ADR 0094).
//!
//! Each image is one blob in `peer-blobs/`, named as `blobs/` names its
//! own: `<sha256>.<png|jpg|webp>` (`valid_asset_id`). There is no index
//! file. A blob's modification time is the last time it was shown, and
//! every read moves it to now. `open` scans the folder once; from then on,
//! this process keeps each blob's size and last-shown time in memory and
//! changes them only with the blob. The total stays at or under the cap:
//! the blobs shown least recently go first.

use super::{content_type, valid_asset_id, write_atomically, AssignedAsset, MAX_ASSET_BYTES};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    future::Future,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::SystemTime,
};
use tokio::sync::OnceCell;

/// The most bytes of peer images one device keeps. Fixed; there is no
/// setting (#584).
pub(crate) const PEER_ART_CACHE_CAP_BYTES: u64 = 512 * 1024 * 1024;

const PEER_BLOBS_DIR: &str = "peer-blobs";

#[derive(Clone, Copy, Debug, thiserror::Error, Eq, PartialEq)]
pub(crate) enum PeerArtCacheError {
    #[error("asset id is not a content address")]
    InvalidAssetId,
    #[error("asset bytes do not match the asset id's hash")]
    HashMismatch,
    #[error("asset bytes exceed MAX_ASSET_BYTES")]
    Oversized,
    #[error("asset bytes could not be fetched from a peer")]
    Fetch,
    #[error("peer art storage is unavailable")]
    Storage,
}

/// One fetch of one asset id. Every caller that asks for that id while it
/// runs awaits the same cell and gets the same result.
type FetchInProgress = Arc<OnceCell<Result<AssignedAsset, PeerArtCacheError>>>;

#[derive(Clone)]
pub(crate) struct PeerArtCache {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    cap_bytes: u64,
    blobs: Mutex<Blobs>,
    fetches_in_progress: Mutex<HashMap<String, FetchInProgress>>,
}

/// One caller's hold on a fetch in progress. When the caller returns or is
/// dropped, the fetch is forgotten if it is finished.
struct FetchCaller<'a> {
    inner: &'a Inner,
    asset_id: &'a str,
    fetch: FetchInProgress,
}

impl Drop for FetchCaller<'_> {
    fn drop(&mut self) {
        self.inner.forget_finished_fetch(self.asset_id, &self.fetch);
    }
}

/// What is on disk in `dir`, as this process knows it.
#[derive(Default)]
struct Blobs {
    by_id: HashMap<String, Blob>,
    size_bytes: u64,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Blob {
    len: u64,
    shown: SystemTime,
}

impl PeerArtCache {
    /// Scan `<private_state_root>/game-assets/peer-blobs/` and evict down
    /// to `cap_bytes`. A missing folder is an empty cache; the first store
    /// makes it. Files whose name is not an asset id (a write's temporary
    /// file) are not blobs and are not counted.
    pub(crate) fn open(private_state_root: &Path, cap_bytes: u64) -> io::Result<Self> {
        let dir = private_state_root
            .join(super::STATE_DIR)
            .join(PEER_BLOBS_DIR);
        let mut blobs = Blobs::default();
        match fs::read_dir(&dir) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    let Some(asset_id) = entry.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };
                    if !valid_asset_id(&asset_id) {
                        continue;
                    }
                    let metadata = entry.metadata()?;
                    if !metadata.is_file() {
                        continue;
                    }
                    blobs.record(
                        asset_id,
                        Blob {
                            len: metadata.len(),
                            shown: metadata.modified()?,
                        },
                    );
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let cache = Self {
            inner: Arc::new(Inner {
                dir,
                cap_bytes,
                blobs: Mutex::new(blobs),
                fetches_in_progress: Mutex::new(HashMap::new()),
            }),
        };
        cache
            .inner
            .evict_to_cap(&mut cache.inner.blobs(), None)
            .map_err(|_| io::Error::other("a peer art blob could not be evicted"))?;
        Ok(cache)
    }

    /// Cached bytes, marking them shown now. None when absent or asset id
    /// invalid.
    pub(crate) fn get(&self, asset_id: &str) -> Option<AssignedAsset> {
        self.inner.get(asset_id)
    }

    /// Returns the cached bytes; on a miss, fetches them once, checks them
    /// and stores them. `fetch` runs once even under concurrent callers for
    /// the same id. The bytes must hash to the id's sha256 and be at most
    /// `MAX_ASSET_BYTES`. Storing evicts the least recently shown blobs
    /// until the size is at most the cap.
    ///
    /// Callers that wait on another caller's fetch get its result, error
    /// included. An image larger than the cap is returned and not stored.
    /// If the fetching caller is dropped before its fetch ends, the next
    /// waiting caller runs its own `fetch`. If no caller is waiting, the
    /// fetch is forgotten, and a later call fetches again.
    pub(crate) async fn get_or_fetch<F, Fut>(
        &self,
        asset_id: &str,
        fetch: F,
    ) -> Result<AssignedAsset, PeerArtCacheError>
    where
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = Result<Vec<u8>, PeerArtCacheError>> + Send,
    {
        if !valid_asset_id(asset_id) {
            return Err(PeerArtCacheError::InvalidAssetId);
        }
        if let Some(asset) = self.get_off_thread(asset_id).await? {
            return Ok(asset);
        }
        let caller = self.inner.join_fetch(asset_id);
        caller
            .fetch
            .get_or_init(|| self.fetch_and_store(asset_id, fetch))
            .await
            .clone()
    }

    /// Bytes on disk now; never above the cap after any call returns.
    pub(crate) fn size_bytes(&self) -> u64 {
        self.inner.blobs().size_bytes
    }

    async fn fetch_and_store<F, Fut>(
        &self,
        asset_id: &str,
        fetch: F,
    ) -> Result<AssignedAsset, PeerArtCacheError>
    where
        F: FnOnce() -> Fut + Send,
        Fut: Future<Output = Result<Vec<u8>, PeerArtCacheError>> + Send,
    {
        // A caller whose fetch finished after our miss above has stored it.
        if let Some(asset) = self.get_off_thread(asset_id).await? {
            return Ok(asset);
        }
        let bytes = fetch().await?;
        verify(asset_id, &bytes)?;
        let asset = AssignedAsset {
            bytes,
            content_type: content_type(asset_id),
        };
        if asset.bytes.len() as u64 > self.inner.cap_bytes {
            return Ok(asset);
        }
        let inner = Arc::clone(&self.inner);
        let asset_id = asset_id.to_owned();
        tokio::task::spawn_blocking(move || inner.store(&asset_id, &asset.bytes).map(|()| asset))
            .await
            .map_err(|_| PeerArtCacheError::Storage)?
    }

    async fn get_off_thread(
        &self,
        asset_id: &str,
    ) -> Result<Option<AssignedAsset>, PeerArtCacheError> {
        let inner = Arc::clone(&self.inner);
        let asset_id = asset_id.to_owned();
        tokio::task::spawn_blocking(move || inner.get(&asset_id))
            .await
            .map_err(|_| PeerArtCacheError::Storage)
    }
}

impl Inner {
    fn blobs(&self) -> MutexGuard<'_, Blobs> {
        self.blobs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn fetches_in_progress(&self) -> MutexGuard<'_, HashMap<String, FetchInProgress>> {
        self.fetches_in_progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Join the fetch in progress for this id, or start one.
    fn join_fetch<'a>(&'a self, asset_id: &'a str) -> FetchCaller<'a> {
        let fetch = Arc::clone(
            self.fetches_in_progress()
                .entry(asset_id.to_owned())
                .or_default(),
        );
        FetchCaller {
            inner: self,
            asset_id,
            fetch,
        }
    }

    /// Forget a finished fetch: it has a result, or its last caller was
    /// dropped before it got one. A fetch that other callers still await
    /// stays, and so does a later fetch that took this one's place.
    fn forget_finished_fetch(&self, asset_id: &str, fetch: &FetchInProgress) {
        let mut fetches = self.fetches_in_progress();
        // Handles are cloned only under this lock: one is the map's, and
        // each caller holds one. A count of 2 means this caller is the last.
        let finished = fetch.initialized() || Arc::strong_count(fetch) == 2;
        if finished
            && fetches
                .get(asset_id)
                .is_some_and(|current| Arc::ptr_eq(current, fetch))
        {
            fetches.remove(asset_id);
        }
    }

    /// The file is read outside the lock, so readers do not wait on each
    /// other. A blob evicted meanwhile is either read whole from its open
    /// file or not found.
    fn get(&self, asset_id: &str) -> Option<AssignedAsset> {
        if !valid_asset_id(asset_id) {
            return None;
        }
        let seen = self.blobs().by_id.get(asset_id).copied()?;
        let shown = SystemTime::now();
        let bytes = match read_and_mark_shown(&self.dir.join(asset_id), shown) {
            Ok(bytes) => bytes,
            Err(error) => {
                // Gone from disk: forget it, unless a store wrote it again
                // since we looked.
                let mut blobs = self.blobs();
                if error.kind() == io::ErrorKind::NotFound
                    && blobs.by_id.get(asset_id).is_some_and(|now| *now == seen)
                {
                    blobs.forget(asset_id);
                }
                return None;
            }
        };
        if bytes.len() > MAX_ASSET_BYTES {
            return None;
        }
        if let Some(blob) = self.blobs().by_id.get_mut(asset_id) {
            blob.shown = shown;
        }
        Some(AssignedAsset {
            bytes,
            content_type: content_type(asset_id),
        })
    }

    /// Write one blob atomically, as shown now, and evict down to the cap.
    fn store(&self, asset_id: &str, bytes: &[u8]) -> Result<(), PeerArtCacheError> {
        let path = self.dir.join(asset_id);
        write_atomically(&path, bytes).map_err(|_| PeerArtCacheError::Storage)?;
        // The kernel stamps a write with a coarse clock; an explicit time
        // keeps two blobs written close together in order across a restart.
        let shown = SystemTime::now();
        let _ = File::open(&path).and_then(|file| file.set_modified(shown));
        let mut blobs = self.blobs();
        blobs.record(
            asset_id.to_owned(),
            Blob {
                len: bytes.len() as u64,
                shown,
            },
        );
        self.evict_to_cap(&mut blobs, Some(asset_id))
    }

    /// Remove the blobs shown least recently until the total fits the cap.
    /// `keep` is the blob just stored. Of two shown at the same time, the
    /// lower asset id goes first.
    fn evict_to_cap(&self, blobs: &mut Blobs, keep: Option<&str>) -> Result<(), PeerArtCacheError> {
        while blobs.size_bytes > self.cap_bytes {
            let Some(victim) = blobs
                .by_id
                .iter()
                .filter(|(asset_id, _)| Some(asset_id.as_str()) != keep)
                .min_by_key(|(asset_id, blob)| (blob.shown, *asset_id))
                .map(|(asset_id, _)| asset_id.clone())
            else {
                break;
            };
            match fs::remove_file(self.dir.join(&victim)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(PeerArtCacheError::Storage),
            }
            blobs.forget(&victim);
        }
        Ok(())
    }
}

impl Blobs {
    fn record(&mut self, asset_id: String, blob: Blob) {
        if let Some(earlier) = self.by_id.insert(asset_id, blob) {
            self.size_bytes -= earlier.len;
        }
        self.size_bytes += blob.len;
    }

    fn forget(&mut self, asset_id: &str) {
        if let Some(blob) = self.by_id.remove(asset_id) {
            self.size_bytes -= blob.len;
        }
    }
}

/// Read at most one byte past `MAX_ASSET_BYTES`, then set the file's
/// modification time: its last-shown time.
fn read_and_mark_shown(path: &Path, shown: SystemTime) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    (&file)
        .take(MAX_ASSET_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    // The order survives a restart only through this time. A failure here
    // still serves the image; this process keeps the order in memory.
    let _ = file.set_modified(shown);
    Ok(bytes)
}

fn verify(asset_id: &str, bytes: &[u8]) -> Result<(), PeerArtCacheError> {
    if bytes.len() > MAX_ASSET_BYTES {
        return Err(PeerArtCacheError::Oversized);
    }
    let (hash, _) = asset_id
        .split_once('.')
        .ok_or(PeerArtCacheError::InvalidAssetId)?;
    if hex::encode(Sha256::digest(bytes)) != hash {
        return Err(PeerArtCacheError::HashMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    /// Bytes of `len` that differ by `seed`. The cache does not decode
    /// images, so any bytes do.
    fn bytes(seed: u8, len: usize) -> Vec<u8> {
        (0..len).map(|index| seed ^ (index as u8)).collect()
    }

    fn id(bytes: &[u8]) -> String {
        format!("{}.png", hex::encode(Sha256::digest(bytes)))
    }

    fn dir(private: &Path) -> PathBuf {
        private.join("game-assets").join("peer-blobs")
    }

    fn on_disk(private: &Path) -> Vec<String> {
        let mut names: Vec<String> = match fs::read_dir(dir(private)) {
            Ok(entries) => entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect(),
            Err(_) => Vec::new(),
        };
        names.sort();
        names
    }

    fn disk_bytes(private: &Path) -> u64 {
        on_disk(private)
            .iter()
            .map(|name| fs::metadata(dir(private).join(name)).unwrap().len())
            .sum()
    }

    async fn put(cache: &PeerArtCache, image: &[u8]) -> AssignedAsset {
        let owned = image.to_vec();
        cache
            .get_or_fetch(&id(image), || async move { Ok(owned) })
            .await
            .unwrap()
    }

    /// Two blobs shown in the same nanosecond would order by asset id; a
    /// pause keeps the test's order the shown order.
    fn pause() {
        std::thread::sleep(Duration::from_millis(5));
    }

    #[tokio::test]
    async fn a_reopened_cache_keeps_its_blobs_and_size() {
        let private = tempfile::tempdir().unwrap();
        let (one, two) = (bytes(1, 100), bytes(2, 150));
        {
            let cache = PeerArtCache::open(private.path(), 1_000).unwrap();
            assert_eq!(put(&cache, &one).await.bytes, one);
            assert_eq!(put(&cache, &two).await.bytes, two);
            assert_eq!(cache.size_bytes(), 250);
        }

        let cache = PeerArtCache::open(private.path(), 1_000).unwrap();
        assert_eq!(cache.size_bytes(), 250);
        let asset = cache.get(&id(&one)).unwrap();
        assert_eq!(asset.bytes, one);
        assert_eq!(asset.content_type, "image/png");
        assert_eq!(cache.get(&id(&two)).unwrap().bytes, two);
        assert_eq!(on_disk(private.path()), {
            let mut names = vec![id(&one), id(&two)];
            names.sort();
            names
        });
    }

    #[tokio::test]
    async fn the_size_never_goes_above_the_cap() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 250).unwrap();
        for seed in 0..6 {
            put(&cache, &bytes(seed, 100)).await;
            assert!(cache.size_bytes() <= 250, "{}", cache.size_bytes());
            assert_eq!(cache.size_bytes(), disk_bytes(private.path()));
        }
        assert_eq!(cache.size_bytes(), 200);

        // A smaller cap at open evicts down to it.
        drop(cache);
        let cache = PeerArtCache::open(private.path(), 150).unwrap();
        assert_eq!(cache.size_bytes(), 100);
        assert_eq!(disk_bytes(private.path()), 100);
    }

    #[tokio::test]
    async fn eviction_takes_the_blob_shown_least_recently() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 300).unwrap();
        let [a, b, c, d, e] = [1, 2, 3, 4, 5].map(|seed| bytes(seed, 100));
        for image in [&a, &b, &c] {
            put(&cache, image).await;
            pause();
        }
        // Showing `a` makes `b` the least recently shown.
        assert!(cache.get(&id(&a)).is_some());
        pause();
        put(&cache, &d).await;
        assert!(cache.get(&id(&b)).is_none());
        assert!(!on_disk(private.path()).contains(&id(&b)));
        pause();

        // The order survives a restart: it is each blob's mtime. Shown
        // now, oldest first: c, a, d. Showing `c` leaves `a` oldest.
        drop(cache);
        let cache = PeerArtCache::open(private.path(), 300).unwrap();
        assert!(cache.get(&id(&c)).is_some());
        pause();
        put(&cache, &e).await;
        assert_eq!(on_disk(private.path()), {
            let mut names = vec![id(&c), id(&d), id(&e)];
            names.sort();
            names
        });
    }

    #[tokio::test]
    async fn concurrent_callers_for_one_id_run_one_fetch() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 1_000).unwrap();
        let image = bytes(7, 100);
        let fetches = Arc::new(AtomicUsize::new(0));
        let call = || {
            let (cache, image, fetches) = (cache.clone(), image.clone(), Arc::clone(&fetches));
            async move {
                cache
                    .get_or_fetch(&id(&image), || async move {
                        fetches.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        Ok(image)
                    })
                    .await
            }
        };

        let (first, second) = tokio::join!(tokio::spawn(call()), tokio::spawn(call()));

        assert_eq!(fetches.load(Ordering::SeqCst), 1);
        assert_eq!(first.unwrap().unwrap().bytes, image);
        assert_eq!(second.unwrap().unwrap().bytes, image);
        assert_eq!(cache.size_bytes(), 100);
        assert!(cache.inner.fetches_in_progress().is_empty());
    }

    #[tokio::test]
    async fn a_fetch_dropped_midway_is_forgotten_and_a_later_call_fetches_again() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 1_000).unwrap();
        let image = bytes(8, 100);
        let fetches = AtomicUsize::new(0);
        let asked = id(&image);
        let (started, fetch_started) = tokio::sync::oneshot::channel();

        let call = cache.get_or_fetch(&asked, || async {
            fetches.fetch_add(1, Ordering::SeqCst);
            let _ = started.send(());
            std::future::pending().await
        });
        // The call is dropped once its fetch has started.
        tokio::select! {
            _ = call => panic!("the fetch never ends"),
            _ = fetch_started => {}
        }

        assert!(cache.inner.fetches_in_progress().is_empty());
        let owned = image.clone();
        let asset = cache
            .get_or_fetch(&asked, || async {
                fetches.fetch_add(1, Ordering::SeqCst);
                Ok(owned)
            })
            .await
            .unwrap();
        assert_eq!(asset.bytes, image);
        assert_eq!(fetches.load(Ordering::SeqCst), 2);
        assert!(cache.inner.fetches_in_progress().is_empty());
    }

    #[tokio::test]
    async fn bytes_that_do_not_match_the_hash_are_rejected_and_not_stored() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 1_000).unwrap();
        let asked = id(&bytes(1, 100));

        let result = cache
            .get_or_fetch(&asked, || async { Ok(bytes(2, 100)) })
            .await;

        assert_eq!(result, Err(PeerArtCacheError::HashMismatch));
        assert_eq!(cache.size_bytes(), 0);
        assert!(cache.get(&asked).is_none());
        assert!(on_disk(private.path()).is_empty());
    }

    #[tokio::test]
    async fn bytes_over_the_asset_limit_are_rejected_and_not_stored() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), PEER_ART_CACHE_CAP_BYTES).unwrap();
        let image = bytes(3, MAX_ASSET_BYTES + 1);
        let owned = image.clone();

        let result = cache
            .get_or_fetch(&id(&image), || async move { Ok(owned) })
            .await;

        assert_eq!(result, Err(PeerArtCacheError::Oversized));
        assert_eq!(cache.size_bytes(), 0);
        assert!(on_disk(private.path()).is_empty());
    }

    #[tokio::test]
    async fn an_invalid_asset_id_is_rejected_without_a_fetch() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 1_000).unwrap();
        let fetches = AtomicUsize::new(0);
        let upper = id(&bytes(1, 10))
            .to_ascii_uppercase()
            .replace(".PNG", ".png");
        let gif = id(&bytes(1, 10)).replace(".png", ".gif");
        for asset_id in [
            "../../keys/device.key",
            "",
            "abc.png",
            upper.as_str(),
            gif.as_str(),
        ] {
            let result = cache
                .get_or_fetch(asset_id, || async {
                    fetches.fetch_add(1, Ordering::SeqCst);
                    Ok(Vec::new())
                })
                .await;
            assert_eq!(result, Err(PeerArtCacheError::InvalidAssetId), "{asset_id}");
            assert!(cache.get(asset_id).is_none(), "{asset_id}");
        }
        assert_eq!(fetches.load(Ordering::SeqCst), 0);
        assert!(on_disk(private.path()).is_empty());
    }

    #[tokio::test]
    async fn an_image_larger_than_the_cap_is_returned_and_not_stored() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 50).unwrap();
        let image = bytes(4, 100);

        let asset = put(&cache, &image).await;

        assert_eq!(asset.bytes, image);
        assert_eq!(cache.size_bytes(), 0);
        assert!(cache.get(&id(&image)).is_none());
        assert!(on_disk(private.path()).is_empty());
    }

    #[tokio::test]
    async fn a_failed_fetch_stores_nothing() {
        let private = tempfile::tempdir().unwrap();
        let cache = PeerArtCache::open(private.path(), 1_000).unwrap();
        let asked = id(&bytes(1, 100));

        let result = cache
            .get_or_fetch(&asked, || async { Err(PeerArtCacheError::Fetch) })
            .await;

        assert_eq!(result, Err(PeerArtCacheError::Fetch));
        assert!(cache.get(&asked).is_none());
        // The failure is not remembered: a later call fetches again.
        let image = bytes(1, 100);
        let owned = image.clone();
        let asset = cache
            .get_or_fetch(&asked, || async move { Ok(owned) })
            .await
            .unwrap();
        assert_eq!(asset.bytes, image);
    }
}
