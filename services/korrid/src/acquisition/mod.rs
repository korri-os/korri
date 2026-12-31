//! Acquisition owns downloads, verification and publication; plugins supply data.
//! Ready is a cache-directory fact. Only active work and failures live in memory.
pub mod archive;
pub mod artwork;
pub mod claims;
mod download;
mod game;
mod install;
pub(crate) mod netplay;
pub(crate) mod pieces;
pub(crate) mod placement;
pub(crate) mod play;
mod policy;
mod sleep;
mod space;
pub mod turns;
mod types;
mod unit;

use crate::{
    plugin::{ArtifactRecord, PluginRegistry},
    RpcFailure,
};
use indexmap::IndexSet;

pub(crate) use download::DownloadEngine;
pub use game::GameContext;
pub(crate) use game::{acquired_game_content, discovered_provider_game};
pub(super) use install::Listed;
pub(crate) use install::{Member, Place};
use install::{Queue, Running, Stop, Turn, TurnWait};
pub use play::{InstallYield, YieldPace, YieldReason};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;
pub(crate) use types::Failure;
pub use types::{
    AcquireArtifactRequest, AcquireCancelRequest, AcquireJobOutcome, AcquireJobState,
    AcquireJobStatus, AcquireStatusRequest, AcquisitionCancelRequest, AcquisitionDownloadRequest,
    AcquisitionOutcome, AcquisitionPluginsPayload, AcquisitionProvider, AcquisitionRemoveRequest,
    AcquisitionSnapshot, AcquisitionStartRequest, AcquisitionStatusRequest, ArtifactState,
    ArtifactStatus, DetailsOutcome, DetailsRequest, PluginListOutcome, PluginListResponse,
    SearchOutcome, SearchRequest, SearchResponse,
};

/// The install manager (`install.rs`, ADR 0092) runs every install of this
/// device, one at a time. `waiting` is the person's order, front first; a
/// launch moves its artifacts to the front and pauses a background job,
/// which later resumes with `Range`. A queued contribution always has a
/// `.part` marker, so a restart can rebuild the queue from the cache alone.
#[derive(Clone, Default)]
pub struct AcquisitionCoordinator {
    queue: Arc<Mutex<Queue>>,
    engine: download::DownloadEngine,
    sleep: sleep::SleepBlock,
    /// Game acquisition: provider claims and acquire jobs (ADR 0016).
    games: game::GameAcquisition,
    /// ADR 0092 (#552): devices as install sources.
    pieces: pieces::Pieces,
}

enum Next {
    Ticket(watch::Receiver<bool>),
    Artifact(
        PathBuf,
        Box<ArtifactRecord>,
        Option<PathBuf>,
        PathBuf,
        PathBuf,
        watch::Receiver<Stop>,
        watch::Sender<bool>,
    ),
}
struct Job {
    artifact: ArtifactRecord,
    unpack: Option<PathBuf>,
    root: PathBuf,
    private_root: PathBuf,
    state: ArtifactState,
}
/// The artifacts of one game's default route, release artifacts first.
pub(crate) struct GameArtifacts {
    pub ids: Vec<String>,
    /// Every artifact that one of the game's declared releases names.
    pub release: BTreeSet<String>,
}

impl AcquisitionCoordinator {
    pub(crate) fn busy(&self) -> bool {
        let queue_busy = {
            let queue = self.lock();
            queue.worker || queue.running.is_some() || !queue.waiting.is_empty()
        };
        queue_busy || self.games.busy() || self.pieces.busy()
    }

    pub(crate) fn pieces(&self) -> &pieces::Pieces {
        &self.pieces
    }

    /// ADR 0092 (#556): every install of this device, and the pieces it
    /// serves, yield to the play that `source` reports.
    pub(crate) fn yield_to(&self, source: Arc<dyn play::PlaySource>) {
        self.pieces.gate().yield_to(source.clone());
        self.engine.gate.yield_to(source.clone());
        self.games.yield_to(source);
    }

    /// How the installs of this device yield to play now: none while they
    /// run at full pace or nothing installs.
    pub(crate) fn install_yield(&self) -> Option<InstallYield> {
        [
            self.pieces.gate().taking_now(),
            self.engine.gate.taking_now(),
            self.games.taking_now(),
        ]
        .into_iter()
        .flatten()
        .max_by_key(|pace| pace.pace == YieldPace::Paused)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().expect("acquisition queue mutex poisoned")
    }

    /// Startup recovery without a library, as tests start a device.
    #[cfg(test)]
    pub(crate) fn recover(
        &self,
        root: &Path,
        private_root: &Path,
        registry: &PluginRegistry,
    ) -> Result<(), RpcFailure> {
        self.recover_installs(root, private_root, registry, None)
    }

