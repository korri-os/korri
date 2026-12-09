//! Installed plugins, admitted one by one (issue #680).
//!
//! A plugin that korrid cannot admit is left out with its reason, and so is
//! every plugin that depends on it; the other plugins load. The line between
//! a plugin error and an authority error: everything the plugin host vouches
//! for as a whole (the enabled-packages snapshot's ownership, permissions,
//! size and form, and one entry per plugin id) is the caller's to refuse
//! before this module runs, and a failure there still refuses the whole
//! registry. What a single package's declaration says is the plugin's own:
//! its evaluation, its admission, its own files, and its claims against
//! other plugins.
//!
//! Two plugins that claim the same contributed id, or a group id that is
//! also a system id, are both left out: no plugin wins over another. Rules
//! that `PluginRegistry::new` already merges by plugin-id order (system
//! content rules, groups, the single Steam plugin) are unchanged.
use super::{admit_evaluated, evaluate_package, Plugin, PluginError, PluginRegistry};
use crate::plugin_installation::EnabledPackage;
use std::collections::{BTreeMap, BTreeSet};

/// A package and the result of its own admission.
pub struct Candidate {
    package: EnabledPackage,
    plugin: Result<Plugin, String>,
}

impl Candidate {
    pub fn id(&self) -> &str {
        &self.package.id
    }
}

/// Evaluates and admits each package on its own. A failure here belongs to
/// that package. Two packages with one id is a broken snapshot, not a broken
/// plugin, and refuses the whole list.
pub fn candidates(
    packages: Vec<EnabledPackage>,
    owner_placed: impl Fn(&str) -> bool,
) -> Result<Vec<Candidate>, PluginError> {
    let mut ids = BTreeSet::new();
    for package in &packages {
        if !ids.insert(package.id.clone()) {
            return Err(PluginError::DuplicatePluginId(package.id.clone()));
        }
    }
    Ok(packages
        .into_iter()
        .map(|package| {
            let plugin = evaluate_package(&package)
                .and_then(|json| admit_evaluated(&package, &json, owner_placed(&package.id)))
                .map_err(|error| error.to_string());
            Candidate { package, plugin }
        })
        .collect())
}

/// The registry of every candidate that can load, and each plugin left out
/// with its reason, by plugin id. Only an error that names no plugin
/// refuses the whole registry, as before.
pub fn registry(
    candidates: &[&Candidate],
) -> Result<(PluginRegistry, BTreeMap<String, String>), PluginError> {
    let mut left_out: BTreeMap<String, String> = candidates
        .iter()
        .filter_map(|c| {
            c.plugin
                .as_ref()
                .err()
                .map(|e| (c.id().to_owned(), e.clone()))
        })
        .collect();
    leave_out_dependents(candidates, &mut left_out);
    leave_out_conflicts(candidates, &mut left_out);
    loop {
        leave_out_dependents(candidates, &mut left_out);
        let kept: Vec<&Candidate> = candidates
            .iter()
            .copied()
            .filter(|c| !left_out.contains_key(c.id()))
            .collect();
        match assemble(&kept) {
            Ok(registry) => return Ok((registry, left_out)),
            Err((Some(owner), error)) if kept.iter().any(|c| c.id() == owner) => {
                left_out.insert(owner, error.to_string());
            }
            Err((_, error)) => return Err(error),
        }
    }
}

/// `PluginRegistry::new` and the own-file checks, with the plugin an error
/// belongs to when it names one.
fn assemble(kept: &[&Candidate]) -> Result<PluginRegistry, (Option<String>, PluginError)> {
    let plugins = kept
        .iter()
        .filter_map(|c| c.plugin.as_ref().ok().cloned())
        .collect();
    let ids = kept.iter().map(|c| c.id().to_owned());
    let mut registry = PluginRegistry::new(plugins, ids).map_err(|error| {
        let owner = match &error {
            PluginError::InvalidContribution { record_id, .. } => {
                record_id.split_once('/').map(|(owner, _)| owner.to_owned())
            }
            _ => None,
        };
        (owner, error)
    })?;
    registry.installed = kept
        .iter()
        .map(|c| (c.id().to_owned(), c.package.clone()))
        .collect();
    registry
        .check_own_files()
        .map_err(|(contribution, error)| {
            let owner = contribution
                .split_once('/')
                .map(|(owner, _)| owner.to_owned());
            (owner, error)
        })?;
    Ok(registry)
}

