use super::{
    plugin_launch::{
        LaunchComposition, PersistentPreparation, PluginDisplay, PluginLaunchInput,
        PluginLaunchOverrides, ResolvedLaunchModifier,
    },
    LaunchError,
};
use crate::{
    config::{
        release_paths::{GameFile, ReleaseScope},
        resolver::ResolvedRoute,
        storage, ConfigSnapshot,
    },
    plugin::PluginRegistry,
};
use std::path::{Path, PathBuf};

#[cfg(test)]
#[path = "release_program_tests.rs"]
mod release_program_tests;
#[cfg(test)]
#[path = "linux_plugin_tests.rs"]
mod tests;

#[derive(Clone, Debug)]
pub struct LinuxLaunchSpec {
    pub command: Vec<String>,
    pub warnings: Vec<super::typed_settings::LaunchWarning>,
}

enum RouteInspection {
    Unowned(Vec<super::typed_settings::LaunchWarning>),
    Owned(LinuxLaunchSpec),
}

/// Whether an inspection prepares a launch or only reads the route's plan.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Launch,
    /// Nothing starts, so a release program's display tokens stay as written
    /// and need no display fact (issue #718).
    Read,
}

/// Read owner-independent route facts without inventing an account or save root.
/// When an owner exists, also ask the runner about its person-specific runtime.
pub fn preflight_route(
    root: &Path,
    snapshot: &ConfigSnapshot,
    registry: &PluginRegistry,
    route: &ResolvedRoute,
    person: Option<&str>,
) -> Result<Vec<super::typed_settings::LaunchWarning>, LaunchError> {
    match inspect_route(
        root,
        snapshot,
        registry,
        route,
        None,
        None,
        None,
        person,
        None,
        Purpose::Read,
    )? {
        RouteInspection::Unowned(warnings) => Ok(warnings),
        RouteInspection::Owned(launch) => Ok(launch.warnings),
    }
}

/// The plan a launch of `route` would prepare for `person`, for a read that
/// starts nothing (the save declaration). It needs no display: a release
/// program's display tokens stay as written.
pub fn read_route(
    root: &Path,
    snapshot: &ConfigSnapshot,
    registry: &PluginRegistry,
    route: &ResolvedRoute,
    person: &str,
) -> Result<LinuxLaunchSpec, LaunchError> {
    match inspect_route(
        root,
        snapshot,
        registry,
        route,
        None,
        None,
        None,
        Some(person),
        None,
        Purpose::Read,
    )? {
        RouteInspection::Owned(launch) => Ok(launch),
        RouteInspection::Unowned(_) => unreachable!("read_route supplied an owner"),
    }
}