    /// ADR 0013 artifact recovery first, so pinned downloads resume; then
    /// the ADR 0016 provider caches, whose errors are only logged; then, with
    /// a library to write to, the provider installs a restart interrupted
    /// (ADR 0092). The line then takes the person's saved order, and only
    /// then does its worker start.
    pub(crate) fn recover_installs(
        &self,
        root: &Path,
        private_root: &Path,
        registry: &PluginRegistry,
        games: Option<&GameContext>,
    ) -> Result<(), RpcFailure> {
        // The person's order, read before recovery refills the line.
        let order = install::read_order(private_root);
        {
            let mut queue = self.lock();
            queue.holding = true;
            queue
                .private_root
                .get_or_insert_with(|| private_root.to_path_buf());
        }
        let artifacts = self.recover_artifacts(root, private_root, registry);
        match self.games.recover(root, registry) {
            Ok(unrecorded) => {
                for hex in unrecorded {
                    eprintln!(
                        "korrid acquisition recovery: install folder {hex} has no library release; the next Get of that game records it"
                    );
                }
            }
            Err(error) => eprintln!(
                "korrid acquisition recovery: provider caches: {}",
                error.rpc().message
            ),
        }
        if let Some(context) = games {
            self.games.resume(self, context);
        }
        {
            let mut queue = self.lock();
            queue.holding = false;
            queue.written = Some(order.clone());
            queue.sort_by_order(&order);
        }
        self.ensure_worker();
        artifacts
    }

    fn recover_artifacts(
        &self,
        root: &Path,
        private_root: &Path,
        registry: &PluginRegistry,
    ) -> Result<(), RpcFailure> {
        let mut interrupted = Vec::new();
        for artifact in registry.artifacts().values() {
            let base = placement::contribution(root, artifact);
            if !placement::is_ready(&base) {
                continue;
            }
            let recovery = (|| {
                // Another live daemon owns this contribution; leave it alone.
                let Some(_guard) = placement::lock(&base)? else {
                    return Ok(false);
                };
                unit::reclaim(artifact)?;
                placement::clean_work(&base)?;
                if placement::is_ready(&placement::ready_path(root, artifact)) {
                    if base.join(".downloads").is_dir() {
                        std::fs::remove_dir_all(base.join(".downloads"))?;
                    }
                    return Ok(false);
                }
                Ok::<bool, Failure>(true)
            })();
            if recovery.map_err(Failure::rpc)? {
                // Downloads with no ready directory always mean interrupted.
                if let Some(since) = placement::interrupted_since(&base) {
                    interrupted.push((since, artifact));
                }
            }
        }
        interrupted.sort_by_key(|(since, _)| *since);
        let ids: Vec<_> = interrupted
            .into_iter()
            .map(|(_, artifact)| artifact.id.clone())
            .collect();
        // One artifact that can no longer be queued must not hold back others.
        for id in ids {
            if let Err(failure) = self.enqueue(root, private_root, registry, &[id], false) {
                eprintln!("korrid acquisition recovery: {}", failure.message);
            }
        }
        Ok(())
    }

    pub fn status(
        &self,
        root: &Path,
        registry: &PluginRegistry,
        ids: Option<&[String]>,
    ) -> Result<AcquisitionSnapshot, RpcFailure> {
        let artifacts: Vec<_> = match ids {
            Some(ids) => ids
                .iter()
                .map(|id| registry.artifact(id))
                .collect::<Result<_, _>>()
                .map_err(|_| unknown_artifact())?,
            None => registry.artifacts().values().collect(),
        };
        self.ensure_worker();
        let queue = self.lock();
        Ok(AcquisitionSnapshot {
            artifacts: artifacts
                .into_iter()
                .map(|artifact| {
                    let path = placement::ready_path(root, artifact);
                    let state = if placement::is_ready(&path) {
                        ArtifactState::Ready {
                            path: path.display().to_string(),
                        }
                    } else {
                        queue
                            .jobs
                            .get(&placement::contribution(root, artifact))
                            .filter(|job| {
                                job.artifact.version == artifact.version
                                    && !matches!(job.state, ArtifactState::Ready { .. })
                            })
                            .map(|job| job.state.clone())
                            .unwrap_or(ArtifactState::Missing)
                    };
                    ArtifactStatus {
                        id: artifact.id.clone(),
                        title: title(registry, artifact),
                        version: artifact.version.clone(),
                        bytes_total: declared_bytes(artifact),
                        state,
                        release: None,
                    }
                })
                .collect(),
        })
    }

