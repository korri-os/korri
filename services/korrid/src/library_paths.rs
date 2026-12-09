//! ADR 0100: `app.library.paths`, the read behind `korri library paths`.
//! For each release of one library game that names a `program`, every
//! `paths` key with its written form and the folder it names on this device
//! for the device owner's account. A read: it makes and changes nothing.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    config::release_paths::{Layout, ReleasePaths},
    RpcFailure, RpcResponse,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryPathsRequest {
    pub game_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum LibraryPathsOutcome {
    Ok(LibraryPaths),
    Err(RpcFailure),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPaths {
    pub game_id: String,
    /// The game's releases that name a program, in library order.
    pub releases: Vec<ReleasePathsView>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReleasePathsView {
    pub release_id: String,
    pub program: String,
    pub paths: Vec<PathView>,
    /// Why a launch would refuse these paths on this device, if it would.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PathView {
    pub key: String,
    /// The value as written, or korrid's default for an absent key.
    pub written: String,
    /// True when the key is absent and korrid uses its default.
    pub default: bool,
    /// The folder the value names on this device, before symlinks.
    pub resolved: String,
}

/// The paths of `game_id`'s release programs for the account at `account`
/// on this device. `{content-dir}` is the folder of the game file that the
/// release's `@korri:native/program` route launches, as a launch finds it.
pub fn on_device(
    root: &Path,
    library: &crate::config::ConfigSnapshot,
    registry: &crate::plugin::PluginRegistry,
    account: &Path,
    game_id: &str,
) -> Result<LibraryPaths, RpcFailure> {
    let routes = crate::config::resolver::linux_route_candidates(root, library, registry, game_id)
        .unwrap_or_default();
    read(library, account, game_id, |release| {
        let route = routes.iter().find(|route| {
            route.release_id == release && route.runner_id == crate::config::library::PROGRAM_RUNNER
        })?;
        let (content, _) =
            crate::launcher::linux_plugin::route_content(root, library, registry, route).ok()?;
        content.map(PathBuf::from)
    })
}

/// The paths of `game_id`'s release programs for the account at `account`.
/// `content` gives a release key's game file on this device, if it has one.
pub fn read(
    library: &crate::config::ConfigSnapshot,
    account: &Path,
    game_id: &str,
    content: impl Fn(&str) -> Option<PathBuf>,
) -> Result<LibraryPaths, RpcFailure> {
    let game = library.library.get(game_id).ok_or_else(|| {
        RpcFailure::new(
            "GameNotFound",
            "This game is not in the library. Check the game ID with `korri library games list`.",
        )
    })?;
    let releases = game
        .releases
        .iter()
        .filter_map(|release| Some((release, release.program.as_ref()?)))
        .map(|(release, program)| {
            let paths = release.paths.clone().unwrap_or_default();
            let content = release
                .identity
                .as_ref()
                .and_then(|identity| content(identity.value()));
            let layout = Layout::new(account, game_id, Path::new(&program.0), content.as_deref());
            view(&release.id.0, &program.0, &paths, &layout)
        })
        .collect();
    Ok(LibraryPaths {
        game_id: game_id.to_owned(),
        releases,
    })
}

fn view(release: &str, program: &str, paths: &ReleasePaths, layout: &Layout) -> ReleasePathsView {
    let (paths, problem) = match paths.entries(layout) {
        Ok(entries) => (
            entries
                .into_iter()
                .map(|entry| PathView {
                    key: entry.key.to_owned(),
                    written: entry.written,
                    default: entry.default,
                    resolved: entry.path.display().to_string(),
                })
                .collect(),
            paths.resolve(layout).err(),
        ),
        Err(problem) => (Vec::new(), Some(problem)),
    };
    ReleasePathsView {
        release_id: release.to_owned(),
        program: program.to_owned(),
        paths,
        problem,
    }
}

/// The `app.library.paths` response on this device.
pub(crate) async fn respond(state: &crate::AppState, request: LibraryPathsRequest) -> RpcResponse {
    let result = match &state.mode {
        crate::ServerMode::Host(host) => {
            let host = host.clone();
            tokio::task::spawn_blocking(move || {
                let root = host.route_root()?;
                let account = crate::saves::account_root(root, &host.launch_person()?)
                    .map_err(|message| RpcFailure::new("DeviceNeedsOwner", message))?;
                let state = crate::config::snapshot::ConfigSnapshotCoordinator::new(root).reload();
                if let Some(diagnostic) = &state.diagnostic {
                    return Err(crate::snapshot_diagnostic_failure(diagnostic));
                }
                // Without the plugin registry no route names a game file, so
                // only `{content-dir}` goes unresolved.
                match host.route_registry() {
                    Ok(registry) => {
                        on_device(root, &state.snapshot, &registry, &account, &request.game_id)
                    }
                    Err(_) => read(&state.snapshot, &account, &request.game_id, |_| None),
                }
            })
            .await
            .unwrap_or_else(|error| {
                Err(RpcFailure::new(
                    "HostControlFailed",
                    format!("host control worker failed: {error}"),
                ))
            })
        }
        _ => Err(crate::installed_routes_unsupported()),
    };
    RpcResponse::LibraryPaths(match result {
        Ok(value) => LibraryPathsOutcome::Ok(value),
        Err(error) => LibraryPathsOutcome::Err(error),
    })
}
