//! ADR 0122 (owner, 2026-12-10): a game's saves follow it into a newly
//! accepted save location.
//!
//! Before a launch korrid restores every save location from the head
//! snapshot by its key, and a location whose key the head lacks becomes an
//! empty folder (`NativeSaveStore::materialize`). An accepted location
//! takes a new key (`save:<path>`), so without this step the game's next
//! launch would empty the folder that holds its save.
//!
//! `carry` appends one snapshot record, a child of the head, made as a
//! restore's record is made (no play time). It holds every location of the
//! head unchanged, so a launch with the old locations restores exactly as
//! before, and adds each new location with the files it already has: the
//! part of an old location that holds it (`sdt/saves/one.sav` of `save`
//! becomes `one.sav` of `save:save/sdt/saves`), or what the folder holds on
//! this device when no old location holds it.
use std::path::Path;

use super::{
    record::snapshot_id,
    store::{head_ids, NativeSaveStore},
    types::{SaveFile, SaveLocation, SaveMark, SnapshotLocation, SnapshotRecord},
    SaveError, SaveRepository,
};

/// Append the record that carries the head's files into `new`, the save
/// locations after the change; `old` are the locations before it. Returns
/// the record's id, or `None` when there is no history yet (the next
/// session's snapshot starts it) or the head already holds every key.
pub(crate) fn carry(
    store: &NativeSaveStore,
    person: &str,
    template: Carry<'_>,
    old: &[SaveLocation],
    new: &[SaveLocation],
) -> Result<Option<String>, SaveError> {
    let game = template.game_id;
    if store.reconcile(person, game)? == SaveMark::Split {
        return Err(SaveError::Split);
    }
    let records = store.records(person, game)?;
    let heads = head_ids(&records)?;
    let head_id = match heads.as_slice() {
        [] => return Ok(None),
        [one] => one,
        _ => return Err(SaveError::Split),
    };
    let head = records
        .iter()
        .find(|record| snapshot_id(record).is_ok_and(|id| &id == head_id))
        .ok_or(SaveError::Missing)?;
    let mut record = head.clone();
    for location in new {
        if record.locations.iter().any(|held| held.key == location.key) {
            continue;
        }
        let files = match holder(head, old, location) {
            Some((held, under)) => slice(held, under),
            None => super::capture::files(store, location)?,
        };
        record.locations.push(SnapshotLocation {
            key: location.key.clone(),
            kind: location.kind.clone(),
            files,
        });
    }
    if record.locations.len() == head.locations.len() {
        return Ok(None);
    }
    record.parents = vec![head_id.clone()];
    record.device = template.device.into();
    record.ended_at = template.ended_at.into();
    record.duration_seconds = 0;
    record.interrupted = false;
    store.put_record(person, &record).map(Some)
}

/// Who appends the record, and when.
pub(crate) struct Carry<'a> {
    pub game_id: &'a str,
    /// This device's public key.
    pub device: &'a str,
    /// UTC RFC 3339 with milliseconds.
    pub ended_at: &'a str,
}

/// The head's location among `old` whose folder holds `location`, and the
/// path of `location` under it.
fn holder<'a>(
    head: &'a SnapshotRecord,
    old: &'a [SaveLocation],
    location: &'a SaveLocation,
) -> Option<(&'a SnapshotLocation, &'a Path)> {
    old.iter().find_map(|before| {
        let under = Path::new(&location.path).strip_prefix(&before.path).ok()?;
        let held = head
            .locations
            .iter()
            .find(|held| held.key == before.key && held.kind == before.kind)?;
        Some((held, under))
    })
}

/// The files of `held` under `under`, with paths relative to `under`.
fn slice(held: &SnapshotLocation, under: &Path) -> Vec<SaveFile> {
    held.files
        .iter()
        .filter_map(|file| {
            let rest = Path::new(&file.path).strip_prefix(under).ok()?;
            let path = rest.to_str()?;
            (!path.is_empty()).then(|| SaveFile {
                path: path.to_owned(),
                ..file.clone()
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
