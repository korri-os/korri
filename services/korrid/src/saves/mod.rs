//! Session-bound save history. No filesystem path crosses the peer boundary.
pub mod access;
mod capture;
pub(crate) mod carry;
mod history;
pub mod layer;
pub mod peer;
pub mod presence;
pub mod record;
pub mod runtime_access;
pub mod store;
pub mod types;

use std::{fs::File, io::Read};
use types::{SaveHeads, SnapshotRecord};

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("save storage is unavailable: {0}")]
    Storage(String),
    #[error("invalid save data: {0}")]
    Invalid(String),
    #[error("save content is missing")]
    Missing,
    #[error("saves split between devices; choose one before launch")]
    Split,
    #[error("save locations cannot change while the game is live")]
    InUse,
}

/// Native persistence boundary shared by session lifecycle and peer transfer.
/// A record may arrive before its objects. It is confirmed only after every
/// referenced object is present and verified. All operations are person-scoped;
/// object reads must prove the hash occurs in that person's stored records.
/// Implementations serialize mutation and apply the play log's private-file rules.
pub trait SaveRepository: Send + Sync {
    fn heads(&self, person: &str) -> Result<SaveHeads, SaveError>;
    fn records(&self, person: &str, game: &str) -> Result<Vec<SnapshotRecord>, SaveError>;
    /// The one record whose content id is `id`, without reading the game's others.
    fn record(
        &self,
        person: &str,
        game: &str,
        id: &str,
    ) -> Result<Option<SnapshotRecord>, SaveError>;
    /// Validates and canonicalizes the immutable record; returns its content id.
    fn put_record(&self, person: &str, record: &SnapshotRecord) -> Result<String, SaveError>;
    /// Returns a verified regular file, positioned at byte zero for Range reads.
    fn object(&self, person: &str, hash: &str) -> Result<File, SaveError>;
    /// Streams into a private temporary and publishes only after hash validation.
    /// The hash must already be named by one of this person's stored records.
    fn put_object(&self, person: &str, hash: &str, input: &mut dyn Read) -> Result<(), SaveError>;
    fn complete(&self, person: &str, game: &str, id: &str) -> Result<bool, SaveError>;
    /// The verified size of each object that this person's record `id` names
    /// and the store holds, by object hash. Reads that one record only.
    fn payload_sizes(
        &self,
        person: &str,
        game: &str,
        id: &str,
    ) -> Result<std::collections::BTreeMap<String, u64>, SaveError>;
    /// Immutable snapshots this peer has already acknowledged holding.
    fn confirmed_snapshots(
        &self,
        person: &str,
        game: &str,
        device: &str,
    ) -> Result<std::collections::BTreeSet<String>, SaveError>;
    /// Persists an authenticated peer's acknowledgement, never inferred by time.
    fn confirm(&self, person: &str, game: &str, id: &str, device: &str) -> Result<(), SaveError>;
}

/// The owner key is the account identity, using the existing play-log codec.
pub fn account_root(root: &std::path::Path, person: &str) -> Result<std::path::PathBuf, String> {
    if person.len() != 64
        || !person
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("device owner public key is invalid".into());
    }
    Ok(root
        .join("users")
        .join(crate::host::play_log::encode_uri_component(person)))
}

/// The one-time local side of first sync. Migrated files must enter history
/// before any received snapshot may replace them at a launch boundary.
pub(crate) fn capture_initial(
    store: &store::NativeSaveStore,
    person: &str,
    locations: &[types::SaveLocation],
    template: types::SnapshotRecord,
) -> Result<(), SaveError> {
    let history = store.records(person, &template.game_id)?;
    if history.iter().any(|r| r.device == template.device) {
        return Ok(());
    }
    let record = store.capture(person, locations, template)?;
    // ADR 0014: byte-identical first-sync saves join without a question.
    // Files restored from any device's history are not independent local saves.
    // Compare every file (screenshots included), so new screenshots still enter
    // history and reconciliation can preserve their union. Metadata is not content.
    let content = |record: &SnapshotRecord| {
        let mut files: Vec<_> = record
            .locations
            .iter()
            .flat_map(|location| {
                location.files.iter().map(|file| {
                    (
                        location.key.clone(),
                        location.kind.clone(),
                        file.path.clone(),
                        file.sha256.clone(),
                    )
                })
            })
            .collect();
        files.sort();
        files
    };
    let working_content = content(&record);
    if history
        .iter()
        .any(|known| content(known) == working_content)
    {
        return Ok(());
    }
    if record.locations.iter().any(|l| !l.files.is_empty()) {
        store.put_record(person, &record)?;
    }
    Ok(())
}

/// The path with its existing ancestors resolved, because launch
/// declarations precede mkdir. Canonicalization follows symlinks, so a
/// boundary check on the result holds through them.
pub(crate) fn real_path(path: &std::path::Path) -> Result<std::path::PathBuf, String> {
    use std::path::{Component, PathBuf};
    if !path.is_absolute() {
        return Err("save paths must be absolute".into());
    }
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            other => {
                result.push(other.as_os_str());
                match std::fs::symlink_metadata(&result) {
                    Ok(_) => {
                        result = result.canonicalize().map_err(|e| e.to_string())?;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.to_string()),
                }
            }
        }
    }
    Ok(result)
}

/// Every save location resolves inside the save root, through symlinks too.
pub fn validate_save_locations(
    root: &str,
    locations: &[crate::saves::types::SaveLocation],
) -> Result<(), String> {
    let resolve = real_path;
    let root = resolve(std::path::Path::new(root))?;
    let mut keys = std::collections::BTreeSet::new();
    for location in locations {
        if location.key.is_empty() || location.key.contains('\0') || !keys.insert(&location.key) {
            return Err("save location keys must be non-empty and unique".into());
        }
        let path = resolve(std::path::Path::new(&location.path))?;
        if path == root || !path.starts_with(&root) {
            return Err("save location must resolve inside saveRoot".into());
        }
        if path.exists() && !path.is_dir() {
            return Err("save location must be a whole folder".into());
        }
    }
    Ok(())
}
