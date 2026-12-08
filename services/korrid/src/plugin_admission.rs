//! One installed package's admission on its own, as
//! `PluginRegistry::from_installed` runs it for each package. `dev_plugins`
//! runs the same admission on the build side.
use super::{decode_plugin_declaration, script, Plugin, PluginError};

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
) -> Result<Plugin, PluginError> {
    let (namespace, _) = package
        .id
        .split_once(':')
        .ok_or_else(|| PluginError::InvalidPluginId(package.id.clone()))?;
    let declaration: serde_json::Value = serde_json::from_str(json)?;
    crate::plugin_references::validate_files(declaration, &package.files)
        .map_err(PluginError::Evaluation)?;
    let plugin = decode_plugin_declaration(namespace, json)?;
    if plugin.id != package.id {
        return Err(PluginError::InvalidPluginId(package.id.clone()));
    }
    // DEV-ONLY: the dev command resolves exactly the declared programs.
    if namespace == crate::dev_plugins::NAMESPACE
        && !plugin.programs.iter().eq(package.files.keys())
    {
        return Err(PluginError::Evaluation(format!(
            "{} resolved programs do not match its programs export",
            package.id
        )));
    }
    Ok(plugin)
}