    /// Status of one game's artifacts, marking those its releases name.
    pub(crate) fn game_status(
        &self,
        root: &Path,
        registry: &PluginRegistry,
        game: &GameArtifacts,
    ) -> Result<AcquisitionSnapshot, RpcFailure> {
        let mut snapshot = self.status(root, registry, Some(&game.ids))?;
        for status in &mut snapshot.artifacts {
            if game.release.contains(&status.id) {
                status.release = Some(true);
            }
        }
        Ok(snapshot)
    }

    /// A launch is waiting for these: they go to the front, in this order.
    pub fn start(
        &self,
        root: &Path,
        private_root: &Path,
        registry: &PluginRegistry,
        ids: &[String],
    ) -> Result<AcquisitionSnapshot, RpcFailure> {
        self.enqueue(root, private_root, registry, ids, true)?;
        self.status(root, registry, Some(ids))
    }

    /// The Download action: every artifact of the route, behind earlier ones.
    pub(crate) fn download(
        &self,
        root: &Path,
        private_root: &Path,
        registry: &PluginRegistry,
        game: &GameArtifacts,
    ) -> Result<AcquisitionSnapshot, RpcFailure> {
        self.enqueue(root, private_root, registry, &game.ids, false)?;
        self.game_status(root, registry, game)
    }

    fn enqueue(
        &self,
        root: &Path,
        private_root: &Path,
        registry: &PluginRegistry,
        ids: &[String],
        front: bool,
    ) -> Result<(), RpcFailure> {
        // Resolve every id before starting any effects for this request.
        let artifacts = ids
            .iter()
            .map(|id| {
                let artifact = registry
                    .artifact(id)
                    .map_err(|_| unknown_artifact())?
                    .clone();
                let unpack = artifact
                    .unpack
                    .as_ref()
                    .map(|key| registry.installed_file(id, key))
                    .transpose()
                    .map_err(|_| Failure::Unpack.rpc())?;
                Ok((artifact, unpack))
            })
            .collect::<Result<Vec<_>, RpcFailure>>()?;
        {
            let mut queue = self.lock();
            let mut first = Vec::new();
            for (artifact, unpack) in artifacts {
                let base = placement::contribution(root, &artifact);
                if placement::is_ready(&placement::ready_path(root, &artifact)) {
                    continue;
                }
                let running = queue.running.as_ref().is_some_and(|run| run.base == base);
                if running || first.contains(&base) {
                    if running && front {
                        first.push(base);
                    }
                    continue;
                }
                if let Some(position) = queue.waiting.iter().position(|item| *item == base) {
                    let member = Member::Artifact(artifact.id.clone());
                    queue.remember(private_root, &base, member);
                    if front {
                        queue.waiting.remove(position);
                        first.push(base);
                    }
                    continue;
                }
                let state = match placement::mark_queued(root, &artifact) {
                    Ok(()) => ArtifactState::Queued,
                    Err(error) => ArtifactState::Failed {
                        reason: error.rpc(),
                    },
                };
                let queued = matches!(state, ArtifactState::Queued);
                if queued {
                    let member = Member::Artifact(artifact.id.clone());
                    queue.remember(private_root, &base, member);
                }
                queue.jobs.insert(
                    base.clone(),
                    Job {
                        artifact,
                        unpack,
                        root: root.to_path_buf(),
                        private_root: private_root.to_path_buf(),
                        state,
                    },
                );
                if !queued {
                    continue;
                }
                if front {
                    first.push(base);
                } else {
                    queue.waiting.push_back(base);
                }
            }
            if front {
                // A background download pauses for the launch and resumes
                // next, before anything else that was waiting.
                queue.place_front(first);
            }
            queue.persist();
        }
        self.ensure_worker();
        Ok(())
    }

    fn ensure_worker(&self) {
        let mut queue = self.lock();
        if queue.worker || queue.holding || queue.waiting.is_empty() {
            return;
        }
        // Startup may run outside a runtime; the next request starts it then.
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        queue.worker = true;
        handle.spawn(self.clone().work());
    }

    /// ADR 0016 and ADR 0092: a provider game job or an install from devices
    /// joins the line. A `member` is kept across a restart in the order file.
    pub(super) fn queue_turn(&self, key: PathBuf, place: Place, listed: Listed<'_>) -> TurnWait {
        let (sender, grants) = tokio::sync::mpsc::unbounded_channel();
        let key = {
            let mut queue = self.lock();
            // Two installs never share a place: a second install under a
            // path that is already in the line (the same release from
            // devices and from netplay) waits behind the first under its
            // own key, instead of taking the first one's turn.
            let mut key = key;
            let base = key.clone();
            let mut count = 0;
            while queue.tickets.contains_key(&key)
                || queue.waiting.contains(&key)
                || queue.running.as_ref().is_some_and(|run| run.base == key)
            {
                count += 1;
                key = base.join(format!(".turn-{count}"));
            }
            queue.tickets.insert(key.clone(), sender);
            match listed {
                #[cfg(test)]
                Listed::Hidden => (),
                Listed::Kept(private_root, member) => queue.remember(private_root, &key, member),
                Listed::Shown(member) => {
                    queue.members.insert(key.clone(), member);
                    queue.transient.insert(key.clone());
                }
            }
            match place {
                Place::Back => {
                    queue.waiting.push_back(key.clone());
                    queue.persist();
                }
                Place::Front => queue.place_front(vec![key.clone()]),
            }
            key
        };
        self.ensure_worker();
        TurnWait {
            key,
            grants,
            queue: self.queue.clone(),
        }
    }