impl PluginRegistry {
    /// Each runner's program and core, and each declared game's package
    /// file, come from its own installed package. The error names the
    /// contribution.
    pub(super) fn check_own_files(&self) -> Result<(), (String, PluginError)> {
        let own = |id: &str, key: &str| {
            self.installed_file(id, key)
                .map(|_| ())
                .map_err(|error| (id.to_owned(), error))
        };
        for runner in self.runners.values() {
            if let Some(program) = &runner.program {
                own(&runner.id, program)?;
                if let Some(core) = &runner.core {
                    own(&runner.id, core)?;
                }
            }
        }
        for (id, game) in self.declared_games() {
            for release in game.releases.values() {
                if let Some(super::DeclaredReleaseFile::Package(file)) = &release.file {
                    own(id, &file.package_file)?;
                }
            }
        }
        Ok(())
    }
}

/// Leaves out, transitively, each plugin whose package requires a left-out
/// package, or whose declared game names an artifact of a left-out plugin.
/// A runner that names a left-out plugin's artifact is not here:
/// `PluginRegistry::new` already turns only that runner off.
fn leave_out_dependents(candidates: &[&Candidate], left_out: &mut BTreeMap<String, String>) {
    loop {
        let mut found = Vec::new();
        for candidate in candidates
            .iter()
            .copied()
            .filter(|c| !left_out.contains_key(c.id()))
        {
            if let Some(reason) = depends_on_left_out(candidate, candidates, left_out) {
                found.push((candidate.id().to_owned(), reason));
            }
        }
        if found.is_empty() {
            return;
        }
        left_out.extend(found);
    }
}

fn depends_on_left_out(
    candidate: &Candidate,
    candidates: &[&Candidate],
    left_out: &BTreeMap<String, String>,
) -> Option<String> {
    let out = |c: &&&Candidate| left_out.contains_key(c.id());
    for required in &candidate.package.requires {
        if let Some(dependency) = candidates
            .iter()
            .filter(out)
            .find(|c| &c.package.package == required)
        {
            return Some(format!(
                "it requires {}, which is left out",
                dependency.id()
            ));
        }
    }
    let plugin = candidate.plugin.as_ref().ok()?;
    for (game, declared) in &plugin.declared_games {
        for artifact in declared.releases.values().flat_map(|r| &r.artifacts) {
            if let Some(provider) = candidates.iter().filter(out).find(|c| {
                c.plugin
                    .as_ref()
                    .is_ok_and(|p| p.artifacts.values().any(|a| &a.id == artifact))
            }) {
                return Some(format!(
                    "game {game} needs artifact {artifact} from {}, which is left out",
                    provider.id()
                ));
            }
        }
    }
    None
}

/// The ids `PluginRegistry::new` keeps unique across plugins, and the group
/// ids that must not also be system ids. Every plugin in a clash is left
/// out. Runner, system and transport ids carry their plugin id, so they
/// cannot clash between plugins.
fn leave_out_conflicts(candidates: &[&Candidate], left_out: &mut BTreeMap<String, String>) {
    let mut claims: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    let mut systems: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let kept = candidates
        .iter()
        .filter(|c| !left_out.contains_key(c.id()))
        .filter_map(|c| c.plugin.as_ref().ok());
    for plugin in kept.clone() {
        let ids = (plugin.providers.keys().map(|id| ("provider", id)))
            .chain(plugin.families.values().map(|r| ("family", &r.id)))
            .chain(plugin.artifacts.values().map(|r| ("artifact", &r.id)))
            .chain(plugin.modifiers.values().map(|r| ("modifier", &r.id)))
            .chain(plugin.session_controls.values().map(|r| ("control", &r.id)));
        for (kind, id) in ids {
            claims
                .entry((kind, id.as_str()))
                .or_default()
                .push(plugin.id.as_str());
        }
        for system in plugin.systems.values() {
            systems
                .entry(system.id.as_str())
                .or_default()
                .push(plugin.id.as_str());
        }
    }
    for plugin in kept {
        for group in plugin.groups.values() {
            if let Some(declarers) = systems.get(group.id.as_str()) {
                let entry = claims
                    .entry(("group or system", group.id.as_str()))
                    .or_default();
                entry.push(plugin.id.as_str());
                entry.extend(declarers.iter().copied());
            }
        }
    }
    let mut found = BTreeMap::new();
    for ((kind, id), plugins) in claims.into_iter().filter(|(_, p)| p.len() > 1) {
        let all: BTreeSet<&str> = plugins.into_iter().collect();
        for plugin in &all {
            let others: Vec<&str> = all.iter().copied().filter(|p| p != plugin).collect();
            let reason = if others.is_empty() {
                format!("it declares {kind} id {id} more than once")
            } else {
                format!("{kind} id {id} is also declared by {}", others.join(", "))
            };
            found.entry(plugin.to_string()).or_insert(reason);
        }
    }
    left_out.extend(found);
}
