//! The Ludusavi manifest route of ADR 0101: which save and config locations
//! the manifest names for a game.
//!
//! korrid downloads the manifest itself, on the device, into its cache root
//! (`<storage root>/cache/.ludusavi/`). The manifest is built from
//! PCGamingWiki (CC BY-NC-SA), so no image and no repository carries a copy.
//!
//! - [`fetch`] checks for a new copy with the manifest's `ETag`
//!   (`If-None-Match`, as the manifest's README asks) and publishes it
//!   atomically. A failed check keeps the last good copy.
//! - [`index`] keeps a small in-memory index of byte offsets into that
//!   copy, by Steam app id and by title, and parses one game's entry only
//!   when it is asked for.
//! - [`resolve`] turns the manifest's placeholders into paths in the
//!   person's Steam engine folder and the game's Proton prefix, and says
//!   which placeholders it cannot resolve.
//!
//! This is a read. It writes no library field and keeps no correction
//! (ADRs 0100 and 0101 leave both open).
mod fetch;
mod index;
mod resolve;

use std::{
    fs::File,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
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

/// The production daemon calls this once at start, before it builds its
/// library (`main.rs`).
pub fn enable_refresh() {
    let _ = REFRESH_URL.set(MANIFEST_URL.to_owned());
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
/// location's `when` names another store or OS than this game's: the
/// manifest may know the location only from another store's copy.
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
    /// The placeholder with its brackets, as in the manifest.
    pub placeholder: String,
    pub reason: String,
}

/// korrid's copy of the manifest, its refresh and its index.
#[derive(Clone)]
pub struct ManifestStore {
    folder: PathBuf,
    refresh_url: Option<String>,
    index: Arc<Mutex<Option<Arc<Index>>>>,
}

impl ManifestStore {
    /// The store in this storage root's cache, refreshed only when the
    /// daemon enabled it.
    pub fn for_storage_root(root: &Path) -> Self {
        Self {
            folder: root.join("cache").join(FOLDER),
            refresh_url: REFRESH_URL.get().cloned(),
            index: Arc::default(),
        }
    }

    /// A store in `folder` that checks `url`, for tests and probes.
    pub fn at(folder: PathBuf, url: Option<String>) -> Self {
        Self {
            folder,
            refresh_url: url,
            index: Arc::default(),
        }
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.folder.join(fetch::MANIFEST_FILE)
    }

    /// Check for a new manifest when the copy is missing or `CHECK_AFTER`
    /// old. `Ok(None)`: no check was due, or this store never fetches. The
    /// caller's thread must not be a Tokio runtime thread.
    pub fn refresh_if_due(&self, now: SystemTime) -> Result<Option<Checked>, FetchError> {
        let Some(url) = &self.refresh_url else {
            return Ok(None);
        };
        if !fetch::due(&self.folder, now, CHECK_AFTER) {
            return Ok(None);
        }
        fetch::check(&self.folder, url, now).map(Some)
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

/// The manifest's locations for `game_id` in this library snapshot, with
/// the person's Steam engine folder under `account_root`.
pub fn locations(
    index: &Index,
    library: &crate::config::ConfigSnapshot,
    account_root: &Path,
    game_id: &str,
) -> Result<LudusaviLocations, RpcFailure> {
    let item = library.library.get(game_id).ok_or_else(|| {
        RpcFailure::new(
            "GameNotFound",
            "This game is not in the library. Check the game ID with `korri library games list`.",
        )
    })?;
    let app_id = item
        .releases
        .iter()
        .find_map(|release| match release.identity.as_ref()? {
            LibraryIdentity::Provider { value } => steam_app_id(value),
            _ => None,
        });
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
        let steam = app_id.map(|app_id| SteamGame::in_account(account_root, app_id));
        resolve::entry(found, steam.as_ref())
    });
    Ok(LudusaviLocations {
        game_id: game_id.to_owned(),
        entry,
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
        "Korri cannot read its copy of the Ludusavi manifest. Rescan the library to download it again.",
    )
}

#[cfg(test)]
mod tests;
