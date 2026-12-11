pub mod change;
mod documents;
pub use change::{reconcile, CatalogChange};
use documents::Documents;

use crate::{
    config::{
        self,
        snapshot::{DEVICE_FILE_NAME, FILE_NAMES, LIBRARY_FILE_NAME},
        ConfigSnapshot,
    },
    discovery::{
        attention,
        identify::{AccountRoot, HashCache, PathRecord, ScanReport, SourceView},
        scanner::TraversalBudget,
        sources::{self, PairingError, PairingRequest},
    },
    plugin_policy,
};
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const PRIVATE_STATE_DIR: &str = "game-discovery";
const HASH_CACHE_FILE: &str = "hash-cache.json";
const OWNERSHIP_FILE: &str = "ownership.json";
const REPAIR_FILE: &str = "repair.json";

/// A game the acquire job published in korrid's cache (ADR 0016).
pub struct AcquiredGame<'a> {
    pub provider: &'a str,
    pub claim_id: &'a str,
    pub title: &'a str,
    pub system: &'a str,
    /// Discovery's identity of the published content (ADR 0030).
    pub identity: &'a crate::discovery::identify::ContentIdentity,
}

#[derive(Clone)]
pub struct DiscoveryCoordinator {
    readable_root: PathBuf,
    private_root: PathBuf,
    write_lock: Arc<Mutex<()>>,
    registry_source: plugin_policy::RegistrySource,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveryOptions {
    pub first_seen_at: String,
    pub max_diagnostics: usize,
    pub max_candidates: usize,
    pub max_entries: usize,
    pub max_directories: usize,
    pub max_depth: usize,
    pub max_sortable_entries: usize,
}
impl Default for DiscoveryOptions {
    fn default() -> Self {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self {
            first_seen_at: chrono::DateTime::from_timestamp(seconds as i64, 0)
                .expect("current time")
                .to_rfc3339(),
            max_diagnostics: 1000,
            max_candidates: 10_000,
            max_entries: 100_000,
            max_directories: 10_000,
            max_depth: 32,
            max_sortable_entries: 10_000,
        }
    }
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DiscoveryMutationReport {
    pub scan: ScanReport,
    pub scan_duration_ms: u128,
    pub added_games: usize,
    pub removed_locations: usize,
    pub storage_id: Option<String>,
    pub repaired: bool,
}
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    #[error("discovery configuration changed outside Korri; reload and try again")]
    Conflict,
    #[error("invalid discovery input: {0}")]
    Invalid(String),
    #[error("discovery storage: {0}")]
    Storage(String),
    #[error("discovery candidate: {0}")]
    Candidate(String),
    #[error(transparent)]
    Pairing(#[from] PairingError),
}

enum Mutation<'a> {
    Rescan,
    Pair(PathBuf, &'a str),
    Change(&'a str, &'a str),
    Unpair(&'a str),
}
impl DiscoveryCoordinator {
    pub fn new(readable_root: impl AsRef<Path>, private_root: impl AsRef<Path>) -> Self {
        Self::with_write_lock(readable_root, private_root, Arc::new(Mutex::new(())))
    }
    pub fn with_write_lock(
        readable_root: impl AsRef<Path>,
        private_root: impl AsRef<Path>,
        write_lock: Arc<Mutex<()>>,
    ) -> Self {
        Self {
            readable_root: readable_root.as_ref().into(),
            private_root: private_root.as_ref().into(),
            write_lock,
            registry_source: plugin_policy::RegistrySource::Installed,
        }
    }
    pub fn with_registry_source(mut self, source: plugin_policy::RegistrySource) -> Self {
        self.registry_source = source;
        self
    }
    pub fn for_tests(readable_root: impl AsRef<Path>, private_root: impl AsRef<Path>) -> Self {
        Self::for_tests_with_write_lock(readable_root, private_root, Arc::new(Mutex::new(())))
    }
    pub fn for_tests_with_write_lock(
        readable_root: impl AsRef<Path>,
        private_root: impl AsRef<Path>,
        write_lock: Arc<Mutex<()>>,
    ) -> Self {
        Self::with_write_lock(readable_root, private_root, write_lock).with_registry_source(
            plugin_policy::RegistrySource::Selected(Arc::new(
                crate::plugin_test_fixtures::claims_only_registry(),
            )),
        )
    }
    pub fn write_lock(&self) -> Arc<Mutex<()>> {
        self.write_lock.clone()
    }
    /// Read-only: callers can already hold the shared publication lock.
    pub fn source_views(&self) -> Result<Vec<SourceView>, DiscoveryError> {
        let path = self.readable_root.join(DEVICE_FILE_NAME);
        let device = match fs::read_to_string(path) {
            Ok(device) => device,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(DiscoveryError::Storage(error.to_string())),
        };
        let device = parse_mapping(&device)?;
        let storage = serde_yaml::from_value(
            device
                .get("storage")
                .cloned()
                .unwrap_or_else(|| Value::Mapping(Mapping::new())),
        )
        .map_err(|e| DiscoveryError::Candidate(e.to_string()))?;
        let sources = serde_yaml::from_value(
            device
                .get("sources")
                .cloned()
                .unwrap_or_else(|| Value::Mapping(Mapping::new())),
        )
        .map_err(|e| DiscoveryError::Candidate(e.to_string()))?;
        Ok(source_views(&ConfigSnapshot {
            storage,
            sources,
            ..ConfigSnapshot::default()
        }))
    }
    pub fn pair(
        &self,
        root: PathBuf,
        system: &str,
        options: &DiscoveryOptions,
    ) -> Result<DiscoveryMutationReport, DiscoveryError> {
        self.mutate(Mutation::Pair(root, system), options)
    }
    pub fn change(
        &self,
        source: &str,
        system: &str,
        options: &DiscoveryOptions,
    ) -> Result<DiscoveryMutationReport, DiscoveryError> {
        self.mutate(Mutation::Change(source, system), options)
    }
    pub fn unpair(
        &self,
        source: &str,
        options: &DiscoveryOptions,
    ) -> Result<DiscoveryMutationReport, DiscoveryError> {
        self.mutate(Mutation::Unpair(source), options)
    }
    pub fn rescan(
        &self,
        options: &DiscoveryOptions,
    ) -> Result<DiscoveryMutationReport, DiscoveryError> {
        self.mutate(Mutation::Rescan, options)
    }

    /// The committed documents, validated, under the publication lock.
    pub fn published(&self) -> Result<ConfigSnapshot, DiscoveryError> {
        let _guard = self
            .write_lock
            .lock()
            .expect("discovery write lock poisoned");
        Documents::read(&self.readable_root)?.validate()
    }

    fn mutate(
        &self,
        mutation: Mutation<'_>,
        options: &DiscoveryOptions,
    ) -> Result<DiscoveryMutationReport, DiscoveryError> {
        let _guard = self
            .write_lock
            .lock()
            .expect("discovery write lock poisoned");
        ensure_fixed_files(&self.readable_root)?;
        let mut private = PrivateState::read(&self.private_root)?;
        let repaired = documents::recover(&self.readable_root, &self.private_root, &mut private)?;
        let current = Documents::read(&self.readable_root)?;
        let initial = current.validate()?;
        let mut staged = initial.clone();
        let registry = self
            .registry_source
            .registry()
            .map_err(|e| DiscoveryError::Candidate(e.to_string()))?;
        let existing = source_views(&initial);
        let mut unpaired = Vec::new();
        let mut clear_source = None;
        let mut storage_id = None;
        let pairing = match mutation {
            Mutation::Pair(root, system) => Some((root, system, None)),
            Mutation::Change(source, system) => {
                let root = existing
                    .iter()
                    .find(|s| s.source_id == source)
                    .ok_or_else(|| PairingError::UnknownSource(source.into()))?
                    .root
                    .clone();
                unpaired.push(source.to_owned());
                clear_source = Some(source.to_owned());
                Some((root, system, Some(source)))
            }
            Mutation::Unpair(source) => {
                if !staged.sources.contains_key(source) {
                    return Err(PairingError::UnknownSource(source.into()).into());
                }
                unpaired.push(source.to_owned());
                clear_source = Some(source.to_owned());
                None
            }
            Mutation::Rescan => None,
        };
        if let Some((root, system, replacing)) = &pairing {
            sources::validate_pairing(
                &PairingRequest {
                    root,
                    system,
                    readable_root: &self.readable_root,
                    private_root: &self.private_root,
                    replacing: *replacing,
                },
                &existing,
                &registry,
            )?;
        }
        // A change is unpair + pair in a single publication, including private provenance.
        if !unpaired.is_empty() {
            let cleanup = reconcile(
                &ScanReport {
                    unpaired: unpaired.clone(),
                    created_storages: private.ownership.created_storages.clone(),
                    origins: private.ownership.origins.clone(),
                    paths: private.ownership.paths.clone(),
                    ..ScanReport::default()
                },
                &staged,
                &options.first_seen_at,
            );
            staged = apply_change(&staged, &cleanup)?;
            private.ownership = OwnershipJournal {
                created_storages: cleanup.created_storages,
                origins: cleanup.origins,
                paths: cleanup.paths,
            };
        }
        if let Some((root, system, _)) = pairing {
            let root = root
                .canonicalize()
                .map_err(|e| DiscoveryError::Storage(e.to_string()))?;
            // Source and storage share one id. Never overwrite an authored storage record.
            let occupied: BTreeSet<_> = staged
                .sources
                .keys()
                .chain(staged.storage.keys())
                .cloned()
                .collect();
            let id = change::unique_id(system, |id| occupied.contains(id));
            staged.storage.insert(
                id.clone(),
                config::StoragePayload {
                    root: config::NonEmptyString(root.display().to_string()),
                    path: None,
                },
            );
            staged.sources.insert(
                id.clone(),
                config::SourcePayload {
                    title: None,
                    kind: vec![config::NonEmptyString("files".into())],
                    storage: config::NonEmptyString(id.clone()),
                    system: config::NonEmptyString(system.into()),
                },
            );
            private.ownership.created_storages.insert(id.clone());
            storage_id = Some(id);
        }
        let accounts: Vec<AccountRoot> = sources::account_roots(&self.readable_root)
            .map_err(|e| DiscoveryError::Storage(e.to_string()))?;
        let excluded = sources::excluded_roots(&self.readable_root, &self.private_root);
        let mut cache: HashCache = read_json(&state_file(&self.private_root, HASH_CACHE_FILE))?;
        let mut decisions = attention::load(&self.private_root)
            .map_err(|e| DiscoveryError::Storage(e.to_string()))?;
        // Old assignments must not influence the new pairing before they are removed on success.
        if let Some(source) = &clear_source {
            decisions.clear_source(source);
        }
        decisions.retain_pairings(&sources::pairings(&source_views(&staged), &accounts));
        let started = Instant::now();
        let mut scan = crate::discovery::scanner::scan(
            &source_views(&staged),
            &accounts,
            &excluded,
            &registry,
            &decisions,
            &mut cache,
            &TraversalBudget {
                max_entries: options.max_entries,
                max_directories: options.max_directories,
                max_depth: options.max_depth,
                max_sortable_entries: options.max_sortable_entries,
            },
        );
        scan.providers = crate::discovery::provider::scan(
            &accounts,
            &registry,
            private.ownership.origins.values().flatten(),
            &mut scan.diagnostics,
        );
        // ADR 0054: apps on the Android device. A failed scan adds nothing,
        // which keeps prior locations as a failed Steam scan does.
        scan.providers
            .extend(crate::discovery::provider::scan_installed_apps(
                &registry,
                &mut scan.diagnostics,
            ));
        scan.accounts = accounts;
        scan.declared_games = registry.declared_games().clone();
        scan.created_storages = private.ownership.created_storages.clone();
        scan.origins = private.ownership.origins.clone();
        scan.paths = private.ownership.paths.clone();
        // Cleanup has already run against the old source records, not the new pairing.
        let change = reconcile(&scan, &staged, &options.first_seen_at);
        let final_snapshot = apply_change(&staged, &change)?;
        let candidate = current.with_snapshot(&initial, &final_snapshot)?;
        private.next_ownership = Some(OwnershipJournal {
            created_storages: change.created_storages,
            origins: change.origins,
            paths: change.paths,
        });
        current.commit(
            candidate,
            &self.readable_root,
            &self.private_root,
            &mut private,
        )?;
        attention::atomic_save_json(&self.private_root, HASH_CACHE_FILE, &cache)
            .map_err(|e| DiscoveryError::Storage(e.to_string()))?;
        let mut decisions = attention::load(&self.private_root)
            .map_err(|e| DiscoveryError::Storage(e.to_string()))?;
        if let Some(source) = clear_source {
            decisions.clear_source(&source);
        }
        decisions.retain_pairings(&sources::pairings(
            &source_views(&final_snapshot),
            &scan.accounts,
        ));
        attention::save(&self.private_root, &decisions)
            .map_err(|e| DiscoveryError::Storage(e.to_string()))?;
        scan.unpaired = unpaired;
        Ok(DiscoveryMutationReport {
            scan,
            scan_duration_ms: started.elapsed().as_millis(),
            added_games: final_snapshot
                .library
                .keys()
                .filter(|id| !initial.library.contains_key(*id))
                .count(),
            removed_locations: initial
                .locations
                .values()
                .map(Vec::len)
                .sum::<usize>()
                .saturating_sub(final_snapshot.locations.values().map(Vec::len).sum()),
            storage_id,
            repaired,
        })
    }

    /// ADR 0016: record a game the acquire job published in korrid's cache.
    /// Written once, under the publication lock: the game (claim title), its
    /// release (discovery's `hash`, `parts` or `chd` identity, the claim's
    /// system) and the provider link
    /// `{ provider, ref: claim id }`. No location is saved. Identical bytes
    /// already in the library join that game and the link moves to it;
    /// otherwise an existing link keeps its game. Returns the game id.
    pub fn record_acquired(&self, acquired: &AcquiredGame<'_>) -> Result<String, DiscoveryError> {
        self.record_content(
            acquired.title,
            acquired.system,
            acquired.identity,
            Some((acquired.provider, acquired.claim_id)),
        )
    }
    /// ADR 0040 uses the same ADR 0013 game/release records, without inventing
    /// a provider or saved location for a peer's release.
    pub(crate) fn record_copied_release(
        &self,
        title: &str,
        system: &str,
        identity: &crate::discovery::identify::ContentIdentity,
    ) -> Result<String, DiscoveryError> {
        self.record_content(title, system, identity, None)
    }
    fn record_content(
        &self,
        title: &str,
        system: &str,
        identity: &crate::discovery::identify::ContentIdentity,
        provider: Option<(&str, &str)>,
    ) -> Result<String, DiscoveryError> {
        use crate::config::{
            library::{
                LibraryItemPayload, LibraryReleasePayload, ProviderLinkPayload, ProviderLinkRef,
                ProviderLinkRefKind,
            },
            InheritableLayer, NonEmptyString,
        };
        let _guard = self
            .write_lock
            .lock()
            .expect("discovery write lock poisoned");
        ensure_fixed_files(&self.readable_root)?;
        let mut private = PrivateState::read(&self.private_root)?;
        documents::recover(&self.readable_root, &self.private_root, &mut private)?;
        let current = Documents::read(&self.readable_root)?;
        let before = current.validate()?;
        let mut after = before.clone();
        let key = identity.value().to_owned();
        let link_id = provider.map(|(provider, claim)| format!("{provider}/{claim}"));
        let holds = |game: &LibraryItemPayload| {
            game.releases
                .iter()
                .any(|release| release.identity.as_ref().is_some_and(|i| i.value() == key))
        };
        // The game that already holds these bytes wins, so the link never
        // names a game without the release; then the link's own game.
        let game_id = after
            .library
            .iter()
            .find(|(_, game)| holds(game))
            .map(|(id, _)| id.clone())
            .or_else(|| {
                after
                    .provider_links
                    .get(link_id.as_ref()?)
                    .map(|link| link.playable.0.clone())
                    .filter(|id| after.library.contains_key(id))
            })
            .unwrap_or_else(|| {
                let id =
                    change::unique_id(&change::slug(title), |id| after.library.contains_key(id));
                after.library.insert(
                    id.clone(),
                    LibraryItemPayload {
                        place: Default::default(),
                        profiles: Default::default(),
                        profile: None,
                        title: Some(title.to_owned()),
                        version_of: None,
                        relation: None,
                        contains: None,
                        display: None,
                        metadata: None,
                        external_ids: None,
                        releases: Vec::new(),
                    },
                );
                id
            });
        if !after.library.values().any(holds) {
            let game = after.library.get_mut(&game_id).expect("target game");
            let id = change::unique_id(system, |id| {
                game.releases.iter().any(|release| release.id.0 == id)
            });
            game.releases.push(LibraryReleasePayload {
                id: NonEmptyString(id),
                system: Some(NonEmptyString(system.to_owned())),
                identity: Some(change::library_identity(identity)),
                display: None,
                program: None,
                paths: None,
                no_saves: false,
                rejected_locations: None,
                inheritable: InheritableLayer::default(),
            });
        }
        if let Some((provider, claim_id)) = provider {
            after.provider_links.insert(
                link_id.expect("provider link id"),
                ProviderLinkPayload {
                    provider: NonEmptyString(provider.to_owned()),
                    playable: NonEmptyString(game_id.clone()),
                    release: None,
                    refs: vec![ProviderLinkRef {
                        kind: ProviderLinkRefKind::ProviderItemId,
                        value: NonEmptyString(claim_id.to_owned()),
                        scope: None,
                        target_part: None,
                    }],
                },
            );
        }
        if after != before {
            current.commit(
                current.with_snapshot(&before, &after)?,
                &self.readable_root,
                &self.private_root,
                &mut private,
            )?;
        }
        Ok(game_id)
    }

    /// One-off migration title carry-over uses the same conflict gate and ownership journal.
    pub(crate) fn carry_titles(
        &self,
        titles: &BTreeMap<String, String>,
    ) -> Result<(), DiscoveryError> {
        let _guard = self
            .write_lock
            .lock()
            .expect("discovery write lock poisoned");
        let mut private = PrivateState::read(&self.private_root)?;
        documents::recover(&self.readable_root, &self.private_root, &mut private)?;
        let current = Documents::read(&self.readable_root)?;
        let before = current.validate()?;
        let mut after = before.clone();
        for (id, title) in titles {
            let game = after
                .library
                .get_mut(id)
                .ok_or_else(|| DiscoveryError::Candidate("migration game is unavailable".into()))?;
            game.title = Some(title.clone());
        }
        current.commit(
            current.with_snapshot(&before, &after)?,
            &self.readable_root,
            &self.private_root,
            &mut private,
        )
    }

    /// Publish a completed scan. The coordinator and offline tools share this path.
    pub fn run(
        &self,
        report: &ScanReport,
        options: &DiscoveryOptions,
    ) -> Result<DiscoveryMutationReport, DiscoveryError> {
        let _guard = self
            .write_lock
            .lock()
            .expect("discovery write lock poisoned");
        ensure_fixed_files(&self.readable_root)?;
        let mut private = PrivateState::read(&self.private_root)?;
        let repaired = documents::recover(&self.readable_root, &self.private_root, &mut private)?;
        let current = Documents::read(&self.readable_root)?;
        let snapshot = current.validate()?;
        let mut report = report.clone();
        report
            .created_storages
            .extend(private.ownership.created_storages.iter().cloned());
        report.origins = private.ownership.origins.clone();
        report.paths = private.ownership.paths.clone();
        let change = reconcile(&report, &snapshot, &options.first_seen_at);
        let candidate = current.with_snapshot(&snapshot, &apply_change(&snapshot, &change)?)?;
        private.next_ownership = Some(OwnershipJournal {
            created_storages: change.created_storages,
            origins: change.origins,
            paths: change.paths,
        });
        current.commit(
            candidate,
            &self.readable_root,
            &self.private_root,
            &mut private,
        )?;
        Ok(DiscoveryMutationReport {
            scan: report,
            added_games: change.added_games,
            repaired,
            ..DiscoveryMutationReport::default()
        })
    }
}

pub(crate) fn source_views(snapshot: &ConfigSnapshot) -> Vec<SourceView> {
    snapshot
        .sources
        .iter()
        .filter_map(|(id, source)| {
            snapshot.storage.get(&source.storage.0).map(|storage| {
                let root = PathBuf::from(&storage.root.0);
                let canonical_root = root.canonicalize().ok();
                SourceView {
                    source_id: id.clone(),
                    storage_id: source.storage.0.clone(),
                    title: source.title.clone(),
                    system: source.system.0.clone(),
                    root,
                    canonical_root,
                    scans_files: source.kind.iter().any(|k| k.0 == "files"),
                }
            })
        })
        .collect()
}
pub(crate) fn apply_change(
    current: &ConfigSnapshot,
    change: &CatalogChange,
) -> Result<ConfigSnapshot, DiscoveryError> {
    let device = change.device_yaml.clone().unwrap_or_else(|| {
        serde_yaml::to_string(&change::device_value(current)).expect("device serializes")
    });
    let library = change.library_yaml.clone().unwrap_or_else(|| {
        serde_yaml::to_string(&BTreeMap::from([("library", &current.library)]))
            .expect("library serializes")
    });
    config::decode_config_documents(&device, &library)
        .map_err(|e| DiscoveryError::Candidate(e.to_string()))
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
struct OwnershipJournal {
    #[serde(default)]
    created_storages: BTreeSet<String>,
    #[serde(default)]
    origins: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    paths: BTreeMap<String, PathRecord>,
}
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
struct RepairJournal {
    #[serde(default)]
    pending_write: Option<documents::PendingWrite>,
}
#[derive(Default)]
struct PrivateState {
    ownership: OwnershipJournal,
    repair: RepairJournal,
    next_ownership: Option<OwnershipJournal>,
}
impl PrivateState {
    fn read(root: &Path) -> Result<Self, DiscoveryError> {
        Ok(Self {
            ownership: read_json(&state_file(root, OWNERSHIP_FILE))?,
            repair: read_json(&state_file(root, REPAIR_FILE))?,
            next_ownership: None,
        })
    }
    fn write(&self, root: &Path) -> Result<(), DiscoveryError> {
        write_json_atomically(&state_file(root, OWNERSHIP_FILE), &self.ownership)?;
        write_json_atomically(&state_file(root, REPAIR_FILE), &self.repair)
    }
}
/// Discovery's ownership record of one release key: the ids of the
/// discovery providers whose scans published its location and still own
/// it. Empty when none does, as for a location a person wrote.
pub(crate) fn location_origins(
    private_root: &Path,
    key: &str,
) -> Result<BTreeSet<String>, DiscoveryError> {
    let mut ownership: OwnershipJournal = read_json(&state_file(private_root, OWNERSHIP_FILE))?;
    Ok(ownership.origins.remove(key).unwrap_or_default())
}

/// Tests record what a scan would own, without a scan.
#[cfg(test)]
pub(crate) fn record_location_origin_for_tests(private_root: &Path, key: &str, provider: &str) {
    let path = state_file(private_root, OWNERSHIP_FILE);
    let mut ownership: OwnershipJournal = read_json(&path).unwrap();
    ownership
        .origins
        .entry(key.to_owned())
        .or_default()
        .insert(provider.to_owned());
    write_json_atomically(&path, &ownership).unwrap();
}

pub(crate) fn reject_pending_publication(private_root: &Path) -> Result<(), DiscoveryError> {
    if PrivateState::read(private_root)?
        .repair
        .pending_write
        .is_some()
    {
        Err(DiscoveryError::Conflict)
    } else {
        Ok(())
    }
}

/// A local catalog game with a release identity that can own artwork.
/// The four identity fields retain ADR 0032's folder-game rules.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ArtworkGame {
    pub playable_id: String,
    pub title: String,
    pub release_id: String,
    pub release_fingerprint: String,
    pub rom_identity: String,
    /// The system of the release that owns the art, when it names one.
    pub system: Option<String>,
    /// The game's stored public ids (ADR 0090). Not in the fingerprint: an
    /// art plugin writes them, and that must not hide the art it stored.
    pub external_ids: config::library::ExternalIds,
}

impl ArtworkGame {
    /// The same record as `other`, whatever public ids either one holds.
    pub(crate) fn same_record(&self, other: &Self) -> bool {
        self.playable_id == other.playable_id
            && self.title == other.title
            && self.release_id == other.release_id
            && self.release_fingerprint == other.release_fingerprint
            && self.rom_identity == other.rom_identity
            && self.system == other.system
    }
}
pub(crate) fn artwork_games(
    readable_root: &Path,
    private_root: &Path,
    registry: &crate::plugin::PluginRegistry,
) -> Result<Vec<ArtworkGame>, DiscoveryError> {
    let snapshot = Documents::read(readable_root)?.validate()?;
    let private = PrivateState::read(private_root)?;
    Ok(snapshot
        .library
        .iter()
        .filter_map(|(id, game)| {
            // Keep source-backed releases ahead of library-only identities,
            // in the existing oldest-first library order (ADR 0032).
            let key = game
                .releases
                .iter()
                .find_map(|release| {
                    let key = release.identity.as_ref()?.value();
                    let located = snapshot.locations.get(key).is_some_and(|locations| {
                        locations.iter().any(|location| {
                            !matches!(location,
                            config::Location::File { discovery: Some(meta), .. }
                            | config::Location::FileSet { discovery: Some(meta), .. }
                            if meta.missing_since.is_some())
                        })
                    });
                    let declared = registry.declared_hash(key).iter().any(|declared| {
                        matches!(
                            declared.release.file,
                            Some(
                                crate::plugin::DeclaredReleaseFile::Artifact(_)
                                    | crate::plugin::DeclaredReleaseFile::Package(_)
                            )
                        )
                    });
                    (located
                        || declared
                        || crate::acquisition::acquired_game_content(
                            readable_root,
                            registry,
                            &snapshot,
                            id,
                            key,
                        )
                        .is_some())
                    .then_some(key)
                })
                .or_else(|| {
                    // A library lobby can have art before its content arrives.
                    // Replacement can erase an old folder location, so retain
                    // its existing journal provenance instead of treating that
                    // historical release as an uninstalled lobby release.
                    game.releases.iter().find_map(|release| {
                        let identity = release.identity.as_ref()?;
                        let key = identity.value();
                        let folder_origin =
                            !matches!(identity, config::library::LibraryIdentity::Provider { .. })
                                && private.ownership.origins.contains_key(key);
                        let folder_location =
                            snapshot.locations.get(key).is_some_and(|locations| {
                                locations.iter().any(|location| {
                                    matches!(
                                        location,
                                        config::Location::File {
                                            discovery: Some(_),
                                            ..
                                        } | config::Location::FileSet {
                                            discovery: Some(_),
                                            ..
                                        }
                                    )
                                })
                            });
                        // The first pass found no non-missing location. Any
                        // folder release left here is absent or only missing.
                        (!folder_origin && !folder_location).then_some(key)
                    })
                })?;
            let system = game
                .releases
                .iter()
                .find(|release| {
                    release.identity.as_ref().map(|identity| identity.value()) == Some(key)
                })
                .and_then(|release| release.system.as_ref())
                .map(|system| system.0.clone());
            let mut record = serde_yaml::to_value(game).ok()?.as_mapping()?.clone();
            record.remove(Value::String("externalIds".into()));
            Some(ArtworkGame {
                playable_id: id.clone(),
                title: game.title.clone().unwrap_or_default(),
                release_id: key.into(),
                release_fingerprint: fingerprint_mapping(&record),
                rom_identity: key.into(),
                system,
                external_ids: game.external_ids.clone().unwrap_or_default(),
            })
        })
        .collect())
}
pub(crate) fn current_artwork_game(
    readable_root: &Path,
    private_root: &Path,
    registry: &crate::plugin::PluginRegistry,
    expected: &ArtworkGame,
) -> Result<Option<ArtworkGame>, DiscoveryError> {
    Ok(artwork_games(readable_root, private_root, registry)?
        .into_iter()
        .find(|game| game.same_record(expected)))
}

/// Merge an art plugin's matched public ids into the game's record
/// (ADR 0090), per authority. The caller holds the discovery write lock.
/// `Ok(false)`: the game is no longer `expected`, and nothing was written.
pub(crate) fn merge_game_external_ids(
    readable_root: &Path,
    private_root: &Path,
    registry: &crate::plugin::PluginRegistry,
    expected: &ArtworkGame,
    ids: &config::library::ExternalIds,
) -> Result<bool, DiscoveryError> {
    if current_artwork_game(readable_root, private_root, registry, expected)?.is_none() {
        return Ok(false);
    }
    let mut private = PrivateState::read(private_root)?;
    documents::recover(readable_root, private_root, &mut private)?;
    let current = Documents::read(readable_root)?;
    let before = current.validate()?;
    let mut after = before.clone();
    let Some(game) = after.library.get_mut(&expected.playable_id) else {
        return Ok(false);
    };
    let mut merged = game.external_ids.clone().unwrap_or_default();
    if !config::library::merge_external_ids(&mut merged, ids) {
        return Ok(true);
    }
    config::library::validate_external_ids(&merged)
        .map_err(|reason| DiscoveryError::Invalid(reason.into()))?;
    game.external_ids = Some(merged);
    current.commit(
        current.with_snapshot(&before, &after)?,
        readable_root,
        private_root,
        &mut private,
    )?;
    Ok(true)
}
#[cfg(test)]
mod tests;
fn ensure_fixed_files(root: &Path) -> Result<(), DiscoveryError> {
    fs::create_dir_all(root.join("catalog"))
        .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
    for name in FILE_NAMES {
        let path = root.join(name);
        if !path.exists() {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut file) => file
                    .write_all(b"{}\n")
                    .map_err(|error| DiscoveryError::Storage(error.to_string()))?,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(DiscoveryError::Storage(error.to_string())),
            }
        }
    }
    Ok(())
}

fn parse_mapping(content: &str) -> Result<Mapping, DiscoveryError> {
    match serde_yaml::from_str::<Value>(content)
        .map_err(|error| DiscoveryError::Candidate(error.to_string()))?
    {
        Value::Null => Ok(Mapping::new()),
        Value::Mapping(mapping) => Ok(mapping),
        _ => Err(DiscoveryError::Invalid(
            "YAML document must contain a record".into(),
        )),
    }
}

fn serialize_mapping(document: Mapping) -> Result<String, DiscoveryError> {
    serde_yaml::to_string(&Value::Mapping(document))
        .map_err(|error| DiscoveryError::Candidate(error.to_string()))
}

fn read_fixed(root: &Path, name: &str) -> Result<String, DiscoveryError> {
    fs::read_to_string(root.join(name)).map_err(|error| DiscoveryError::Storage(error.to_string()))
}

fn write_atomically(
    path: &Path,
    content: &[u8],
    expected_revision: &str,
) -> Result<(), DiscoveryError> {
    let parent = path
        .parent()
        .ok_or_else(|| DiscoveryError::Storage("config file has no parent".into()))?;
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("config"),
        hex::encode(rand::random::<[u8; 8]>())
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        file.write_all(content)
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        file.sync_all()
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        let current =
            fs::read_to_string(path).map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        if revision(&current) != expected_revision {
            return Err(DiscoveryError::Conflict);
        }
        fs::rename(&temporary, path).map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        crate::file_changes::committed(path);
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn revision(content: &str) -> String {
    hex::encode(Sha256::digest(content.as_bytes()))
}

fn state_dir(root: &Path) -> PathBuf {
    root.join(PRIVATE_STATE_DIR)
}

/// Records storage that a one-off migration created as discovery-owned, so a
/// later unpair removes it like storage created by `pair` (contract
/// section 4). Existing ownership entries are kept.
pub fn record_created_storages(
    private_root: &Path,
    storage_ids: impl IntoIterator<Item = String>,
) -> Result<(), DiscoveryError> {
    let path = state_file(private_root, OWNERSHIP_FILE);
    let mut ownership: OwnershipJournal = read_json(&path)?;
    ownership.created_storages.extend(storage_ids);
    write_json_atomically(&path, &ownership)
}

fn state_file(root: &Path, name: &str) -> PathBuf {
    state_dir(root).join(name)
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T, DiscoveryError> {
    if !path.exists() {
        return Ok(T::default());
    }
    let content =
        fs::read_to_string(path).map_err(|error| DiscoveryError::Storage(error.to_string()))?;
    serde_json::from_str(&content).map_err(|error| DiscoveryError::Candidate(error.to_string()))
}

fn write_json_atomically<T: Serialize>(path: &Path, value: &T) -> Result<(), DiscoveryError> {
    let parent = path
        .parent()
        .ok_or_else(|| DiscoveryError::Storage("private state file has no parent".into()))?;
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)
        .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
    let content =
        serde_json::to_vec(value).map_err(|error| DiscoveryError::Candidate(error.to_string()))?;
    if fs::read(path).ok().as_deref() == Some(content.as_slice()) {
        return Ok(());
    }
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("state"),
        hex::encode(rand::random::<[u8; 8]>())
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        file.write_all(&content)
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        file.sync_all()
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        fs::rename(&temporary, path).map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        crate::file_changes::committed(path);
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| DiscoveryError::Storage(error.to_string()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn fingerprint_mapping(mapping: &Mapping) -> String {
    let bytes = serde_yaml::to_string(&Value::Mapping(mapping.clone())).unwrap_or_default();
    format!("sha256:{}", hex::encode(Sha256::digest(bytes.as_bytes())))
}
