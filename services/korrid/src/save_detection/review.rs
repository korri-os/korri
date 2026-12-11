//! ADR 0122, point 5: the person reviews proposals. Every decision is
//! written into the release's entry through the library writer
//! (`library_program::edit`), with every check of a library load (ADR 0100:
//! token form, inside the save folder, outside the layer, no overlap):
//!
//! - Accepting a location adds it to `paths` in the list form, so its key
//!   is `<key>:<path>` and no older location's history is restored into it.
//!   When the release named no save location, the game wrote under
//!   `{saves}/save` (`@korri:native`'s default); accepting also sets the
//!   release's `env` `XDG_DATA_HOME` and `XDG_CONFIG_HOME` to that folder,
//!   so the game keeps writing where it did (owner, 2026-12-10). The game's
//!   saves follow it into the new key (`saves::carry`).
//! - Rejecting a location adds it to `rejectedLocations`.
//! - The "no saves" mark is the release's `noSaves`.
use std::path::Path;

use serde_yaml::{Mapping, Value};

use super::store::{self, Proposal, ProposedLocation};
use crate::{
    config::{
        library::LibraryItemPayload,
        release_paths::{Layout, ReleasePaths, DEFAULT_SAVE},
        settings::{self, SettingsError},
    },
    saves::types::{SaveKind, SaveLocation},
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

const SYNCED: [&str; 4] = ["save", "states", "screenshots", "config"];
const XDG: [&str; 2] = ["XDG_DATA_HOME", "XDG_CONFIG_HOME"];

/// Add `path` under `key` of the release's `paths` in the list form: a key
/// with no value takes a list of one path, a key with one path becomes a
/// list of two. The first save location of a release also keeps the game's
/// XDG folders at `{saves}/save` in the release's `env`, unless the release
/// already sets or unsets them.
pub(crate) fn add_path(release: &mut Mapping, key: &str, path: &str) -> Result<(), SettingsError> {
    let paths = settings::mapping_at(release, "paths")?;
    let first = SYNCED
        .iter()
        .all(|synced| !paths.contains_key(Value::String((*synced).into())));
    let name = Value::String(key.into());
    let added = Value::String(path.into());
    let value = match paths.get(&name).cloned() {
        None => Value::Sequence(vec![added]),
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
    if first {
        let env = settings::mapping_at(release, "env")?;
        for variable in XDG {
            let variable = Value::String(variable.into());
            if !env.contains_key(&variable) {
                env.insert(variable, Value::String(DEFAULT_SAVE.into()));
            }
        }
    }
    Ok(())
}

/// Add `path` to the release's `rejectedLocations`.
pub(crate) fn add_rejected(release: &mut Mapping, path: &str) -> Result<(), SettingsError> {
    let name = Value::String("rejectedLocations".into());
    let added = Value::String(path.into());
    match release
        .entry(name)
        .or_insert_with(|| Value::Sequence(Vec::new()))
    {
        Value::Sequence(list) => {
            if !list.contains(&added) {
                list.push(added);
            }
            Ok(())
        }
        _ => Err(SettingsError::Invalid(
            "rejectedLocations is not a list of paths".into(),
        )),
    }
}

/// Set or clear the release's `noSaves`; only `true` is written.
pub(crate) fn set_no_saves(release: &mut Mapping, mark: bool) {
    let name = Value::String("noSaves".into());
    if mark {
        release.insert(name, Value::Bool(true));
    } else {
        release.remove(&name);
    }
}

/// The save locations a launch of the release keys (ADR 0100), lexically.
fn synced(release: &Mapping, layout: &Layout) -> Result<Vec<SaveLocation>, SettingsError> {
    let paths: ReleasePaths = match release.get("paths") {
        Some(paths) => serde_yaml::from_value(paths.clone())
            .map_err(|error| SettingsError::Invalid(format!("paths: {error}")))?,
        None => ReleasePaths::default(),
    };
    paths
        .synced_locations(layout)
        .map_err(SettingsError::Invalid)
}

/// The index of the release a decision changes: the proposal's release, or
/// the game's only release with a program.
fn release_of<'a>(
    game_id: &'a str,
    release_id: Option<&'a str>,
) -> impl FnOnce(&LibraryItemPayload) -> Result<usize, RpcFailure> + 'a {
    move |game| {
        let programs: Vec<usize> = game
            .releases
            .iter()
            .enumerate()
            .filter(|(_, release)| {
                release.program.is_some() && release_id.is_none_or(|id| release.id.0 == id)
            })
            .map(|(index, _)| index)
            .collect();
        match programs.as_slice() {
            [one] => Ok(*one),
            [] => Err(RpcFailure::new(
                "NoReleaseProgram",
                format!("No release of {game_id} that the decision names has a program."),
            )),
            _ => Err(RpcFailure::new(
                "ReleaseAmbiguous",
                format!("More than one release of {game_id} has a program."),
            )),
        }
    }
}

