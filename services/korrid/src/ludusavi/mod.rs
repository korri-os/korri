//! The Ludusavi manifest route of ADR 0101: which save and config locations
//! the manifest names for a game.
//!
//! korrid downloads the manifest itself, on the device, into its cache root
//! (`<storage root>/cache/.ludusavi/`). The manifest is built from
//! PCGamingWiki (CC BY-NC-SA), so no image and no repository carries a copy.
//!
//! - [`fetch`] checks for a new copy with the manifest's `ETag`
//!   (`If-None-Match`, as the manifest's README asks) and publishes it
//!   atomically. A failed check keeps the last good copy. Discovery starts
//!   it in the background ([`ManifestStore::start_refresh`]) and never
//!   waits for it.
//! - [`index`] keeps a small in-memory index of byte offsets into that
//!   copy, by Steam app id and by title, and parses one game's entry only
//!   when it is asked for.
//! - [`install`] confirms the game's Steam install from discovery's own
//!   evidence and rules: its ownership journal and the Steam plugin's
//!   discovery, run again over the appmanifests in the person's folders.
//! - [`resolve`] turns the manifest's placeholders into paths in that
//!   install and its Proton prefix, and says which placeholders it cannot
//!   resolve, and why.
//!
//! This is a read. It writes no library field and keeps no correction
//! (ADRs 0100 and 0101 leave both open).
mod fetch;
mod index;
mod install;
mod resolve;

use std::{
    fs::File,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};

use crate::{config::library::LibraryIdentity, RpcFailure};

pub use fetch::{Checked, FetchError};
pub use index::{BuildError, Index};
pub use resolve::{Os, SteamGame};

/// Where the manifest's README says to download the primary manifest.
pub const MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/data/data/manifest.yaml";

/// korrid checks the manifest again once its copy is this old. The check is
/// conditional, so a current copy costs one `304 Not Modified`.
pub const CHECK_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// The folder under `<storage root>/cache`. A plugin's cache folder is its
/// short name, which starts with a letter or a digit (ADR 0012), and an
/// install's is a hex key (ADR 0092), so a name with a leading dot meets
/// neither.
const FOLDER: &str = ".ludusavi";

/// The URL the production daemon checks. Unset, korrid never fetches: tests
/// and tools that build korrid's state reach no outside service.
static REFRESH_URL: OnceLock<String> = OnceLock::new();

/// The daemon's switch for the refresh. `false` keeps a daemon offline by
/// construction: the real-daemon checks set it. Unset or `true`, the daemon
/// keeps the manifest current.
pub const REFRESH_ENV: &str = "KORRID_LUDUSAVI_REFRESH";

/// The daemon calls this once at start, before it builds its library
/// (`main.rs`), with `std::env::var(REFRESH_ENV)`.
pub fn configure_refresh(value: Result<String, std::env::VarError>) -> Result<(), String> {
    if refresh_enabled(value)? {
        let _ = REFRESH_URL.set(MANIFEST_URL.to_owned());
    }
    Ok(())
}

/// Only an unset switch takes the default. Any other value but `true` or
/// `false`, including one that is not UTF-8, is refused.
fn refresh_enabled(value: Result<String, std::env::VarError>) -> Result<bool, String> {
    match value {
        Err(std::env::VarError::NotPresent) => Ok(true),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!(
            "{REFRESH_ENV} is not UTF-8; set it to true or false"
        )),
        Ok(value) => match value.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(format!("{REFRESH_ENV} must be true or false")),
        },
    }
}

/// The `app.ludusavi.locations` response on this device.
pub(crate) async fn respond(
    state: &crate::AppState,
    request: LudusaviLocationsRequest,
) -> crate::RpcResponse {
    let result = match (&state.mode, state.local_library()) {
        (crate::ServerMode::Host(host), Some(library)) => {
            host.ludusavi_locations(library.discovery.ludusavi().clone(), request.game_id)
                .await
        }
        (crate::ServerMode::Host(_), None) => {
            Err(crate::library_unavailable("the Ludusavi manifest"))
        }
        _ => Err(crate::installed_routes_unsupported()),
    };
    crate::RpcResponse::LudusaviLocations(match result {
        Ok(value) => LudusaviLocationsOutcome::Ok(value),
        Err(error) => LudusaviLocationsOutcome::Err(error),
    })
}