    /// A waiting install goes to the front of the line, as `Place::Front`
    /// puts a new one there. An install that runs or left the line stays.
    pub(super) fn to_front(&self, key: &Path) {
        let mut queue = self.lock();
        if queue.waiting.iter().any(|waiting| waiting == key) {
            queue.place_front(vec![key.to_path_buf()]);
        }
    }

    /// Move a waiting install to `index` in the line (0 is next). False
    /// when it does not wait.
    pub(crate) fn reorder(&self, member: &Member, index: usize) -> bool {
        self.lock().reorder(member, index)
    }

    /// A failed artifact leaves the queue but stays visible until dismissed.
    /// Include unlisted work too: status starts a deferred worker.
    pub(crate) fn needs_line_status(&self) -> bool {
        let queue = self.lock();
        queue.running.is_some()
            || !queue.waiting.is_empty()
            || queue
                .jobs
                .values()
                .any(|job| matches!(job.state, ArtifactState::Failed { .. }))
    }

    /// The person's line: the running install first, then those that wait.
    /// Only installs that a restart keeps are named.
    pub(crate) fn line(&self) -> Vec<Member> {
        let queue = self.lock();
        queue
            .running
            .iter()
            .map(|running| &running.base)
            .chain(queue.waiting.iter())
            .filter_map(|key| queue.members.get(key).cloned())
            .collect()
    }

    async fn work(self) {
        let mut sleep_guard = None;
        loop {
            let next = {
                let mut queue = self.lock();
                let Some(base) = queue.waiting.pop_front() else {
                    queue.worker = false;
                    break;
                };
                if queue.tickets.contains_key(&base) {
                    match queue.grant(base) {
                        Some(finished) => Next::Ticket(finished),
                        None => continue,
                    }
                } else {
                    let Some(job) = queue.jobs.get_mut(&base) else {
                        continue;
                    };
                    job.state = ArtifactState::Downloading {
                        file: 1,
                        file_count: job.artifact.files.len() as u32,
                        bytes_done: 0,
                        bytes_total: declared_bytes(&job.artifact),
                        bytes_per_second: None,
                    };
                    let next = (
                        base.clone(),
                        job.artifact.clone(),
                        job.unpack.clone(),
                        job.root.clone(),
                        job.private_root.clone(),
                    );
                    let (stop, stop_rx) = watch::channel(Stop::Run);
                    let (done, done_rx) = watch::channel(false);
                    queue.running = Some(Running {
                        base,
                        stop,
                        done: done_rx,
                        pausable: false,
                    });
                    Next::Artifact(
                        next.0,
                        Box::new(next.1),
                        next.2,
                        next.3,
                        next.4,
                        stop_rx,
                        done,
                    )
                }
            };
            if sleep_guard.is_none() {
                sleep_guard = Some(self.sleep.block().await);
            }
            let (base, artifact, unpack, root, private_root, stop, done) = match next {
                Next::Artifact(base, artifact, unpack, root, private_root, stop, done) => {
                    (base, *artifact, unpack, root, private_root, stop, done)
                }
                Next::Ticket(mut finished) => {
                    while !*finished.borrow() {
                        if finished.changed().await.is_err() {
                            break;
                        }
                    }
                    // The install wrote its end itself; a task that a stop
                    // dropped writes nothing, so the saved order stays.
                    self.lock().running = None;
                    continue;
                }
            };
            let result = acquire(
                &root,
                &private_root,
                &artifact,
                unpack,
                self.engine.clone(),
                &self.queue,
                &base,
                stop.clone(),
            )
            .await;
            let stopped = *stop.borrow();
            {
                let mut queue = self.lock();
                queue.running = None;
                let state = match result {
                    Ok(()) => ArtifactState::Ready {
                        path: placement::ready_path(&root, &artifact)
                            .display()
                            .to_string(),
                    },
                    Err(Failure::Cancelled) if stopped == Stop::Pause => ArtifactState::Queued,
                    Err(Failure::Cancelled) => ArtifactState::Missing,
                    Err(error) => ArtifactState::Failed {
                        reason: error.rpc(),
                    },
                };
                // A paused job waits again; any other end leaves the line.
                if !matches!(state, ArtifactState::Queued) {
                    queue.members.remove(&base);
                }
                if let Some(job) = queue.jobs.get_mut(&base) {
                    job.state = state;
                }
                queue.persist();
            }
            if stopped == Stop::Cancel {
                if let Err(error) = discard_partials(&base).await {
                    eprintln!(
                        "korrid acquisition: partial files stayed after cancel: {}",
                        error.message
                    );
                }
            }
            let _ = done.send(true);
        }
        drop(sleep_guard);
    }

