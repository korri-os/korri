//! A plugin's listening and watching sources are configured like a game's
//! runner (ADR 0123, "A plugin is configured like any game"): the plugin's
//! own `settings.describe` schema, values at the device place only. They
//! live in the device place's runner bucket, `host.runners.<plugin id>`,
//! because that is the device-place store that exists; korrid hands them
//! to every listening and watching handler as `settings.plugin`.
use super::*;
use crate::{
    config::{contribution, settings::SettingsError, ConfigSnapshot},
    plugin::PluginRegistry,
};

/// The id a source plugin's settings carry as a runner scope: config reads
/// a bare plugin id as its `default` contribution.
pub(crate) fn scope_id(plugin_id: &str) -> String {
    contribution::full(plugin_id).into_owned()
}

/// The enabled plugin whose sources `scope` names, when it names one.
pub(crate) fn source_plugin<'a>(registry: &'a PluginRegistry, scope: &str) -> Option<&'a str> {
    let (plugin, key) = scope.split_once('/')?;
    (key == contribution::DEFAULT_KEY && registry.declares_sources(plugin))
        .then(|| registry.plugin(plugin).map(|plugin| plugin.id()))
        .flatten()
}

/// The plugin bucket schema of a source plugin, when it describes one.
pub(crate) fn describe(
    registry: &PluginRegistry,
    scope: &str,
) -> Result<Option<crate::launcher::typed_settings::SettingsDescription>, String> {
    let package = registry
        .installed_package(scope)
        .map_err(|e| e.to_string())?;
    let source = crate::script::source::SourceSnapshot::package_plugin(
        &package.package,
        &package.entry,
        &package.sources,
    )?;
    let description = crate::launcher::typed_settings::describe(
        &source,
        scope,
        &package.package.display().to_string(),
    )?;
    Ok(description.schema_available.then_some(description))
}

/// Each source plugin that describes settings, as a device-only entry of
/// the snapshot's runners, with its device values.
pub(super) fn append(
    config: &ConfigSnapshot,
    registry: &PluginRegistry,
    facts: Option<&LaunchDeviceFacts>,
    runners: &mut Vec<LaunchRunnerSnapshot>,
    runner_resolved: &mut Vec<LaunchRunnerResolved>,
    notices: &mut Vec<LaunchNotice>,
) -> Result<(), SettingsError> {
    let mut plugins: Vec<&str> = registry
        .listening_sources()
        .into_iter()
        .chain(registry.watching_sources())
        .map(|(_, owner)| owner)
        .collect();
    plugins.sort_unstable();
    plugins.dedup();
    for plugin in plugins {
        let id = scope_id(plugin);
        if runners.iter().any(|runner| runner.id == id) {
            continue;
        }
        let description = match describe(registry, &id) {
            Ok(Some(description)) => description,
            Ok(None) => continue,
            Err(error) => {
                eprintln!("korrid: settings of source plugin {plugin}: {error}");
                continue;
            }
        };
        let route = super::resolution::runner_settings_context(config, registry, &id, None);
        let mut values = resolve_launch(config, &route, None, facts)?;
        values
            .values
            .values
            .retain(|name, _| name.starts_with("settings."));
        super::resolution::checked_settings(
            registry,
            &id,
            &mut values.runner.settings,
            "settings",
            &mut values.values,
            notices,
            |key| LaunchPath::Setting { key },
        )?;
        super::resolution::runner_defaults(&mut values.values, &description, plugin);
        runner_resolved.push(LaunchRunnerResolved {
            runner_id: id.clone(),
            values: values.values.values,
        });
        runners.push(LaunchRunnerSnapshot {
            id,
            family: None,
            title: registry.plugin_title(plugin).unwrap_or(plugin).into(),
            selected: false,
            choosable: false,
            source: true,
            schema: description.schema,
            revision: description.revision,
            prepare: LaunchRunnerFacts::Unavailable("a source has no launch".into()),
        });
    }
    Ok(())
}

/// The plugin's settings at the device place, as its handlers read them
/// in `settings.plugin`: authored values only, `{}` when there are none.
pub(crate) fn device_values(root: &std::path::Path, plugin_id: &str) -> serde_json::Value {
    let empty = || serde_json::json!({});
    let Ok((config, _)) = crate::config::settings::runner_choice_snapshot(root) else {
        return empty();
    };
    let Some(record) = config
        .host
        .as_ref()
        .and_then(|host| host.place.runners.get(&scope_id(plugin_id)))
    else {
        return empty();
    };
    let mut nested = std::collections::HashMap::new();
    for (path, value) in crate::config::cascade::leaves(&record.settings).0 {
        if let Some(path) = path.strip_prefix("plugin.") {
            use crate::config::cascade::LaunchSettingValue as V;
            if matches!(value, V::Boolean(_) | V::Number(_) | V::String(_)) {
                crate::config::cascade::set_leaf(&mut nested, path, Some(value));
            }
        }
    }
    serde_json::to_value(nested).unwrap_or_else(|_| empty())
}

#[cfg(test)]
#[path = "sources_tests.rs"]
mod tests;