/// `app.ludusavi.locations`: the manifest's locations for one library game.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LudusaviLocationsRequest {
    pub game_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum LudusaviLocationsOutcome {
    Ok(LudusaviLocations),
    Err(RpcFailure),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LudusaviLocations {
    pub game_id: String,
    /// The manifest's entry for the game. Absent when the manifest names no
    /// game for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<LudusaviEntry>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LudusaviEntry {
    /// The manifest's title of the entry.
    pub title: String,
    pub matched_by: LudusaviMatch,
    /// The manifest's `cloud` flags, by store, as written.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub cloud: std::collections::BTreeMap<String, bool>,
    pub locations: Vec<LudusaviLocation>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "_tag", rename_all = "camelCase")]
pub enum LudusaviMatch {
    /// The game's `@<namespace>:steam/<id>` provider identity, against the
    /// manifest's `steam.id`.
    #[serde(rename_all = "camelCase")]
    SteamApp { app_id: u32 },
    /// The same id against one of the manifest's `id.steamExtra`.
    #[serde(rename_all = "camelCase")]
    SteamExtra { app_id: u32 },
    /// The library title against a manifest title, letters and digits only,
    /// case-folded.
    Title,
}

/// One `files` or `registry` key of the entry, with what korrid makes of it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LudusaviLocation {
    pub kind: LudusaviLocationKind,
    /// The key as the manifest writes it, placeholders included.
    pub entry: String,
    /// `save`, `config` or any other tag, as written.
    pub tags: Vec<String>,
    /// The manifest's `when` constraints, as written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<LudusaviConstraint>,
    pub resolved: Vec<LudusaviResolution>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LudusaviLocationKind {
    File,
    Registry,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LudusaviConstraint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
}

/// A location on one OS. `windows` is the game under Proton, in its
/// prefix; `linux` is a native Linux game. `applies` is false when the
/// location's `when` names another store than this game's, or another OS
/// than this resolution's: the manifest may know the location only from
/// another store's copy. `applies` describes this candidate OS, not the OS
/// the game launches as here, so it does not choose where to write.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "_tag", rename_all = "camelCase")]
pub enum LudusaviResolution {
    /// A path, still a glob when the manifest's key is one.
    #[serde(rename_all = "camelCase")]
    Path { os: Os, applies: bool, path: String },
    /// A Wine registry file and the key's section in it.
    #[serde(rename_all = "camelCase")]
    Registry {
        os: Os,
        applies: bool,
        file: String,
        key: String,
    },
    /// korrid cannot resolve these placeholders here. `path` has every
    /// other placeholder resolved and these as the manifest writes them.
    /// Without a confirmed install nothing is resolved: `path` is the
    /// manifest's key as written.
    #[serde(rename_all = "camelCase")]
    Unresolved {
        os: Os,
        applies: bool,
        path: String,
        placeholders: Vec<LudusaviUnresolved>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LudusaviUnresolved {
    /// The placeholder with its brackets, as in the manifest. A registry
    /// key korrid cannot place, or a path with no placeholder of a game
    /// with no confirmed install, is named whole.
    pub placeholder: String,
    pub reason: String,
}

/// korrid's copy of the manifest, its refresh and its index. Clones share
/// the index and the refresh: at most one check runs at a time.
#[derive(Clone)]
pub struct ManifestStore {
    folder: PathBuf,
    refresh_url: Option<String>,
    deadline: Duration,
    index: Arc<Mutex<Option<Arc<Index>>>>,
    refreshing: Arc<AtomicBool>,
}

/// The claim of the one running check. It is dropped when the check ends
/// or reaches its deadline, even when an abandoned worker still waits in a
/// call korrid cannot cancel; then the next check may start.
struct Refreshing(Arc<AtomicBool>);

impl Refreshing {
    fn claim(flag: &Arc<AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag.clone()))
    }
}

impl Drop for Refreshing {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl ManifestStore {
    /// The store in this storage root's cache, refreshed only when the
    /// daemon enabled it.
    pub fn for_storage_root(root: &Path) -> Self {
        Self::at(root.join("cache").join(FOLDER), REFRESH_URL.get().cloned())
    }

    /// A store in `folder` that checks `url`, for tests and probes.
    pub fn at(folder: PathBuf, url: Option<String>) -> Self {
        Self {
            folder,
            refresh_url: url,
            deadline: fetch::DEADLINE,
            index: Arc::default(),
            refreshing: Arc::default(),
        }
    }