    /// Stop one download, delete its partial files and leave the queue.
    /// Unpacking cannot be cancelled.
    pub async fn cancel(
        &self,
        root: &Path,
        registry: &PluginRegistry,
        id: &str,
    ) -> Result<AcquisitionSnapshot, RpcFailure> {
        let artifact = registry.artifact(id).map_err(|_| unknown_artifact())?;
        let base = placement::contribution(root, artifact);
        enum Cancel {
            /// Unpacking cannot be cancelled.
            Unpacking,
            /// The worker stops the job and deletes its partial files.
            Running(watch::Receiver<bool>),
            /// Nothing runs: delete the partial files here.
            Idle,
        }
        let cancel = {
            let mut queue = self.lock();
            let unpacking = queue
                .jobs
                .get(&base)
                .is_some_and(|job| matches!(job.state, ArtifactState::Unpacking));
            if unpacking {
                Cancel::Unpacking
            } else if let Some(running) = queue.running.as_ref().filter(|run| run.base == base) {
                let _ = running.stop.send(Stop::Cancel);
                let done = running.done.clone();
                // A job a launch just paused is also back in the queue.
                queue.waiting.retain(|item| *item != base);
                Cancel::Running(done)
            } else {
                queue.waiting.retain(|item| *item != base);
                queue.members.remove(&base);
                queue.persist();
                if let Some(job) = queue.jobs.get_mut(&base) {
                    if matches!(job.state, ArtifactState::Queued) {
                        job.state = ArtifactState::Missing;
                    }
                }
                Cancel::Idle
            }
        };
        match cancel {
            Cancel::Unpacking => (),
            Cancel::Running(mut done) => {
                while !*done.borrow() {
                    if done.changed().await.is_err() {
                        break;
                    }
                }
            }
            Cancel::Idle => discard_partials(&base).await?,
        }
        self.status(root, registry, None)
    }

    /// Remove download (ADR 0013): only the game's own release artifacts,
    /// never a runner's, and never one another game in the library names.
    pub(crate) async fn remove(
        &self,
        root: &Path,
        registry: &PluginRegistry,
        game_id: &str,
        game: &GameArtifacts,
    ) -> Result<AcquisitionSnapshot, RpcFailure> {
        let (snapshot, _) = crate::config::settings::runner_choice_snapshot(root)
            .map_err(crate::game_routes::settings_failure)?;
        let runner_artifacts: BTreeSet<&str> = registry
            .runners()
            .values()
            .flat_map(|runner| runner.artifacts.iter().map(String::as_str))
            .collect();
        let shared: BTreeSet<String> = snapshot
            .library
            .keys()
            .filter(|id| *id != game_id)
            .flat_map(|id| release_artifacts(&snapshot, registry, id))
            .collect();
        {
            let queue = self.lock();
            let busy = game.ids.iter().chain(&game.release).any(|id| {
                // Ready is the directory, even while the worker finishes up.
                registry.artifact(id).is_ok_and(|artifact| {
                    let base = placement::contribution(root, artifact);
                    !placement::is_ready(&placement::ready_path(root, artifact))
                        && (queue.running.as_ref().is_some_and(|run| run.base == base)
                            || queue.waiting.contains(&base))
                })
            });
            if busy {
                return Err(busy_failure());
            }
        }
        // ADR 0016 Q4: an acquired game's ready directory is the release's own content.
        // Another game naming the same release keeps it; a working job for
        // this game asks for Cancel first.
        if self.games.busy_for_game(&snapshot, game_id) {
            return Err(busy_failure());
        }
        for (key, ready) in game::acquired_game_dirs(root, registry, &snapshot, game_id) {
            let shared = snapshot.library.iter().any(|(id, other)| {
                id != game_id
                    && other
                        .releases
                        .iter()
                        .any(|release| release.identity.as_ref().is_some_and(|i| i.value() == key))
            });
            if !shared {
                placement::discard_work(&ready).map_err(Failure::rpc)?;
            }
        }
        for id in &game.release {
            if runner_artifacts.contains(id.as_str()) || shared.contains(id) {
                continue;
            }
            let Ok(artifact) = registry.artifact(id) else {
                continue;
            };
            let ready = placement::ready_path(root, artifact);
            if !placement::is_ready(&ready) {
                continue;
            }
            let base = placement::contribution(root, artifact);
            let Some(_guard) = lock_briefly(&base).await? else {
                return Err(busy_failure());
            };
            placement::discard_work(&ready).map_err(Failure::rpc)?;
        }
        self.game_status(root, registry, game)
    }
}

