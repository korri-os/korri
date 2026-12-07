//! Enablement policy for device-local plugins.
//!
//! Every plugin reaches korrid the same way: installed as a package and read
//! from the installation record. korrid compiles no plugin source into itself,
//! so no publisher holds a registration route a stranger cannot use.

use crate::plugin::{PluginError, PluginRegistry};

#[derive(Clone)]
pub enum RegistrySource {
    Installed,
    Selected(std::sync::Arc<PluginRegistry>),
}

impl RegistrySource {
    pub fn registry(&self) -> Result<PluginRegistry, PluginError> {
        match self {
            Self::Installed => installed_registry(),
            Self::Selected(registry) => Ok((**registry).clone()),
        }
    }
}

pub fn installed_registry() -> Result<PluginRegistry, PluginError> {
    let installed = crate::plugin_installation::read().map_err(PluginError::Evaluation)?;
    with_dev_plugins(installed, crate::dev_plugins::packages())
}

/// DEV-ONLY: the dev plugins join the installed ones (`dev_plugins`). When
/// they cannot load together, the installed plugins load alone, exactly as
/// without a dev folder.
fn with_dev_plugins(
    installed: Vec<crate::plugin_installation::EnabledPackage>,
    dev: Vec<crate::plugin_installation::EnabledPackage>,
) -> Result<PluginRegistry, PluginError> {
    if dev.is_empty() {
        return PluginRegistry::from_installed(installed);
    }
    let mut all = installed.clone();
    all.extend(dev);
    PluginRegistry::from_installed(all).or_else(|error| {
        eprintln!("korrid dev plugins: left out: {error}");
        PluginRegistry::from_installed(installed)
    })
}

#[cfg(test)]
mod tests {
    use crate::plugin_installation::EnabledPackage;

    fn package(root: &std::path::Path, id: &str, source: &str) -> EnabledPackage {
        let folder = root.join(id.replace([':', '@'], "_"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("plugin.ts"), source).unwrap();
        EnabledPackage {
            id: id.into(),
            package: folder,
            files: Default::default(),
            entry: "plugin.ts".into(),
            sources: vec!["plugin.ts".into()],
            requires: vec![],
            hosts: vec![],
            credential_host: None,
            credential_token_url: None,
        }
    }

    #[test]
    fn a_dev_plugin_that_cannot_join_leaves_the_installed_plugins_unchanged() {
        let root = tempfile::Builder::new()
            .prefix("dev-policy-")
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap();
        let installed = || {
            vec![package(
                root.path(),
                "@korri:game",
                "export const name = 'game'",
            )]
        };
        let good = package(root.path(), "@dev:other", "export const name = 'other'");
        let registry = super::with_dev_plugins(installed(), vec![good]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@dev:other", "@korri:game"]);
        // A declaration that fails to load: the installed set alone.
        let broken = package(root.path(), "@dev:broken", "export const name = 'wrong'");
        let registry = super::with_dev_plugins(installed(), vec![broken]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@korri:game"]);
    }
}
