//! Installed Linux runner choices. Peer launch contracts remain separate.
use crate::{
    config::{
        resolver,
        settings::{self, RunnerChoiceRevisions},
    },
    launcher::{linux_plugin, plugin_launch::PluginDisplay, typed_settings::LaunchWarning},
    plugin::PluginRegistry,
    RpcFailure, SessionPrepared,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use typeshare::typeshare;

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GameRoutesRequest {
    pub game_id: String,
    /// The label of the device that runs the game, when this device's korrid
    /// must ask that holder (a streamed game, ADR 0066). The holder itself
    /// never forwards: it answers for its own games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRoute {
    pub runner_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_id: Option<String>,
    pub system_id: String,
    pub runner_build: String,
    pub program: String,
    /// The catalog release whose own program a `@korri:native/program`
    /// route starts (ADR 0100). One game may list several such routes, one
    /// per release; launch one by this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
    /// A later release program of the game: its saves stay on this device,
    /// outside the game's save history (ADR 0100, 2026-12-15 amendment).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_saves: bool,
    /// Why this release program cannot start here. The route stays listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    pub warnings: Vec<LaunchWarning>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "runnerId")]
pub enum GameRouteSelection {
    Selected(String),
    Choose,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameRoutes {
    pub game_id: String,
    pub routes: Vec<GameRoute>,
    pub selection: GameRouteSelection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_runner: Option<String>,
    pub system_runners: std::collections::HashMap<String, String>,
    pub revisions: RunnerChoiceRevisions,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectedGameLaunchRequest {
    pub game_id: String,
    pub runner_id: String,
    /// The catalog release whose program to start, when the game has several
    /// (`GameRoute.releaseId`). Only with `@korri:native/program`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<crate::launch_settings::LaunchOverride>,
    /// The label of the device that runs the game, when this device's korrid
    /// must ask that holder (a streamed game, ADR 0066). The holder itself
    /// never forwards: it answers for its own games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SelectedGameLaunch {
    pub session: SessionPrepared,
    pub warnings: Vec<LaunchWarning>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum GameRoutesOutcome {
    Ok(GameRoutes),
    Err(RpcFailure),
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SelectedGameLaunchOutcome {
    Ok(SelectedGameLaunch),
    Err(RpcFailure),
}

pub fn list(
    root: &Path,
    registry: &PluginRegistry,
    game_id: &str,
    person: Option<&str>,
) -> Result<GameRoutes, RpcFailure> {
    let (snapshot, revisions) = settings::runner_choice_snapshot(root).map_err(settings_failure)?;
    let programs: Vec<_> = snapshot
        .library
        .get(game_id)
        .into_iter()
        .flat_map(|game| &game.releases)
        .filter(|release| release.program.is_some())
        .collect();
    // A game whose release programs cannot all run still lists each one.
    let candidates = match resolver::linux_route_candidates(root, &snapshot, registry, game_id) {
        Ok(candidates) => candidates,
        Err(_) if !programs.is_empty() => Vec::new(),
        Err(error) => return Err(crate::route_diagnostic_failure(&error)),
    };
    let selection = match resolver::linux_route_selection(&snapshot, &candidates, None)
        .map_err(|error| crate::route_diagnostic_failure(&error))?
    {
        resolver::LinuxRouteSelection::Selected(id) => GameRouteSelection::Selected(id),
        resolver::LinuxRouteSelection::Choose => GameRouteSelection::Choose,
    };
    // Only the structurally identified stale preference becomes repairable
    // Choose. The saved IDs and revisions below let the caller clear or replace
    // it explicitly; every candidate still has to pass the normal preflight.
    let mut routes = Vec::new();
    let mut system_runners = std::collections::HashMap::new();
    for route in candidates
        .into_iter()
        .filter(|route| route.runner_id != crate::config::library::PROGRAM_RUNNER)
    {
        if let Some(id) = snapshot
            .systems
            .get(&route.system_id)
            .and_then(|system| system.runner.as_ref())
        {
            system_runners.insert(route.system_id.clone(), id.0.clone());
        }
        // ADR 0054: an Android route has no Linux preflight and no program.
        let warnings = if route.linux_runner.is_some() {
            linux_plugin::preflight_route(root, &snapshot, registry, &route, person)
                .map_err(launch_failure)?
        } else {
            Vec::new()
        };
        let package = registry
            .installed_package(&route.runner_id)
            .map_err(|error| {
                unavailable(error.to_string()).with_cause(crate::FailureCause::RunnerNotInstalled)
            })?;
        routes.push(GameRoute {
            release_id: None,
            local_saves: false,
            unavailable: None,
            runner_id: route.runner_id,
            family_id: route.family_id,
            runner_build: package.package.display().to_string(),
            system_id: route.system_id,
            program: route
                .linux_runner
                .map(|runner| runner.program)
                .unwrap_or_default(),
            warnings,
        });
    }
    // ADR 0100: each release program is a route of its own, by its catalog
    // release. One that cannot run here is listed as unavailable.
    for release in programs {
        routes.push(release_program_route(
            root, &snapshot, registry, game_id, release, person,
        ));
    }
    Ok(GameRoutes {
        game_id: game_id.into(),
        routes,
        selection,
        revisions,
        system_runners,
        game_runner: snapshot
            .library
            .get(game_id)
            .and_then(|game| game.runner.as_ref())
            .map(|id| id.0.clone()),
    })
}

/// A release program is chosen only on the device that runs it: a streamed
/// launch, or one this device would forward, refuses a release choice
/// rather than drop it.
pub(crate) fn remote_release_choice(
    request: &SelectedGameLaunchRequest,
    forwards: bool,
) -> Option<RpcFailure> {
    (request.release_id.is_some() && (request.holder.is_some() || forwards)).then(|| {
        unavailable("a release program is chosen only on the device that runs it".into())
            .with_cause(crate::FailureCause::RunnerUnavailable)
    })
}

/// The route of one catalog release's own program. Its failure stays its own.
fn release_program_route(
    root: &Path,
    snapshot: &crate::config::ConfigSnapshot,
    registry: &PluginRegistry,
    game_id: &str,
    release: &crate::config::library::LibraryReleasePayload,
    person: Option<&str>,
) -> GameRoute {
    use crate::config::{library::PROGRAM_RUNNER, release_paths::ReleaseScope};
    let local_saves = snapshot
        .library
        .get(game_id)
        .is_some_and(|game| ReleaseScope::of(game, &release.id.0) != ReleaseScope::Game);
    let checked =
        resolver::resolve_linux_release_route(root, snapshot, registry, game_id, &release.id.0)
            .map_err(|error| crate::route_diagnostic_failure(&error).message)
            .and_then(|route| {
                linux_plugin::preflight_route(root, snapshot, registry, &route, person)
                    .map_err(|error| launch_failure(error).message)
            });
    let (warnings, unavailable) = match checked {
        Ok(warnings) => (warnings, None),
        Err(message) => (Vec::new(), Some(message)),
    };
    GameRoute {
        runner_id: PROGRAM_RUNNER.into(),
        family_id: registry
            .runners()
            .get(PROGRAM_RUNNER)
            .and_then(|runner| runner.family.clone()),
        system_id: release
            .system
            .as_ref()
            .map(|s| s.0.clone())
            .unwrap_or_default(),
        runner_build: registry
            .installed_package(PROGRAM_RUNNER)
            .map(|package| package.package.display().to_string())
            .unwrap_or_default(),
        program: release
            .program
            .as_ref()
            .map(|p| p.0.clone())
            .unwrap_or_default(),
        release_id: Some(release.id.0.clone()),
        local_saves,
        unavailable,
        warnings,
    }
}

pub fn selected_launch(
    root: &Path,
    registry: &PluginRegistry,
    request: &SelectedGameLaunchRequest,
    display: Option<PluginDisplay>,
    person: &str,
) -> Result<linux_plugin::LinuxLaunchSpec, RpcFailure> {
    prepare_launch(
        root,
        registry,
        &request.game_id,
        Some(&request.runner_id),
        request.release_id.as_deref(),
        request.launch.clone(),
        display,
        person,
    )
}

#[cfg(test)]
pub(crate) fn default_launch(
    root: &Path,
    registry: &PluginRegistry,
    game_id: &str,
    display: Option<PluginDisplay>,
    person: &str,
) -> Result<linux_plugin::LinuxLaunchSpec, RpcFailure> {
    prepare_launch(root, registry, game_id, None, None, None, display, person)
}

fn prepare_launch(
    root: &Path,
    registry: &PluginRegistry,
    game_id: &str,
    runner_id: Option<&str>,
    release_id: Option<&str>,
    launch: Option<crate::launch_settings::LaunchOverride>,
    display: Option<PluginDisplay>,
    person: &str,
) -> Result<linux_plugin::LinuxLaunchSpec, RpcFailure> {
    let (snapshot, _) = settings::runner_choice_snapshot(root).map_err(settings_failure)?;
    let route = resolve_choice(root, &snapshot, registry, game_id, runner_id, release_id)?;
    crate::acquisition::require_ready(root, registry, &route)?;
    linux_plugin::launch_route(
        root, &snapshot, registry, &route, launch, display, None, person,
    )
    .map_err(launch_failure)
}

/// The route of a launch: the chosen catalog release's program, the chosen
/// runner, or the game's selection. A chosen release that cannot run here is
/// unavailable; the launch never falls back to another release.
pub(crate) fn resolve_choice(
    root: &Path,
    snapshot: &crate::config::ConfigSnapshot,
    registry: &PluginRegistry,
    game_id: &str,
    runner_id: Option<&str>,
    release_id: Option<&str>,
) -> Result<resolver::ResolvedRoute, RpcFailure> {
    let route = match release_id {
        Some(_) if runner_id.is_some_and(|id| id != crate::config::library::PROGRAM_RUNNER) => {
            return Err(unavailable(format!(
                "a release choice starts its own program, not runner {}",
                runner_id.unwrap_or_default()
            ))
            .with_cause(crate::FailureCause::RunnerUnavailable))
        }
        Some(release_id) => {
            resolver::resolve_linux_release_route(root, snapshot, registry, game_id, release_id)
        }
        None => resolver::resolve_linux_route(root, snapshot, registry, game_id, runner_id),
    };
    route.map_err(|error| crate::route_diagnostic_failure(&error))
}

pub(crate) fn settings_failure(error: settings::SettingsError) -> RpcFailure {
    RpcFailure::new(
        match &error {
            settings::SettingsError::Conflict => "SettingsConflict",
            settings::SettingsError::Invalid(_) => "SettingsInvalid",
            settings::SettingsError::Storage(_) => "SettingsStorageUnavailable",
            settings::SettingsError::Candidate(_) => "LocalConfigReloadFailed",
        },
        error.to_string(),
    )
}

pub(crate) fn unavailable(message: String) -> RpcFailure {
    RpcFailure::new("LocalRouteUnavailable", message)
}

/// A route that resolved but cannot launch keeps the code
/// `LocalRouteUnavailable`; its cause says which situation it is, so a
/// missing file is not reported as a missing runner.
pub(crate) fn launch_failure(error: crate::launcher::LaunchError) -> RpcFailure {
    use crate::launcher::LaunchError;
    use crate::FailureCause::{GameFilesMissing, StorageUnavailable};
    let cause = match &error {
        LaunchError::RomMissing(_) => Some(GameFilesMissing),
        LaunchError::StorageAccess(_) => Some(StorageUnavailable),
        LaunchError::RouteUnavailable(_, cause) => cause.clone(),
        _ => None,
    };
    RpcFailure {
        cause,
        ..unavailable(error.to_string())
    }
}

#[cfg(test)]
mod launch_failure_tests {
    use super::*;
    use crate::{launcher::LaunchError, FailureCause};

    /// A streamed or forwarded launch refuses a release choice; it is never
    /// dropped. A runner choice alone still travels.
    #[test]
    fn a_remote_launch_refuses_a_release_choice() {
        let request = |holder: Option<&str>, release: Option<&str>| SelectedGameLaunchRequest {
            game_id: "super-mario-64".into(),
            runner_id: crate::config::library::PROGRAM_RUNNER.into(),
            release_id: release.map(str::to_owned),
            launch: None,
            holder: holder.map(str::to_owned),
        };
        let render96 = Some("usa-render96ex-f6e9e1b");
        for (holder, forwards) in [(Some("aka"), false), (None, true), (Some("aka"), true)] {
            let failure = remote_release_choice(&request(holder, render96), forwards).unwrap();
            assert_eq!(failure.code, "LocalRouteUnavailable");
            assert_eq!(failure.cause, Some(FailureCause::RunnerUnavailable));
            assert!(remote_release_choice(&request(holder, None), forwards).is_none());
        }
        assert!(remote_release_choice(&request(None, render96), false).is_none());
    }

    /// A route that resolved keeps `LocalRouteUnavailable`, the code the CLI
    /// prints; its cause keeps the situation the launch met.
    #[test]
    fn a_launch_failure_keeps_its_cause() {
        for (error, cause) in [
            (
                LaunchError::RomMissing("the downloaded game is no longer in the cache".into()),
                Some(FailureCause::GameFilesMissing),
            ),
            (
                LaunchError::StorageAccess("storage sd is unavailable".into()),
                Some(FailureCause::StorageUnavailable),
            ),
            (
                LaunchError::RouteUnavailable(
                    "modifier @korri:gamescope is not enabled".into(),
                    Some(FailureCause::LaunchOptionNeedsSetup),
                ),
                Some(FailureCause::LaunchOptionNeedsSetup),
            ),
            (
                LaunchError::RouteUnavailable("native route has no program".into(), None),
                None,
            ),
        ] {
            let message = error.to_string();
            let failure = launch_failure(error);
            assert_eq!(failure.code, "LocalRouteUnavailable");
            assert_eq!(failure.message, message);
            assert_eq!(failure.cause, cause);
        }
    }
}

pub(crate) fn snapshot_diagnostic_failure(
    diagnostic: &crate::config::snapshot::SnapshotDiagnostic,
) -> RpcFailure {
    RpcFailure::new(
        snapshot_diagnostic_code(diagnostic.code),
        diagnostic.message.clone(),
    )
}

fn snapshot_diagnostic_code(code: crate::config::snapshot::SnapshotDiagnosticCode) -> &'static str {
    match code {
        crate::config::snapshot::SnapshotDiagnosticCode::LocalConfigReloadFailed => {
            "LocalConfigReloadFailed"
        }
        crate::config::snapshot::SnapshotDiagnosticCode::LocalConfigUnsupported => {
            "LocalConfigUnsupported"
        }
        crate::config::snapshot::SnapshotDiagnosticCode::LocalConfigUnauthorized => {
            "LocalConfigUnauthorized"
        }
    }
}