/// Take `.lock`, waiting up to two seconds. A writer that just stopped,
/// publication right after its rename, or a process that one of them forked
/// can hold it for a moment. `None` means another live holder keeps it.
async fn lock_briefly(base: &Path) -> Result<Option<std::fs::File>, RpcFailure> {
    for _ in 0..100 {
        if let Some(guard) = placement::lock(base).map_err(Failure::rpc)? {
            return Ok(Some(guard));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(None)
}

/// Cancel deletes downloaded files; a live writer elsewhere keeps its own.
async fn discard_partials(base: &Path) -> Result<(), RpcFailure> {
    if !placement::is_ready(base) {
        return Ok(());
    }
    let Some(_guard) = lock_briefly(base).await? else {
        return Ok(());
    };
    placement::remove_downloads(base).map_err(Failure::rpc)
}

/// Game acquisition RPC (ADR 0016); see `game.rs`.
impl AcquisitionCoordinator {
    pub fn providers(&self, registry: &PluginRegistry) -> PluginListResponse {
        self.games.providers(registry)
    }
    pub async fn search(
        &self,
        registry: &PluginRegistry,
        request: &SearchRequest,
    ) -> Result<SearchResponse, RpcFailure> {
        self.games.search(registry, request).await
    }
    pub async fn details(
        &self,
        registry: &PluginRegistry,
        request: &DetailsRequest,
    ) -> Result<claims::ProviderClaimDetails, RpcFailure> {
        self.games.details(registry, request).await
    }
    pub async fn acquire(
        &self,
        context: &GameContext,
        request: &AcquireArtifactRequest,
    ) -> Result<AcquireJobStatus, RpcFailure> {
        self.games
            .acquire(self, context, request, Place::Back)
            .await
    }
    /// ADR 0092: an install at a chosen place in the line; play-here goes
    /// to the front.
    #[cfg_attr(not(test), allow(dead_code))] // #575: a provider install at the front of the line.
    pub(crate) async fn acquire_at(
        &self,
        context: &GameContext,
        request: &AcquireArtifactRequest,
        place: Place,
    ) -> Result<AcquireJobStatus, RpcFailure> {
        self.games.acquire(self, context, request, place).await
    }
    pub fn acquire_status(&self, job_id: &str) -> Result<AcquireJobStatus, RpcFailure> {
        self.games.status(job_id)
    }
    pub async fn acquire_cancel(&self, job_id: &str) -> Result<AcquireJobStatus, RpcFailure> {
        self.games.cancel(job_id).await
    }
}

#[allow(clippy::too_many_arguments)]
async fn acquire(
    root: &Path,
    private_root: &Path,
    artifact: &ArtifactRecord,
    unpack: Option<PathBuf>,
    engine: download::DownloadEngine,
    queue: &Arc<Mutex<Queue>>,
    job: &Path,
    mut stopped: watch::Receiver<Stop>,
) -> Result<(), Failure> {
    let set_state = |state: ArtifactState| {
        if let Some(job) = queue
            .lock()
            .expect("acquisition queue mutex poisoned")
            .jobs
            .get_mut(job)
        {
            job.state = state;
        }
    };
    let base = placement::prepare(root, artifact)?;
    let guard;
    loop {
        if *stopped.borrow() != Stop::Run {
            return Err(Failure::Cancelled);
        }
        if let Some(lock) = placement::lock(&base)? {
            guard = lock;
            break;
        }
        tokio::select! {
            _ = stopped.changed() => return Err(Failure::Cancelled),
            _ = tokio::time::sleep(Duration::from_millis(100)) => (),
        }
    }
    let stale_artifact = artifact.clone();
    tokio::task::spawn_blocking(move || unit::reclaim(&stale_artifact))
        .await
        .map_err(|_| Failure::Unpack)??;
    placement::clean_work(&base)?;
    if placement::is_ready(&placement::ready_path(root, artifact)) {
        return Ok(());
    }
    let downloads = placement::downloads(&base)?;
    let mut files = Vec::new();
    let mut completed = 0;
    let mut sizes: Vec<_> = artifact.files.iter().map(|file| file.bytes).collect();
    for (index, file) in artifact.files.iter().enumerate() {
        let path = tokio::select! {
            biased;
            _ = stopped.changed() => return Err(Failure::Cancelled),
            path = engine.fetch(file, &downloads, |progress| {
                if sizes[index].is_none() { sizes[index] = progress.total; }
                set_state(ArtifactState::Downloading {
                    file: index as u32 + 1, file_count: artifact.files.len() as u32,
                    bytes_done: completed + progress.done, bytes_total: total_bytes(&sizes), bytes_per_second: progress.rate,
                });
            }) => path?,
        };
        let bytes = std::fs::metadata(&path)?.len();
        sizes[index].get_or_insert(bytes);
        completed += bytes;
        files.push(path);
    }
    {
        // Pause and cancel decide under the same lock, so a stop that saw
        // Downloading is never lost once unpacking starts.
        let mut queue = queue.lock().expect("acquisition queue mutex poisoned");
        if *stopped.borrow() != Stop::Run {
            return Err(Failure::Cancelled);
        }
        if let Some(job) = queue.jobs.get_mut(job) {
            job.state = ArtifactState::Unpacking;
        }
    }
    let private_root = private_root.to_path_buf();
    let artifact = artifact.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = guard; // Keep cross-process exclusion until publication completes.
        placement::publish(&base, &private_root, &artifact, unpack.as_deref(), &files)
    })
    .await
    .map_err(|_| Failure::Unpack)?
}