fn saves_unavailable(error: crate::saves::SaveError) -> RpcFailure {
    let code = match error {
        crate::saves::SaveError::Split => "SavesSplit",
        _ => "SavesUnavailable",
    };
    RpcFailure::new(
        code,
        format!("Korri could not carry the game's saves into the location: {error}"),
    )
}

/// Accept one location: write it to the release's `paths`, carry the
/// game's saves into its key, then drop it from the proposal. Refused while
/// a game runs on this device and while the game's saves are split.
pub(crate) fn accept(
    host: &crate::host::HostRuntime,
    game_id: &str,
    path: &str,
) -> Result<(), RpcFailure> {
    let private_root = host.private_state_root();
    let (proposal, location) = pending(private_root, game_id, path)?;
    let root = host.route_root()?;
    let person = host.launch_person()?;
    let account = crate::saves::account_root(root, &person)
        .map_err(|message| RpcFailure::new("DeviceNeedsOwner", message))?;
    let layout = Layout::new(&account, game_id, Path::new("/"), None);
    let rest = path.strip_prefix("{saves}/").unwrap_or(path);
    if layout.saves.join(rest).is_file() {
        return Err(RpcFailure::new(
            "SaveLocationIsFile",
            format!(
                "{path} is a file. A save location is a whole folder, so Korri cannot sync one file yet (ADR 0100). Reject it with `korri saves reject {game_id} '{path}'`."
            ),
        ));
    }
    let device = host.save_device()?.to_owned();
    let store = crate::saves::store::NativeSaveStore::new(private_root);
    let moved = std::cell::RefCell::new(None::<(Vec<SaveLocation>, Vec<SaveLocation>)>);
    host.control()?.with_idle_session(|| {
        crate::library_program::edit(
            root,
            private_root,
            &host.route_write_lock,
            game_id,
            release_of(game_id, proposal.release_id.as_deref()),
            |release| {
                let old = synced(release, &layout)?;
                add_path(release, key(&location.kind), path)?;
                *moved.borrow_mut() = Some((old, synced(release, &layout)?));
                Ok(())
            },
            // Before the library write: if the carry fails, nothing changes;
            // if the write fails, the carried record still holds every old
            // location, so the next launch restores as before.
            || {
                let moved = moved.borrow();
                let (old, new) = moved.as_ref().expect("the release was edited");
                let ended_at =
                    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                let when = crate::saves::carry::Carry {
                    game_id,
                    device: &device,
                    ended_at: &ended_at,
                };
                crate::saves::carry::carry(&store, &person, when, old, new)
                    .map(|_| ())
                    .map_err(saves_unavailable)
            },
        )
    })?;
    decide(private_root, game_id, path)
}

/// Reject one location: record it in the release's `rejectedLocations`,
/// then drop it from the proposal.
pub(crate) fn reject(
    host: &crate::host::HostRuntime,
    game_id: &str,
    path: &str,
) -> Result<(), RpcFailure> {
    let private_root = host.private_state_root();
    let (proposal, _) = pending(private_root, game_id, path)?;
    crate::library_program::edit(
        host.route_root()?,
        private_root,
        &host.route_write_lock,
        game_id,
        release_of(game_id, proposal.release_id.as_deref()),
        |release| add_rejected(release, path),
        || Ok(()),
    )?;
    decide(private_root, game_id, path)
}

/// Set or clear the person's "no saves" mark on the release of the game's
/// pending proposal, or on its only release with a program. Setting it
/// drops the game's pending proposal: the runs stop.
pub(crate) fn mark_no_saves(
    host: &crate::host::HostRuntime,
    game_id: &str,
    mark: bool,
) -> Result<(), RpcFailure> {
    let private_root = host.private_state_root();
    let pending = store::read(private_root)?
        .games
        .get(game_id)
        .and_then(|game| game.proposal.as_ref())
        .and_then(|proposal| proposal.release_id.clone());
    crate::library_program::edit(
        host.route_root()?,
        private_root,
        &host.route_write_lock,
        game_id,
        release_of(game_id, pending.as_deref()),
        |release| {
            set_no_saves(release, mark);
            Ok(())
        },
        || Ok(()),
    )?;
    if mark {
        store::update(private_root, |detections| {
            detections.games.remove(game_id);
            Ok(())
        })?;
    }
    Ok(())
}