/// Prepare native launch argv. Confirm an eligible viewer output mode before
/// composing the plan; Korri owns materialization and process/session lifecycle.
#[allow(clippy::too_many_arguments)]
pub fn launch_route(
    root: &Path,
    snapshot: &ConfigSnapshot,
    registry: &PluginRegistry,
    route: &ResolvedRoute,
    launch: Option<crate::launch_settings::LaunchOverride>,
    display: Option<PluginDisplay>,
    viewer_display: Option<PluginDisplay>,
    person: &str,
) -> Result<LinuxLaunchSpec, LaunchError> {
    launch_route_on(
        root,
        snapshot,
        registry,
        route,
        launch,
        display,
        viewer_display,
        person,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn launch_route_on(
    root: &Path,
    snapshot: &ConfigSnapshot,
    registry: &PluginRegistry,
    route: &ResolvedRoute,
    launch: Option<crate::launch_settings::LaunchOverride>,
    display: Option<PluginDisplay>,
    viewer_display: Option<PluginDisplay>,
    person: &str,
    displays: Option<Vec<crate::host::display_placement::Display>>,
) -> Result<LinuxLaunchSpec, LaunchError> {
    match inspect_route(
        root,
        snapshot,
        registry,
        route,
        launch,
        display,
        viewer_display,
        Some(person),
        displays,
        Purpose::Launch,
    )? {
        RouteInspection::Owned(launch) => Ok(launch),
        RouteInspection::Unowned(_) => unreachable!("launch_route supplied an owner"),
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_route(
    root: &Path,
    snapshot: &ConfigSnapshot,
    registry: &PluginRegistry,
    route: &ResolvedRoute,
    launch: Option<crate::launch_settings::LaunchOverride>,
    display: Option<PluginDisplay>,
    viewer_display: Option<PluginDisplay>,
    person: Option<&str>,
    displays: Option<Vec<crate::host::display_placement::Display>>,
    purpose: Purpose,
) -> Result<RouteInspection, LaunchError> {
    use crate::FailureCause::{
        LaunchOptionNeedsSetup, LaunchSettingsInvalid, RunnerNotInstalled, RunnerRefused,
    };
    let error = |message| LaunchError::RouteUnavailable(message, None);
    let because = |cause: crate::FailureCause| {
        move |message: String| LaunchError::RouteUnavailable(message, Some(cause.clone()))
    };
    // The route must still name a native runner this registry admits.
    let runner = registry
        .native_runner(&route.runner_id)
        .map_err(|e| because(RunnerNotInstalled)(e.to_string()))?;
    let package = registry
        .installed_package(&route.runner_id)
        .map_err(|e| because(RunnerNotInstalled)(e.to_string()))?;
    // A missing required plugin refuses here, before the runner is asked
    // anything and before anything runs.
    let files = registry
        .launch_files(&route.runner_id)
        .map_err(|e| because(RunnerNotInstalled)(e.to_string()))?;
    let native = route
        .linux_runner
        .as_ref()
        .ok_or_else(|| error("native route has no program".into()))?;
    let release = runner
        .takes_release_program()
        .then(|| release_program(snapshot, route, &native.program))
        .transpose()
        .map_err(because(RunnerNotInstalled))?;
    let (game_file, provider_ref) = route_content(root, snapshot, registry, route)?;
    let content_path = game_file
        .as_ref()
        .map(|file| file.path.display().to_string());
    let mut resolved =
        crate::launch_settings::resolve_launch(snapshot, route, launch.as_ref(), None)
            .map_err(|e| because(LaunchSettingsInvalid)(e.to_string()))?;
    let folded = &mut resolved.runner;
    let build = package.package.display().to_string();
    // Ask before starting anything. Only error paths are removed; the authored
    // file remains unchanged and every diagnostic keeps its setting path.
    let source = crate::script::source::SourceSnapshot::package_plugin(
        &package.package,
        &package.entry,
        &package.sources,
    )
    .map_err(error)?;
    if !crate::script::has_plugin_operation_snapshot(&source, crate::script::LAUNCH_PREPARE)
        .map_err(error)?
    {
        // Native overrides still require a callback. Shared values can be
        // skipped with warnings below, even by a runner with no callback.
        super::plugin_launch::validate_default_launch(
            &route.runner_id,
            content_path.as_deref(),
            provider_ref.as_deref(),
            Some(&PluginLaunchOverrides {
                settings: folded
                    .settings
                    .iter()
                    .filter(|(key, _)| key.as_str() == "plugin")
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
                config: folded.config.clone(),
            }),
        )
        .map_err(error)?;
    }
    let runner_check = super::typed_settings::validate_runner(
        &source,
        &mut folded.settings,
        &route.runner_id,
        &build,
    )
    .map_err(because(LaunchSettingsInvalid))?;
    let mut warnings = runner_check.warnings;
    warnings.extend(resolved.notices.iter().filter_map(|notice| match notice {
        crate::launch_settings::LaunchNotice::SettingSkipped { path, message, .. } => {
            let (setting, id) = match path {
                crate::launch_settings::LaunchPath::Setting { key } => (key, &route.runner_id),
                crate::launch_settings::LaunchPath::ModifierSetting { id, key }
                | crate::launch_settings::LaunchPath::ServiceSetting { id, key } => (key, id),
                _ => return None,
            };
            Some(super::typed_settings::LaunchWarning {
                setting: setting.clone(),
                runner_id: id.clone(),
                build: registry
                    .installed_package(id)
                    .map(|p| p.package.display().to_string())
                    .unwrap_or_default(),
                message: message.clone(),
            })
        }
        _ => None,
    }));
    let displays = displays
        .map(Ok)
        .unwrap_or_else(crate::host::display_placement::configured_displays)
        .map_err(because(LaunchSettingsInvalid))?;
    let mut placement = if displays.is_empty() {
        None
    } else {
        Some(
            crate::host::display_placement::choose(
                registry
                    .systems()
                    .values()
                    .find(|system| system.id == route.system_id),
                registry.runners().get(&route.runner_id).ok_or_else(|| {
                    because(RunnerNotInstalled)("runner declaration missing".into())
                })?,
                &displays,
            )
            .map_err(because(LaunchSettingsInvalid))?,
        )
    };
    let shaped = if let Some(placement) = placement.as_mut() {
        let control = crate::host::configured_compositor();
        match crate::host::display_placement::apply_client_shape(
            control.as_deref(),
            &displays,
            placement,
            viewer_display.as_ref(),
        ) {
            Ok(size) => {
                // One line per viewer launch: what the viewer asked for and
                // what the display became. Declaration reads (saves, netplay,
                // settings) carry no viewer and stay silent.
                if let Some(requested) = viewer_display.as_ref() {
                    eprintln!(
                        "korrid: viewer display: requested={}x{} shaped={}",
                        requested.width,
                        requested.height,
                        size.as_ref()
                            .map(|d| format!("{}x{}", d.width, d.height))
                            .unwrap_or_else(|| "unchanged".into()),
                    );
                }
                size
            }
            Err(message) => {
                eprintln!("korrid: viewer display: shaping refused: {message}");
                warnings.push(super::typed_settings::LaunchWarning {
                    setting: "viewerDisplay".into(),
                    runner_id: route.runner_id.clone(),
                    build: build.clone(),
                    message,
                });
                // A custom mode was not confirmed. Use configured geometry,
                // never an unconfirmed live output from before preparation.
                Some(PluginDisplay {
                    width: placement.width,
                    height: placement.height,
                })
            }
        }
    } else {
        None
    };
    let display = shaped.or_else(|| {
        placement
            .as_ref()
            .filter(|_| displays.len() > 1)
            .map(|p| PluginDisplay {
                width: p.width,
                height: p.height,
            })
            .or(display)
    });
    let mut composition = LaunchComposition {
        placement: placement.clone(),
        display,
        env: resolved.env.clone(),
        args: resolved.args.clone(),
        without_bubblewrap: !super::bubblewrap::wraps(Some(&route.runner_id), resolved.bubblewrap),
        shared_settings: runner_check.untranslated,
        ..Default::default()
    };
    let resolve_modifiers = |records: &mut crate::config::modifiers::ModifierConfigs,
                             warnings: &mut Vec<super::typed_settings::LaunchWarning>|
     -> Result<Vec<ResolvedLaunchModifier>, LaunchError> {
        let mut modifiers = Vec::new();
        for (id, record) in records.iter_mut() {
            if record.enabled != Some(true) {
                continue;
            }
            registry
                .enabled_modifier(id)
                .map_err(|e| because(LaunchOptionNeedsSetup)(e.to_string()))?;
            let modifier_package = registry
                .installed_package(id)
                .map_err(|e| because(LaunchOptionNeedsSetup)(e.to_string()))?;
            let modifier_source = crate::script::source::SourceSnapshot::package_plugin(
                &modifier_package.package,
                &modifier_package.entry,
                &modifier_package.sources,
            )
            .map_err(because(LaunchOptionNeedsSetup))?;
            warnings.extend(
                super::typed_settings::validate(
                    &modifier_source,
                    &mut record.settings,
                    id,
                    &modifier_package.package.display().to_string(),
                )
                .map_err(because(LaunchOptionNeedsSetup))?
                .warnings,
            );
            modifiers.push(ResolvedLaunchModifier {
                display_change: registry
                    .modifiers()
                    .get(id)
                    .and_then(|modifier| modifier.display_change.clone()),
                modifier_id: id.clone(),
                manifest: modifier_package.package.join("manifest.json"),
                entry: modifier_package.entry.clone(),
                settings: record.settings.clone(),
                config: record.config.clone().unwrap_or_default(),
            });
        }
        Ok(modifiers)
    };
    composition.modifiers = resolve_modifiers(&mut resolved.modifiers, &mut warnings)?;
    if launch.as_ref().is_some_and(|value| {
        !value.settings.is_empty() || !value.plugin.is_empty() || !value.modifiers.is_empty()
    }) {
        let mut persistent = crate::launch_settings::resolve_launch(snapshot, route, None, None)
            .map_err(|e| because(LaunchSettingsInvalid)(e.to_string()))?;
        let persistent_check = super::typed_settings::validate_runner(
            &source,
            &mut persistent.runner.settings,
            &route.runner_id,
            &build,
        )
        .map_err(because(LaunchSettingsInvalid))?;
        composition.persistent = Some(PersistentPreparation {
            settings: persistent.runner.settings,
            modifiers: resolve_modifiers(&mut persistent.modifiers, &mut Vec::new())?,
            shared_settings: persistent_check.untranslated,
        });
    }
    let service_id = crate::launch_settings::resolution::SUNSHINE;
    if let Ok(package) = registry.installed_package(service_id) {
        let service_source = crate::script::source::SourceSnapshot::package_plugin(
            &package.package,
            &package.entry,
            &package.sources,
        )
        .map_err(error)?;
        let settings = resolved
            .services
            .get(service_id)
            .map(|s| s.settings.clone())
            .unwrap_or_default();
        let (args, service_warnings) = super::typed_settings::render(
            &service_source,
            service_id,
            &settings,
            None,
            &package.package.display().to_string(),
        )
        .map_err(error)?;
        warnings.extend(service_warnings);
        composition.sunshine_args = Some(args);
    }
    let Some(person) = person else {
        return Ok(RouteInspection::Unowned(warnings));
    };
    // ADR 0102: an engine adapter among the modifiers may apply a shared
    // value the runner does not support. Preparation shows the runner's
    // warning for it only when no modifier applied it.
    if !composition.modifiers.is_empty() {
        let deferred: std::collections::BTreeSet<&str> = runner_check
            .untranslated_warnings
            .iter()
            .map(|warning| warning.setting.as_str())
            .collect();
        warnings.retain(|warning| {
            !(warning.runner_id == route.runner_id
                && deferred.contains(warning.setting.as_str())
                && warning.message == format!("not supported by {}", route.runner_id))
        });
        composition.pending_warnings = runner_check.untranslated_warnings;
    }
    let account_root = crate::saves::account_root(root, person).map_err(error)?;
    let (layout, save_locations, paths) = release_layout(
        snapshot,
        route,
        release,
        &account_root,
        Path::new(&native.program),
        game_file,
        &mut composition,
    )
    .map_err(error)?;
    let save_root = layout.saves.clone();
    // A save location is a whole folder. Settings often are one file (ICO's
    // config.toml); `config` names a folder until the save store syncs files.
    if let Some(file) = save_locations.iter().find(|l| Path::new(&l.path).is_file()) {
        return Err(error(format!(
            "paths {} names a file; {} must name a folder",
            file.key,
            file.key.split(':').next().unwrap_or(&file.key)
        )));
    }
    if release.is_some() {
        use crate::config::release_paths::DisplayFact;
        let facts = crate::config::release_paths::Facts {
            layout: &layout,
            display: match purpose {
                Purpose::Launch => {
                    DisplayFact::Launch(composition.display.as_ref().map(|d| (d.width, d.height)))
                }
                Purpose::Read => DisplayFact::Read,
            },
        };
        expand_place_values(&mut composition, &facts).map_err(error)?;
    }
    let settings = folded.settings.clone();
    let input = PluginLaunchInput {
        display: composition.display.clone(),
        netplay: None,
        layout: placement.and_then(|p| p.layout),
        runner_id: route.runner_id.clone(),
        family_id: route.family_id.clone(),
        program: native.program.clone(),
        core_path: route.core_path.clone(),
        content_path,
        provider_ref,
        account_root: account_root.display().to_string(),
        save_root: save_root.display().to_string(),
        cache_root: root.join("cache").display().to_string(),
        files: files
            .into_iter()
            .map(|(key, path)| (key, path.display().to_string()))
            .collect(),
        artifacts: crate::acquisition::launch_artifacts(root, registry, &route.runner_id)
            .map_err(|failure| error(failure.message))?,
        overrides: Some(PluginLaunchOverrides {
            settings,
            config: folded.config.clone(),
        }),
        android_package: None,
        save_locations,
        paths,
    };
    if crate::steam_engine::is_engine_runner(&route.runner_id) {
        composition.steam_engine = Some(
            crate::steam_engine::launch_plan(
                registry,
                &route.runner_id,
                &input.artifacts,
                &account_root,
                crate::steam_engine::device_title(snapshot).as_deref(),
            )
            .map_err(error)?,
        );
    }
    // Ask the runner whether it can start this target. A runner whose runtime is
    // its own package declares no runtime and proceeds. One that needs
    // something else refuses here, before korrid spawns anything.
    if let Some(refusal) = super::runtime::resolve(&source, &input)
        .map_err(error)?
        .refusal()
    {
        return Err(because(RunnerRefused)(refusal));
    }
    Ok(RouteInspection::Owned(LinuxLaunchSpec {
        warnings,
        command: vec![
            std::env::current_exe()
                .map_err(|error_value| error(error_value.to_string()))?
                .display()
                .to_string(),
            "plugin-prepare".into(),
            package.package.join(&package.entry).display().to_string(),
            serde_json::to_string(&input).map_err(|error_value| error(error_value.to_string()))?,
            serde_json::to_string(&composition)
                .map_err(|error_value| error(error_value.to_string()))?,
            route.release_id.clone(),
        ],
    }))
}

/// The game's file for `route`, with the root of the storage that holds it,
/// or its provider reference: a route has one target. A file that is gone
/// refuses with `RomMissing`.
pub(crate) fn route_content(
    root: &Path,
    snapshot: &ConfigSnapshot,
    registry: &PluginRegistry,
    route: &ResolvedRoute,
) -> Result<(Option<GameFile>, Option<String>), LaunchError> {
    use crate::FailureCause::StorageUnavailable;
    let error = |message| LaunchError::RouteUnavailable(message, None);
    let because = |cause: crate::FailureCause| {
        move |message: String| LaunchError::RouteUnavailable(message, Some(cause.clone()))
    };
    // A file korrid keeps itself is in no storage folder.
    let kept = |path: PathBuf| GameFile {
        path,
        storage_root: None,
    };
    Ok(
        match (
            &route.file_target,
            &route.provider_target,
            &route.artifact_target,
            &route.package_target,
            &route.cache_target,
        ) {
            (Some(target), None, None, None, None) => {
                let content =
                    storage::resolve_file_target(root, snapshot, target).map_err(|storage| {
                        if storage.is_missing_target() {
                            LaunchError::RomMissing(storage.to_string())
                        } else if storage.is_storage_access() {
                            LaunchError::StorageAccess(storage.to_string())
                        } else {
                            because(StorageUnavailable)(storage.to_string())
                        }
                    })?;
                let file = GameFile {
                    path: content.path,
                    storage_root: Some(content.authorized_root),
                };
                (Some(file), None)
            }
            (None, Some(target), None, None, None) => (None, Some(target.provider_ref.clone())),
            (None, None, Some(target), None, None) => (
                Some(kept(
                    crate::acquisition::artifact_content_path(root, registry, target)
                        .map_err(|failure| error(failure.message))?,
                )),
                None,
            ),
            (None, None, None, Some(target), None) => (
                Some(kept(
                    crate::config::resolver::package_content_path(registry, target)
                        .map_err(|cause| error(cause.to_string()))?,
                )),
                None,
            ),
            // ADR 0016: a provider download in korrid's cache.
            (None, None, None, None, Some(path)) => {
                if !path.is_file() {
                    return Err(LaunchError::RomMissing(
                        "the downloaded game is no longer in the cache".into(),
                    ));
                }
                (Some(kept(path.clone())), None)
            }
            _ => return Err(error(
                "native route must have one file, provider, artifact, package or download target"
                    .into(),
            )),
        },
    )
}

/// ADR 0100: the folders of a launch, and of a release program the save
/// locations and folders its `paths` name. A later release program of the
/// game has folders of its own, and its saves stay out of the game's save
/// history (2026-12-15 amendment).
fn release_layout(
    snapshot: &ConfigSnapshot,
    route: &ResolvedRoute,
    release: Option<&crate::config::library::LibraryReleasePayload>,
    account_root: &Path,
    program: &Path,
    game_file: Option<GameFile>,
    composition: &mut LaunchComposition,
) -> Result<
    (
        crate::config::release_paths::Layout,
        Vec<crate::saves::types::SaveLocation>,
        Option<crate::config::release_paths::ProgramPaths>,
    ),
    String,
> {
    let scope = match (release, snapshot.library.get(&route.playable_id)) {
        (Some(release), Some(game)) => {
            ReleaseScope::for_launch(game, &route.playable_id, &release.id.0, account_root)?
        }
        _ => ReleaseScope::Game,
    };
    composition.local_saves = matches!(scope, ReleaseScope::Release(_));
    composition.catalog_release_id = release.map(|release| release.id.0.clone());
    let layout = crate::config::release_paths::Layout::for_release(
        account_root,
        &route.playable_id,
        &scope,
        program,
        game_file,
    );
    let Some(release) = release else {
        return Ok((layout, Vec::new(), None));
    };
    let (locations, paths) = release.paths.clone().unwrap_or_default().resolve(&layout)?;
    Ok((layout, locations, Some(paths)))
}

/// ADR 0100: a launch through `@korri:native/program` replaces the tokens in
/// its place `args` and `env`. The program gets exactly the `args` and `env`
/// the entry writes (owner decision 2026-12-11): korrid adds no game file
/// argument, so an entry that wants it writes `{content}` itself.
fn expand_place_values(
    composition: &mut LaunchComposition,
    facts: &crate::config::release_paths::Facts,
) -> Result<(), String> {
    use crate::config::release_paths::expand_value;
    composition.replace_args = true;
    let args = &mut composition.args;
    for (list, values) in [("prepend", &mut args.prepend), ("append", &mut args.append)] {
        for (index, value) in values.iter_mut().enumerate() {
            *value = expand_value(&format!("args.{list}[{index}]"), value, facts)?;
        }
    }
    for (key, value) in composition.env.iter_mut() {
        if let Some(value) = value {
            *value = expand_value(&format!("env.{key}"), value, facts)?;
        }
    }
    Ok(())
}

/// ADR 0100: the library release whose own program this route starts. The
/// program must exist and be executable; korrid refuses with the reason.
fn release_program<'a>(
    snapshot: &'a ConfigSnapshot,
    route: &ResolvedRoute,
    program: &str,
) -> Result<&'a crate::config::library::LibraryReleasePayload, String> {
    use std::os::unix::fs::PermissionsExt;
    let release = snapshot.library.get(&route.playable_id).and_then(|game| {
        game.releases.iter().find(|release| {
            release.id.0 == route.catalog_release_id
                && release.program.as_ref().is_some_and(|p| p.0 == program)
        })
    });
    let Some(release) = release else {
        return Err(format!(
            "release {} names no program for {}",
            route.catalog_release_id, route.runner_id
        ));
    };
    match std::fs::metadata(program) {
        Ok(metadata) if metadata.is_file() && metadata.permissions().mode() & 0o111 != 0 => {
            Ok(release)
        }
        Ok(_) => Err(format!("program {program} is not an executable file")),
        Err(cause) => Err(format!("program {program} is unavailable: {cause}")),
    }
}

/// Evaluate the same effect-free preparation used by the game handoff.
/// The command is the LinuxLaunchSpec command built for this exact launch.
pub fn resolved_plan_environment_changes(command: &[String]) -> Result<PlanEnvironment, String> {
    // Preparation includes layer environment and modifier composition. It is the
    // exact plan that plugin-launch executes, never a second hook-only merge.
    let plan = super::plugin_launch::prepared_plan(command)?;
    // Game units inherit their explicit HostConfig baseline, not korrid's
    // process environment. The host merges these changes over that baseline.
    Ok(PlanEnvironment {
        values: plan.env.into_iter().collect(),
        unset: plan.env_unset,
    })
}

#[derive(Clone, Debug, Default)]
pub struct PlanEnvironment {
    pub values: std::collections::BTreeMap<String, String>,
    pub unset: Vec<String>,
}
