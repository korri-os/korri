//! ADR 0122, point 5: the person reviews proposals. Accepting a location
//! writes it into the release's `paths` through the library writer
//! (`library_program::edit`), with every check of a library load (ADR 0100:
//! token form, inside the save folder, outside the layer, no overlap).
//! Rejecting drops it. The "no saves" mark stops the runs.
use std::path::Path;

use serde_yaml::{Mapping, Value};

use super::store::{self, Proposal, ProposedLocation};
use crate::{
    config::settings::{self, SettingsError},
    saves::types::SaveKind,
    RpcFailure,
};

fn no_proposal(game_id: &str, path: &str) -> RpcFailure {
    RpcFailure::new(
        "NoSuchProposal",
        format!(
            "{game_id} has no pending proposal for {path}. List them with `korri saves proposals`."
        ),
    )
}

/// The pending location of `game_id` at `path`, and its proposal.
fn pending(
    private_root: &Path,
    game_id: &str,
    path: &str,
) -> Result<(Proposal, ProposedLocation), RpcFailure> {
    let detections = store::read(private_root)?;
    let proposal = detections
        .games
        .get(game_id)
        .and_then(|game| game.proposal.clone())
        .ok_or_else(|| no_proposal(game_id, path))?;
    let location = proposal
        .locations
        .iter()
        .find(|location| location.path == path)
        .cloned()
        .ok_or_else(|| no_proposal(game_id, path))?;
    Ok((proposal, location))
}

/// Drop one location from the game's proposal; with none left, the
/// proposal goes.
pub(crate) fn decide(private_root: &Path, game_id: &str, path: &str) -> Result<(), RpcFailure> {
    store::update(private_root, |detections| {
        let game = detections
            .games
            .get_mut(game_id)
            .ok_or_else(|| no_proposal(game_id, path))?;
        let proposal = game
            .proposal
            .as_mut()
            .ok_or_else(|| no_proposal(game_id, path))?;
        let before = proposal.locations.len();
        proposal.locations.retain(|location| location.path != path);
        if proposal.locations.len() == before {
            return Err(no_proposal(game_id, path));
        }
        if proposal.locations.is_empty() {
            game.proposal = None;
        }
        Ok(())
    })
}

/// The `paths` key of a location's kind (ADR 0100).
pub(crate) fn key(kind: &SaveKind) -> &'static str {
    match kind {
        SaveKind::Save => "save",
        SaveKind::Savestate => "states",
        SaveKind::Screenshot => "screenshots",
    }
}

/// Add `path` under `key` of the release's `paths`: a key with no value
/// takes the path, a key with one path becomes a list.
pub(crate) fn add_path(release: &mut Mapping, key: &str, path: &str) -> Result<(), SettingsError> {
    let paths = settings::mapping_at(release, "paths")?;
    let name = Value::String(key.into());
    let added = Value::String(path.into());
    let current = paths.get(&name).cloned();
    let value = match current {
        None => added,
        Some(Value::String(existing)) if existing == path => return Ok(()),
        Some(one @ Value::String(_)) => Value::Sequence(vec![one, added]),
        Some(Value::Sequence(mut list)) => {
            if !list.contains(&added) {
                list.push(added);
            }
            Value::Sequence(list)
        }
        Some(_) => {
            return Err(SettingsError::Invalid(format!(
                "paths.{key} is not a path or a list of paths"
            )))
        }
    };
    paths.insert(name, value);
    Ok(())
}

/// Accept one location: write it to the release's `paths`, then drop it
/// from the proposal.
pub(crate) fn accept(
    host: &crate::host::HostRuntime,
    game_id: &str,
    path: &str,
) -> Result<(), RpcFailure> {
    let private_root = host.private_state_root();
    let (proposal, location) = pending(private_root, game_id, path)?;
    let root = host.route_root()?;
    let account = crate::saves::account_root(root, &host.launch_person()?)
        .map_err(|message| RpcFailure::new("DeviceNeedsOwner", message))?;
    let layout = crate::config::release_paths::Layout::new(&account, game_id, Path::new("/"), None);
    let rest = path.strip_prefix("{saves}/").unwrap_or(path);
    if layout.saves.join(rest).is_file() {
        return Err(RpcFailure::new(
            "SaveLocationIsFile",
            format!(
                "{path} is a file. A save location is a whole folder, so Korri cannot sync one file yet (ADR 0100). Reject it with `korri saves reject {game_id} '{path}'`."
            ),
        ));
    }
    let release_id = proposal.release_id.clone();
    crate::library_program::edit(
        root,
        private_root,
        &host.route_write_lock,
        game_id,
        |game| {
            game.releases
                .iter()
                .position(|release| {
                    release.program.is_some()
                        && release_id.as_deref().is_none_or(|id| release.id.0 == id)
                })
                .ok_or_else(|| {
                    RpcFailure::new(
                        "NoReleaseProgram",
                        format!("No release of {game_id} that the proposal names has a program."),
                    )
                })
        },
        |release| add_path(release, key(&location.kind), path),
        || Ok(()),
    )?;
    decide(private_root, game_id, path)
}

/// Set or clear the person's "no saves" mark. Setting it drops the game's
/// pending proposal: the runs stop.
pub(crate) fn mark_no_saves(
    private_root: &Path,
    game_id: &str,
    mark: bool,
) -> Result<(), RpcFailure> {
    store::update(private_root, |detections| {
        let game = detections.games.entry(game_id.to_owned()).or_default();
        game.no_saves = mark;
        if mark {
            game.proposal = None;
        }
        Ok(())
    })
}
