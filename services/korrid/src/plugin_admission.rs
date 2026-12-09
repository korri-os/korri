//! One installed package's admission on its own, as
//! `PluginRegistry::from_installed` runs it for each package. `dev_plugins`
//! runs the same admission on the build side.
use super::{host_platform, normalize_plugin, script, Plugin, PluginDeclaration, PluginError};

/// One installed package's declaration JSON, evaluated from its source
/// inventory.
pub(crate) fn evaluate_package(
    package: &crate::plugin_installation::EnabledPackage,
) -> Result<String, PluginError> {
    let source = script::source::SourceSnapshot::package_plugin(
        &package.package,
        &package.entry,
        &package.sources,
    )
    .map_err(PluginError::Evaluation)?;
    script::eval_plugin_snapshot(&source).map_err(PluginError::Evaluation)
}

/// Admits one installed package's evaluated declaration: its files, its
/// decoded declaration and its id.
pub(crate) fn admit_evaluated(
    package: &crate::plugin_installation::EnabledPackage,
    json: &str,
    owner_placed: bool,
) -> Result<Plugin, PluginError> {
    let (namespace, _) = package
        .id
        .split_once(':')
        .ok_or_else(|| PluginError::InvalidPluginId(package.id.clone()))?;
    let declaration: serde_json::Value = serde_json::from_str(json)?;
    crate::plugin_references::validate_files(declaration, &package.files)
        .map_err(PluginError::Evaluation)?;
    let plugin = decode(namespace, json, host_platform(), owner_placed)?;
    if plugin.id != package.id {
        return Err(PluginError::InvalidPluginId(package.id.clone()));
    }
    Ok(plugin)
}

/// Only korrid supplies provenance; neither JS nor the enabled-packages wire sets it.
pub(super) fn decode(
    namespace: &str,
    json: &str,
    platform: &str,
    owner_placed: bool,
) -> Result<Plugin, PluginError> {
    let value: serde_json::Value = serde_json::from_str(json)?;
    script::reject_derived_ids(&value).map_err(PluginError::Evaluation)?;
    if !owner_placed && (value.get("hosts").is_some() || value.get("credentialHost").is_some()) {
        return Err(PluginError::Evaluation(
            "only an owner-placed folder may declare hosts or credentialHost in JS".into(),
        ));
    }
    let mut declaration: PluginDeclaration = serde_json::from_value(value)?;
    declaration.namespace = namespace.to_owned();
    normalize_plugin(declaration, platform, owner_placed)
}
