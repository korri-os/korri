//! ADR 0100 and 0111: `app.library.program`, the write behind
//! `korri library program`. It adds or replaces `program` on one release of
//! a library game, with the release's place `args.append` and `paths.save`
//! when given, or clears `program`, `paths` and the release's place `args`.
//!
//! It edits `catalog/library.yaml` as the other library writers do
//! (`launch_settings::store`): under the route write lock, it changes only
//! the release's own keys, checks the whole candidate as a library load
//! does, and replaces the file atomically if no one changed it meanwhile.
//! A refusal carries the load's own code and message. The program must
//! exist and be executable for the runtime user (issue #684, point 2).
use std::{path::Path, sync::Mutex};

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

use crate::{
    config::{
        self,
        settings::{self, SettingsError},
        snapshot::{DEVICE_FILE_NAME, LIBRARY_FILE_NAME},
    },
    launcher::program_access::{check_executable, RuntimeUser},
    library_paths::LibraryPathsOutcome,
    RpcFailure, RpcResponse,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryProgramRequest {
    pub game_id: String,
    /// The release to change. Needed when the game has several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
    pub change: LibraryProgramChange,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "_tag", rename_all = "camelCase")]
pub enum LibraryProgramChange {
    /// Add or replace the release's `program`. `args` replaces the
    /// release's place `args.append`, and `save` its `paths.save`; an
    /// absent one keeps what the release has.
    Set {
        program: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        args: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        save: Option<String>,
    },
    /// Remove the release's `program`, `paths` and place `args`.
    Clear,
}

