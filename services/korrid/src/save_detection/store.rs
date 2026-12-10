//! ADR 0122: what korrid keeps about save detection on this device, in
//! `<private-state-root>/save-detection.json`: each game's pending proposal
//! and the person's "no saves" mark. Nothing here syncs; a proposal changes
//! nothing until the person accepts a location, which writes the release's
//! `paths` in the library file.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

use crate::{saves::types::SaveKind, RpcFailure};

pub(crate) const FILE: &str = "save-detection.json";

/// One read-change-write at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// The file's content: per game id.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Detections {
    #[serde(default)]
    pub games: BTreeMap<String, GameDetectionRecord>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GameDetectionRecord {
    /// The person's mark: the game never writes a save. It stops the runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_saves: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<Proposal>,
}

/// The latest run's proposal, with the locations the person has not yet
/// accepted or rejected. No locations is the model's "no saves here yet".
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Proposal {
    /// The release whose `paths` an accepted location goes into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
    /// The detecting plugin.
    pub plugin_id: String,
    pub locations: Vec<ProposedLocation>,
}

/// One location as the detecting plugin returns it: the spike's answer
/// schema (`path`, `kind`, `why`), with `path` in token form, `{saves}/…`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposedLocation {
    pub path: String,
    pub kind: SaveKind,
    pub why: String,
}

fn file(private_root: &Path) -> PathBuf {
    private_root.join(FILE)
}

fn storage(error: impl std::fmt::Display) -> RpcFailure {
    RpcFailure::new(
        "SaveDetectionStorage",
        format!("Korri could not keep its save detection: {error}"),
    )
}

pub(crate) fn read(private_root: &Path) -> Result<Detections, RpcFailure> {
    let _guard = LOCK.lock().expect("save detection lock poisoned");
    load(private_root)
}

fn load(private_root: &Path) -> Result<Detections, RpcFailure> {
    match std::fs::read(file(private_root)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(storage),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Detections::default()),
        Err(error) => Err(storage(error)),
    }
}

/// Read, change and write the file under the lock; `change`'s result is
/// returned. Games left with no mark and no proposal are dropped.
pub(crate) fn update<T>(
    private_root: &Path,
    change: impl FnOnce(&mut Detections) -> Result<T, RpcFailure>,
) -> Result<T, RpcFailure> {
    let _guard = LOCK.lock().expect("save detection lock poisoned");
    let mut detections = load(private_root)?;
    let result = change(&mut detections)?;
    detections
        .games
        .retain(|_, game| game.no_saves || game.proposal.is_some());
    let path = file(private_root);
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(&detections).map_err(storage)?;
    std::fs::write(&temporary, bytes).map_err(storage)?;
    std::fs::rename(&temporary, &path).map_err(storage)?;
    Ok(result)
}