    /// The same store with another deadline for one check.
    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.folder.join(fetch::MANIFEST_FILE)
    }

    /// Check for a new manifest when the copy is missing or `CHECK_AFTER`
    /// old, and wait for the check, at most until its deadline unless it
    /// started to publish before it. `Ok(None)`: no check was due, another
    /// check is running, or this store never fetches. It blocks the
    /// caller's thread.
    pub fn refresh_if_due(&self, now: SystemTime) -> Result<Option<Checked>, FetchError> {
        let Some(url) = &self.refresh_url else {
            return Ok(None);
        };
        if !fetch::due(&self.folder, now, CHECK_AFTER) {
            return Ok(None);
        }
        let Some(_running) = Refreshing::claim(&self.refreshing) else {
            return Ok(None);
        };
        fetch::check(&self.folder, url, now, self.deadline).map(Some)
    }

    /// Start a check in the background when one is due and none is
    /// running, and return at once. True when a check started. A failed
    /// check is logged and keeps the last good copy; the next discovery
    /// pass tries again.
    pub fn start_refresh(&self, now: SystemTime) -> bool {
        let Some(url) = self.refresh_url.clone() else {
            return false;
        };
        if !fetch::due(&self.folder, now, CHECK_AFTER) {
            return false;
        }
        let Some(running) = Refreshing::claim(&self.refreshing) else {
            return false;
        };
        let (folder, deadline) = (self.folder.clone(), self.deadline);
        let started = std::thread::Builder::new()
            .name("korrid-ludusavi".into())
            .spawn(move || {
                let _running = running;
                match fetch::check(&folder, &url, now, deadline) {
                    Ok(Checked::Updated) => {
                        eprintln!("korrid ludusavi: a new copy of the manifest is in place")
                    }
                    Ok(Checked::Current) => {}
                    Err(error) => {
                        eprintln!("korrid ludusavi: the manifest was not refreshed: {error}")
                    }
                }
            });
        // A thread that did not start dropped its claim with its closure.
        if let Err(error) = &started {
            eprintln!("korrid ludusavi: the manifest check could not start: {error}");
        }
        started.is_ok()
    }

    /// True while a check runs.
    pub fn refreshing(&self) -> bool {
        self.refreshing.load(Ordering::Acquire)
    }

    /// The index of the current copy. It is built on the first read after
    /// each new copy, and kept with the copy's open file, so a refresh that
    /// replaces the file never moves the offsets under a reader.
    pub fn index(&self) -> Result<Arc<Index>, RpcFailure> {
        let file = match File::open(self.manifest_path()) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(manifest_unavailable());
            }
            Err(_) => return Err(manifest_unreadable()),
        };
        let metadata = file.metadata().map_err(|_| manifest_unreadable())?;
        let identity = (metadata.dev(), metadata.ino());
        let mut cached = self.index.lock().expect("ludusavi index poisoned");
        if let Some(index) = cached.as_ref().filter(|index| index.identity() == identity) {
            return Ok(index.clone());
        }
        // Drop the old index before the new one is built.
        *cached = None;
        let index = Arc::new(Index::build(file).map_err(|_| manifest_unreadable())?);
        *cached = Some(index.clone());
        Ok(index)
    }
}

/// The manifest's locations for `game_id` in this library snapshot. Paths
/// resolve only in the game's Steam install that discovery found in the
/// person's Steam folders under `account_root`: discovery's ownership
/// journal in `private_root` and the discovery rules of the plugins in
/// `registry` confirm it ([`install`]). Without one, every location is
/// unresolved, with the reason.
pub fn locations(
    index: &Index,
    library: &crate::config::ConfigSnapshot,
    registry: &crate::plugin::PluginRegistry,
    private_root: &Path,
    account_root: &Path,
    game_id: &str,
) -> Result<LudusaviLocations, RpcFailure> {
    let item = library.library.get(game_id).ok_or_else(|| {
        RpcFailure::new(
            "GameNotFound",
            "This game is not in the library. Check the game ID with `korri library games list`.",
        )
    })?;
    let steam = item
        .releases
        .iter()
        .find_map(|release| match release.identity.as_ref()? {
            LibraryIdentity::Provider { value } => {
                let (plugin, _) = value.split_once('/')?;
                Some((value.as_str(), plugin, steam_app_id(value)?))
            }
            _ => None,
        });
    let app_id = steam.map(|(_, _, app_id)| app_id);
    let found = match app_id {
        Some(app_id) => index
            .by_steam_app(app_id)
            .map_err(|_| manifest_unreadable())?,
        None => None,
    };
    let found = match found {
        Some(found) => Some(found),
        None => match item.title.as_deref() {
            Some(title) => index.by_title(title).map_err(|_| manifest_unreadable())?,
            None => None,
        },
    };
    let entry = found.map(|found| {
        let steam = steam.map(|(identity, plugin, app_id)| SteamGame {
            app_id,
            install: crate::discovery::reconcile::location_origins(private_root, identity)
                .map_err(|error| format!("korrid cannot read what discovery found: {error}"))
                .and_then(|origins| {
                    let discovered = install::Discovered {
                        library,
                        origins: &origins,
                        registry,
                    };
                    install::find(&discovered, account_root, identity, plugin, app_id)
                }),
        });
        resolve::entry(found, steam.as_ref())
    });
    Ok(LudusaviLocations {
        game_id: game_id.to_owned(),
        entry,
    })
}