fn total_bytes(sizes: &[Option<u64>]) -> Option<u64> {
    sizes
        .iter()
        .try_fold(0u64, |sum, size| sum.checked_add((*size)?))
}
fn declared_bytes(artifact: &ArtifactRecord) -> Option<u64> {
    total_bytes(
        &artifact
            .files
            .iter()
            .map(|file| file.bytes)
            .collect::<Vec<_>>(),
    )
}
fn title(registry: &PluginRegistry, artifact: &ArtifactRecord) -> String {
    artifact.title.clone().unwrap_or_else(|| {
        let (owner, key) = artifact.id.split_once('/').expect("validated artifact id");
        format!(
            "{} {key}",
            registry.plugin_title(owner).expect("loaded artifact owner")
        )
    })
}
fn failure_title(title: &str) -> String {
    // A plugin title is presentation data, not permission to echo a private URL
    // or path in an error. Normal artifact titles remain useful in launch copy.
    if title.contains(['/', '\\', ':', '@'])
        || title
            .split_whitespace()
            .any(|word| word.len() >= 40 && word.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        "Required downloads".into()
    } else {
        crate::launcher::redaction::status_text(title, 80)
    }
}
fn unknown_artifact() -> RpcFailure {
    RpcFailure::new(
        "AcquisitionUnknownArtifact",
        "The requested download is not available.",
    )
}

fn busy_failure() -> RpcFailure {
    RpcFailure::new(
        "AcquisitionBusy",
        "This game is still downloading. Cancel the download first.",
    )
}

/// A route's artifacts: the release's first, then the runner's, once each.
pub(crate) fn route_artifact_ids(
    registry: &PluginRegistry,
    route: &crate::config::resolver::ResolvedRoute,
) -> Result<Vec<String>, RpcFailure> {
    let mut ids: IndexSet<String> = route
        .artifact_target
        .iter()
        .flat_map(|target| target.release_artifacts.iter().cloned())
        .collect();
    ids.extend(
        registry
            .artifacts_for_runner(&route.runner_id)
            .map_err(|_| unknown_artifact())?
            .into_iter()
            .map(|artifact| artifact.id.clone()),
    );
    Ok(ids.into_iter().collect())
}

/// Used by both the launch gate and launch input: one directory-based truth.
/// A route refuses until its release's and its runner's artifacts are ready.
pub(crate) fn require_ready(
    root: &Path,
    registry: &PluginRegistry,
    route: &crate::config::resolver::ResolvedRoute,
) -> Result<(), RpcFailure> {
    let artifacts = route_artifact_ids(registry, route)?
        .iter()
        .map(|id| registry.artifact(id).map_err(|_| unknown_artifact()))
        .collect::<Result<Vec<_>, _>>()?;
    let missing: Vec<_> = artifacts
        .iter()
        .filter(|artifact| !placement::is_ready(&placement::ready_path(root, artifact)))
        .collect();
    if !missing.is_empty() {
        return Err(RpcFailure::new(
            "ArtifactsNotReady",
            crate::launcher::redaction::status_text(
                &format!(
                    "{} are not downloaded yet.",
                    missing
                        .iter()
                        .map(|artifact| failure_title(&title(registry, artifact)))
                        .collect::<Vec<_>>()
                        .join(" and ")
                ),
                crate::launcher::redaction::MAX_REASON_CHARS,
            ),
        ));
    }
    Ok(())
}