/// The release of `game` that a request changes, by its index.
fn release_index(
    game_id: &str,
    game: &config::library::LibraryItemPayload,
    request: &LibraryProgramRequest,
) -> Result<usize, RpcFailure> {
    let ids = |releases: &[(usize, &str)]| {
        releases
            .iter()
            .map(|(_, id)| *id)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let all: Vec<(usize, &str)> = game
        .releases
        .iter()
        .enumerate()
        .map(|(index, release)| (index, release.id.0.as_str()))
        .collect();
    if let Some(wanted) = &request.release_id {
        return all
            .iter()
            .find(|(_, id)| id == wanted)
            .map(|(index, _)| *index)
            .ok_or_else(|| {
                RpcFailure::new(
                    "ReleaseNotFound",
                    format!(
                        "{game_id} has no release {wanted}. Its releases: {}.",
                        ids(&all)
                    ),
                )
            });
    }
    let candidates: Vec<(usize, &str)> = match request.change {
        LibraryProgramChange::Set { .. } => all.clone(),
        LibraryProgramChange::Clear => all
            .iter()
            .copied()
            .filter(|(index, _)| game.releases[*index].program.is_some())
            .collect(),
    };
    match candidates.as_slice() {
        [(index, _)] => Ok(*index),
        [] => Err(RpcFailure::new(
            "NoReleaseProgram",
            format!("No release of {game_id} names a program."),
        )),
        several => Err(RpcFailure::new(
            "ReleaseRequired",
            format!(
                "{game_id} has several releases: {}. Choose one with --release <id>.",
                ids(several)
            ),
        )),
    }
}

fn key(name: &str) -> Value {
    Value::String(name.into())
}

/// Applies `change` to one release's own record.
fn edit_release(release: &mut Mapping, change: &LibraryProgramChange) -> Result<(), SettingsError> {
    match change {
        LibraryProgramChange::Clear => {
            for name in ["program", "paths", "args"] {
                release.remove(key(name));
            }
        }
        LibraryProgramChange::Set {
            program,
            args,
            save,
        } => {
            release.insert(key("program"), key(program));
            if let Some(args) = args {
                let place = settings::mapping_at(release, "args")?;
                if args.is_empty() {
                    place.remove(key("append"));
                } else {
                    let list = args.iter().map(|value| key(value)).collect();
                    place.insert(key("append"), Value::Sequence(list));
                }
                if place.is_empty() {
                    release.remove(key("args"));
                }
            }
            if let Some(save) = save {
                settings::mapping_at(release, "paths")?.insert(key("save"), key(save));
            }
        }
    }
    Ok(())
}

/// Writes the request's change to `root`'s `catalog/library.yaml`.
pub(crate) fn write(
    root: &Path,
    private_root: &Path,
    lock: &Mutex<()>,
    request: &LibraryProgramRequest,
    user: &RuntimeUser,
) -> Result<(), RpcFailure> {
    edit(
        root,
        private_root,
        lock,
        &request.game_id,
        |game| release_index(&request.game_id, game, request),
        |release| edit_release(release, &request.change),
        || match &request.change {
            LibraryProgramChange::Set { program, .. } => check_executable(Path::new(program), user)
                .map_err(|message| RpcFailure::new("ProgramUnavailable", message)),
            LibraryProgramChange::Clear => Ok(()),
        },
    )
}

/// Changes one release's own record of `game_id` in `root`'s
/// `catalog/library.yaml`: `pick` chooses the release, `edit` changes it,
/// the candidate is checked as a library load checks it, then `check` runs
/// and the file is replaced atomically if no one changed it meanwhile.
pub(crate) fn edit(
    root: &Path,
    private_root: &Path,
    lock: &Mutex<()>,
    game_id: &str,
    pick: impl FnOnce(&config::library::LibraryItemPayload) -> Result<usize, RpcFailure>,
    edit: impl FnOnce(&mut Mapping) -> Result<(), SettingsError>,
    check: impl FnOnce() -> Result<(), RpcFailure>,
) -> Result<(), RpcFailure> {
    let failure = crate::game_routes::settings_failure;
    let _guard = lock.lock().expect("library write lock poisoned");
    crate::discovery::reconcile::reject_pending_publication(private_root).map_err(|error| {
        failure(match error {
            crate::discovery::DiscoveryError::Conflict => SettingsError::Conflict,
            other => SettingsError::Storage(other.to_string()),
        })
    })?;
    let device = settings::read_fixed(root, DEVICE_FILE_NAME).map_err(failure)?;
    let games = settings::read_fixed(root, LIBRARY_FILE_NAME).map_err(failure)?;
    let current = config::decode_config_documents(&device, &games)
        .map_err(|error| RpcFailure::new("LocalConfigReloadFailed", error.to_string()))?;
    let game = current.library.get(game_id).ok_or_else(|| {
        RpcFailure::new(
            "GameNotFound",
            "This game is not in the library. Check the game ID with `korri library games list`.",
        )
    })?;
    let index = pick(game)?;

    let mut document = settings::parse_mapping(&games).map_err(failure)?;
    let release = settings::mapping_at(&mut document, "library")
        .ok()
        .and_then(|library| library.get_mut(key(game_id)))
        .and_then(|game| game.get_mut("releases"))
        .and_then(Value::as_sequence_mut)
        .and_then(|releases| releases.get_mut(index))
        .and_then(Value::as_mapping_mut)
        .ok_or_else(|| failure(SettingsError::Invalid("the release is not a record".into())))?;
    edit(release).map_err(failure)?;
    if let Some(library) = document.get_mut("library") {
        config::library::compact_library(library);
    }
    let candidate = serde_yaml::to_string(&Value::Mapping(document))
        .map_err(|error| failure(SettingsError::Candidate(error.to_string())))?;

    // The candidate is checked as a library load checks it, and refused
    // with the load's code and message.
    let snapshot = config::decode_config_documents(&device, &candidate)
        .map_err(|error| RpcFailure::new("LocalConfigReloadFailed", error.to_string()))?;
    config::classify_snapshot_support(&snapshot)
        .map_err(|error| RpcFailure::new("LocalConfigUnsupported", error.to_string()))?;
    check()?;
    settings::write_atomically(
        &root.join(LIBRARY_FILE_NAME),
        candidate.as_bytes(),
        &settings::revision(&games),
    )
    .map_err(failure)
}

/// The `app.library.program` response: the game's `korri library paths`
/// view after the write.
pub(crate) async fn respond(
    state: &crate::AppState,
    request: LibraryProgramRequest,
) -> RpcResponse {
    let result = crate::library_paths::on_host_worker(state, move |host| {
        write(
            host.route_root()?,
            host.private_state_root(),
            &host.route_write_lock,
            &request,
            &RuntimeUser::configured(),
        )?;
        crate::library_paths::on_host(&host, &request.game_id)
    })
    .await;
    RpcResponse::LibraryProgram(LibraryPathsOutcome::from(result))
}