/// ADR 0102: what an engine adapter may know of a game on this device: its
/// install folder, which discovery confirms ([`install`]), and the
/// manifest's file locations that apply to it, resolved in that install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLocations {
    /// `<base>`: `<Steam root>/steamapps/common/<installdir>`.
    pub install: PathBuf,
    /// Each applying file location's resolved path (still a glob when the
    /// manifest's key is one) and its tags as written.
    pub locations: Vec<(String, Vec<String>)>,
}

/// The [`GameLocations`] of `game_id`, or `None` when korrid confirms no
/// Steam install of it. Without a manifest copy, or with no entry for the
/// game, the install still counts and `locations` is empty.
pub fn game_locations(
    store: &ManifestStore,
    library: &crate::config::ConfigSnapshot,
    registry: &crate::plugin::PluginRegistry,
    private_root: &Path,
    account_root: &Path,
    game_id: &str,
) -> Option<GameLocations> {
    let item = library.library.get(game_id)?;
    let (identity, plugin, app_id) =
        item.releases
            .iter()
            .find_map(|release| match release.identity.as_ref()? {
                LibraryIdentity::Provider { value } => {
                    let (plugin, _) = value.split_once('/')?;
                    Some((value.as_str(), plugin, steam_app_id(value)?))
                }
                _ => None,
            })?;
    let origins = crate::discovery::reconcile::location_origins(private_root, identity).ok()?;
    let discovered = install::Discovered {
        library,
        origins: &origins,
        registry,
    };
    let confirmed = install::find(&discovered, account_root, identity, plugin, app_id).ok()?;
    let base = confirmed
        .steam_root
        .join("steamapps/common")
        .join(&confirmed.install_dir);
    let found = store.index().ok().and_then(|index| {
        index
            .by_steam_app(app_id)
            .ok()
            .flatten()
            .or_else(|| index.by_title(item.title.as_deref()?).ok().flatten())
    });
    let steam = SteamGame {
        app_id,
        install: Ok(confirmed),
    };
    let locations = found
        .map(|found| resolve::entry(found, Some(&steam)).locations)
        .unwrap_or_default()
        .into_iter()
        .filter(|location| location.kind == LudusaviLocationKind::File)
        .flat_map(|location| {
            location
                .resolved
                .into_iter()
                .filter_map(move |resolution| match resolution {
                    LudusaviResolution::Path {
                        applies: true,
                        path,
                        ..
                    } => Some((path, location.tags.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    Some(GameLocations {
        install: base,
        locations,
    })
}

/// The app id of a Steam provider identity, `@<namespace>:steam/<id>`.
pub fn steam_app_id(identity: &str) -> Option<u32> {
    let (plugin, reference) = identity.split_once('/')?;
    if !crate::plugin_discovery::is_steam_plugin(plugin) {
        return None;
    }
    crate::steam_engine::provider::appid(reference)
}

fn manifest_unavailable() -> RpcFailure {
    RpcFailure::new(
        "LudusaviManifestUnavailable",
        "Korri has not downloaded the Ludusavi manifest yet. Connect this device to the internet and rescan the library.",
    )
}

fn manifest_unreadable() -> RpcFailure {
    RpcFailure::new(
        "LudusaviManifestUnreadable",
        "Korri cannot read its copy of the Ludusavi manifest.",
    )
}

#[cfg(test)]
mod tests;