/// `contentPath` for an artifact route: its ready directory joined with the
/// declared path. Nothing else is derived.
///
/// Readiness is not checked here. Catalog and runner listings preflight every
/// route through `launch_route` before anything is downloaded, and a game that
/// still needs its download must stay listed and launchable through the
/// download gate (ADR 0013). `require_ready` refuses the session start until
/// every release and runner artifact is ready, so no launch reaches this path
/// before its directory exists.
pub(crate) fn artifact_content_path(
    root: &Path,
    registry: &PluginRegistry,
    target: &crate::config::resolver::ResolvedArtifactTarget,
) -> Result<PathBuf, RpcFailure> {
    let artifact = registry
        .artifact(&target.artifact_id)
        .map_err(|_| unknown_artifact())?;
    Ok(placement::ready_path(root, artifact).join(&target.path))
}

pub(crate) fn launch_artifacts(
    root: &Path,
    registry: &PluginRegistry,
    runner_id: &str,
) -> Result<BTreeMap<String, String>, RpcFailure> {
    let artifacts = registry
        .artifacts_for_runner(runner_id)
        .map_err(|_| unknown_artifact())?;
    let owner = runner_id.split_once('/').expect("validated runner id").0;
    Ok(artifacts
        .into_iter()
        .filter(|artifact| placement::is_ready(&placement::ready_path(root, artifact)))
        .map(|artifact| {
            let (plugin, key) = artifact.id.split_once('/').expect("validated artifact id");
            (
                if plugin == owner {
                    key.to_owned()
                } else {
                    artifact.id.clone()
                },
                placement::ready_path(root, artifact).display().to_string(),
            )
        })
        .collect())
}

#[cfg(test)]
mod tests;

/// The artifacts that this game's declared releases name, in library order.
fn release_artifacts(
    snapshot: &crate::config::ConfigSnapshot,
    registry: &PluginRegistry,
    game_id: &str,
) -> IndexSet<String> {
    snapshot
        .library
        .get(game_id)
        .into_iter()
        .flat_map(|game| &game.releases)
        .filter_map(|release| release.identity.as_ref())
        .flat_map(|identity| registry.declared_hash(identity.value()))
        .flat_map(|declared| declared.release.artifacts.iter().cloned())
        .collect()
}

/// Resolve the game's default route exactly as `app.session.start` does.
pub(crate) fn game_artifacts(
    root: &Path,
    registry: &PluginRegistry,
    game_id: &str,
    runner_id: Option<&str>,
) -> Result<GameArtifacts, RpcFailure> {
    let (snapshot, _) = crate::config::settings::runner_choice_snapshot(root)
        .map_err(crate::game_routes::settings_failure)?;
    let route =
        crate::config::resolver::resolve_linux_route(root, &snapshot, registry, game_id, runner_id)
            .map_err(|error| crate::route_diagnostic_failure(&error))?;
    Ok(GameArtifacts {
        ids: route_artifact_ids(registry, &route)?,
        release: release_artifacts(&snapshot, registry, game_id)
            .into_iter()
            .collect(),
    })
}

/// Remove download does not need a route: a disabled runner must not keep
/// a person from freeing space. Without a route, only release artifacts show.
pub(crate) fn game_artifacts_for_removal(
    root: &Path,
    registry: &PluginRegistry,
    game_id: &str,
) -> Result<GameArtifacts, RpcFailure> {
    let (snapshot, _) = crate::config::settings::runner_choice_snapshot(root)
        .map_err(crate::game_routes::settings_failure)?;
    if !snapshot.library.contains_key(game_id) {
        return Err(
            crate::game_routes::unavailable(format!("game {game_id} is unavailable"))
                .with_cause(crate::FailureCause::GameNotInLibrary),
        );
    }
    let release = release_artifacts(&snapshot, registry, game_id);
    let mut ids: IndexSet<String> =
        crate::config::resolver::resolve_linux_route(root, &snapshot, registry, game_id, None)
            .ok()
            .and_then(|route| route_artifact_ids(registry, &route).ok())
            .unwrap_or_default()
            .into_iter()
            .collect();
    ids.extend(release.iter().cloned());
    Ok(GameArtifacts {
        ids: ids.into_iter().collect(),
        release: release.into_iter().collect(),
    })
}

#[cfg(test)]
mod game_tests;
#[cfg(test)]
mod pieces_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod rpc_tests;

#[cfg(test)]
mod fantasy_live_tests;
#[cfg(test)]
mod game_download_tests;
#[cfg(test)]
pub(crate) mod http_fixture;
#[cfg(test)]
mod provider_live_tests;
#[cfg(test)]
mod provider_tests;
#[cfg(test)]
mod turns_tests;
