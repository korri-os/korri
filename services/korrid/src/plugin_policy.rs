//! Enablement policy for device-local plugins.
//!
//! Every plugin reaches korrid the same way: installed as a package and read
//! from the installation record. korrid compiles no plugin source into itself,
//! so no publisher holds a registration route a stranger cannot use.

use crate::plugin::{installed_admission as admission, PluginError, PluginRegistry};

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

/// The installed plugins that load, the product plugin folders (ADR 0107,
/// `dev_plugins::PRODUCT_DIRECTORY`), plus the dev plugins. A plugin korrid
/// cannot admit is left out with a journal line, with every plugin that
/// depends on it (`plugin_installed_admission.rs`). The enabled-packages
/// snapshot is the plugin host's authority over what is installed: when
/// korrid cannot trust or read it, no plugin loads.
pub fn installed_registry() -> Result<PluginRegistry, PluginError> {
    let (registry, left_out) = registry_from(
        crate::plugin_installation::read(),
        crate::dev_plugins::product_packages(),
        crate::dev_plugins::packages(),
    )?;
    log_changes(left_out);
    Ok(registry)
}

/// The plugin host's enabled packages and the product plugin folders, a
/// folder winning an id (ADR 0107, ADR 0117): what a reader of one plugin's
/// own files, such as the viewer, uses.
pub fn installed_packages() -> Result<Vec<crate::plugin_installation::EnabledPackage>, String> {
    let host = crate::plugin_installation::read()?;
    Ok(with_folders(host, crate::dev_plugins::product_packages()).0)
}

pub(crate) fn registry_from(
    snapshot: Result<Vec<crate::plugin_installation::EnabledPackage>, String>,
    folders: Vec<crate::plugin_installation::EnabledPackage>,
    dev: Vec<crate::plugin_installation::EnabledPackage>,
) -> Result<(PluginRegistry, Vec<String>), PluginError> {
    let folder_ids = folders.iter().map(|p| p.id.clone()).collect();
    let (installed, mut lines) = with_folders(snapshot.map_err(PluginError::Evaluation)?, folders);
    let (registry, more) = with_folder_sources(installed, dev, &folder_ids)?;
    lines.extend(more);
    Ok((registry, lines))
}

/// The plugin host's packages and the product plugin folders as one
/// installed list. A plugin id in both is a clash that the folder wins: the
/// host's copy is left out with its reason, and the folder's copy is then
/// admitted, or left out, on its own like any installed plugin (#680).
fn with_folders(
    host: Vec<crate::plugin_installation::EnabledPackage>,
    folders: Vec<crate::plugin_installation::EnabledPackage>,
) -> (Vec<crate::plugin_installation::EnabledPackage>, Vec<String>) {
    let mut lines = Vec::new();
    let mut installed: Vec<_> = host
        .into_iter()
        .filter(|package| {
            let moved = folders.iter().any(|folder| folder.id == package.id);
            if moved {
                lines.push(format!(
                    "korrid plugins: {} left out: {} supplies it",
                    package.id,
                    crate::dev_plugins::PRODUCT_DIRECTORY
                ));
            }
            !moved
        })
        .collect();
    installed.extend(folders);
    (installed, lines)
}

/// The registry, and one journal line per plugin left out.
///
/// DEV-ONLY: the dev plugins join the installed ones (`dev_plugins`). A dev
/// plugin never leaves out an installed plugin: a dev plugin in a clash with
/// an installed one is left out, and when that is not enough the installed
/// plugins load alone, exactly as without a dev folder.
fn with_folder_sources(
    installed: Vec<crate::plugin_installation::EnabledPackage>,
    dev: Vec<crate::plugin_installation::EnabledPackage>,
    folders: &std::collections::BTreeSet<String>,
) -> Result<(PluginRegistry, Vec<String>), PluginError> {
    let installed = admission::candidates(installed, |id| folders.contains(id))?;
    let installed: Vec<&admission::Candidate> = installed.iter().collect();
    let (alone, alone_left_out) = admission::registry(&installed)?;
    let mut lines: Vec<String> = alone_left_out
        .iter()
        .map(|(id, reason)| format!("korrid plugins: {id} left out: {reason}"))
        .collect();
    if dev.is_empty() {
        return Ok((alone, lines));
    }
    let dev = match admission::candidates(dev, |_| true) {
        Ok(dev) => dev,
        Err(error) => {
            lines.push(format!("korrid dev plugins: left out: {error}"));
            return Ok((alone, lines));
        }
    };
    let mut dev: Vec<&admission::Candidate> = dev.iter().collect();
    loop {
        if let Some(clash) = dev
            .iter()
            .find(|d| installed.iter().any(|i| i.id() == d.id()))
        {
            lines.push(format!(
                "korrid dev plugins: left out: duplicate plugin id {}",
                clash.id()
            ));
            return Ok((alone, lines));
        }
        let all: Vec<&admission::Candidate> = installed.iter().chain(&dev).copied().collect();
        let (registry, left_out) = match admission::registry(&all) {
            Ok(loaded) => loaded,
            Err(error) => {
                lines.push(format!("korrid dev plugins: left out: {error}"));
                return Ok((alone, lines));
            }
        };
        let dev_line =
            |id: &str, reason: &str| format!("korrid dev plugins: {id} left out: {reason}");
        let takes_down_installed = installed
            .iter()
            .any(|i| left_out.contains_key(i.id()) && !alone_left_out.contains_key(i.id()));
        if !takes_down_installed {
            lines.extend(
                dev.iter()
                    .filter_map(|d| left_out.get_key_value(d.id()))
                    .map(|(id, reason)| dev_line(id, reason)),
            );
            return Ok((registry, lines));
        }
        let before = dev.len();
        dev.retain(|d| match left_out.get(d.id()) {
            Some(reason) => {
                lines.push(dev_line(d.id(), reason));
                false
            }
            None => true,
        });
        if dev.len() == before {
            lines.push("korrid dev plugins: left out: they leave out installed plugins".into());
            return Ok((alone, lines));
        }
    }
}

/// korrid reads the registry on most requests; the journal gets the
/// left-out lines when they change, not at every read.
fn log_changes(lines: Vec<String>) {
    static LAST: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *last != lines {
        for line in &lines {
            eprintln!("{line}");
        }
        *last = lines;
    }
}

#[cfg(test)]
fn with_dev_plugins(
    installed: Vec<crate::plugin_installation::EnabledPackage>,
    dev: Vec<crate::plugin_installation::EnabledPackage>,
) -> Result<(PluginRegistry, Vec<String>), PluginError> {
    with_folder_sources(installed, dev, &Default::default())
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

    fn root() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("plugin-policy-")
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap()
    }

    fn requiring(mut package: EnabledPackage, required: &EnabledPackage) -> EnabledPackage {
        package.requires.push(required.package.clone());
        package
    }

    #[test]
    fn a_dev_plugin_that_cannot_join_leaves_the_installed_plugins_unchanged() {
        let root = root();
        let installed = || {
            vec![package(
                root.path(),
                "@korri:game",
                "export const name = 'game'; export const systems = { gba: {} }",
            )]
        };
        let good = package(root.path(), "@dev:other", "export const name = 'other'");
        let (registry, lines) = super::with_dev_plugins(installed(), vec![good]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@dev:other", "@korri:game"]);
        assert!(lines.is_empty(), "{lines:?}");
        // A declaration that fails to load: left out, with its reason.
        let broken = package(root.path(), "@dev:broken", "export const name = 'wrong'");
        let good = package(root.path(), "@dev:other", "export const name = 'other'");
        let (registry, lines) = super::with_dev_plugins(installed(), vec![broken, good]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@dev:other", "@korri:game"]);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("korrid dev plugins: @dev:broken left out: "));
        // A dev plugin that clashes with an installed one never takes it down.
        let clash = package(
            root.path(),
            "@dev:clash",
            "export const name = 'clash'; export const groups = { gba: { id: 'gba', systems: [] } }",
        );
        let (registry, lines) = super::with_dev_plugins(installed(), vec![clash]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@korri:game"]);
        assert_eq!(
            lines,
            ["korrid dev plugins: @dev:clash left out: group or system id gba is also declared by @korri:game"]
        );
    }

    #[test]
    fn a_plugin_folder_wins_over_the_hosts_copy_of_the_same_id() {
        let root = root();
        let host = vec![
            package(
                root.path(),
                "@korri:game",
                "export const name = 'game'; export const title = 'Host'",
            ),
            package(root.path(), "@korri:ssh", "export const name = 'ssh'"),
        ];
        let folder_root = root.path().join("folders");
        let folder = package(
            &folder_root,
            "@korri:game",
            "export const name = 'game'; export const title = 'Folder'",
        );
        let snapshot = Ok(host);
        let (registry, lines) = super::registry_from(snapshot, vec![folder], vec![]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@korri:game", "@korri:ssh"]);
        assert_eq!(registry.plugin("@korri:game").unwrap().title(), "Folder");
        assert_eq!(
            registry
                .installed_package("@korri:game/x")
                .unwrap()
                .package
                .parent()
                .unwrap(),
            folder_root
        );
        assert_eq!(
            lines,
            ["korrid plugins: @korri:game left out: /var/lib/korri-plugins supplies it"]
        );
        // A folder that fails admission is left out alone; the host's copy
        // stays out, since the folder holds the id.
        let host = vec![package(
            root.path(),
            "@korri:game",
            "export const name = 'game'",
        )];
        let broken = package(&folder_root, "@korri:game", "export const name = 'wrong'");
        let (registry, lines) = super::registry_from(Ok(host), vec![broken], vec![]).unwrap();
        assert!(registry.enabled_plugin_ids().is_empty());
        assert_eq!(lines.len(), 2, "{lines:?}");
    }

    #[test]
    fn a_plugin_that_fails_admission_is_left_out_and_the_others_load() {
        let root = root();
        let broken = package(root.path(), "@korri:broken", "export const name = 'wrong'");
        let ssh = package(root.path(), "@korri:ssh", "export const name = 'ssh'");
        let (registry, lines) = super::with_dev_plugins(vec![broken, ssh], vec![]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@korri:ssh"]);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with("korrid plugins: @korri:broken left out: invalid plugin id"),
            "{lines:?}"
        );
        // The strict loader still refuses the same list as a whole.
        let broken = package(root.path(), "@korri:broken", "export const name = 'wrong'");
        let ssh = package(root.path(), "@korri:ssh", "export const name = 'ssh'");
        assert!(crate::plugin::PluginRegistry::from_installed(vec![broken, ssh]).is_err());
    }

    #[test]
    fn plugins_that_depend_on_a_left_out_plugin_are_left_out_in_a_chain() {
        let root = root();
        let base = package(
            root.path(),
            "@korri:base",
            "export const name = 'base'; throw 1",
        );
        let middle = requiring(
            package(root.path(), "@korri:middle", "export const name = 'middle'"),
            &base,
        );
        let top = requiring(
            package(root.path(), "@korri:top", "export const name = 'top'"),
            &middle,
        );
        let unrelated = package(
            root.path(),
            "@korri:gamescope",
            "export const name = 'gamescope'",
        );
        let (registry, lines) =
            super::with_dev_plugins(vec![top, unrelated, middle, base], vec![]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@korri:gamescope"]);
        assert!(registry.installed_package("@korri:gamescope/x").is_ok());
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].starts_with("korrid plugins: @korri:base left out: "));
        assert_eq!(
            lines[1..],
            [
                "korrid plugins: @korri:middle left out: it requires @korri:base, which is left out",
                "korrid plugins: @korri:top left out: it requires @korri:middle, which is left out",
            ]
        );
    }

    #[test]
    fn two_plugins_in_a_clash_are_both_left_out_whatever_their_order() {
        let root = root();
        let list = || {
            vec![
                package(
                    root.path(),
                    "@korri:systems",
                    "export const name = 'systems'; export const systems = { gba: {} }",
                ),
                package(
                    root.path(),
                    "@korri:groups",
                    "export const name = 'groups'; export const groups = { gba: { id: 'gba', systems: [] } }",
                ),
                package(root.path(), "@korri:ssh", "export const name = 'ssh'"),
            ]
        };
        let (registry, lines) = super::with_dev_plugins(list(), vec![]).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@korri:ssh"]);
        assert_eq!(
            lines,
            [
                "korrid plugins: @korri:groups left out: group or system id gba is also declared by @korri:systems",
                "korrid plugins: @korri:systems left out: group or system id gba is also declared by @korri:groups",
            ]
        );
        let mut reversed = list();
        reversed.reverse();
        let (_, reversed_lines) = super::with_dev_plugins(reversed, vec![]).unwrap();
        assert_eq!(reversed_lines, lines);
    }

    #[test]
    fn an_untrusted_or_broken_snapshot_still_loads_no_plugin() {
        use std::os::unix::fs::PermissionsExt;
        let root = root();
        let ssh = package(root.path(), "@korri:ssh", "export const name = 'ssh'");
        let snapshot = root.path().join("enabled-packages.json");
        std::fs::write(&snapshot, serde_json::to_vec(&[&ssh]).unwrap()).unwrap();
        let owner = unsafe { libc::geteuid() };
        let read = || crate::plugin_installation::read_owned(&snapshot, owner, root.path());
        let dev = || {
            vec![package(
                root.path(),
                "@dev:other",
                "export const name = 'other'",
            )]
        };
        let (registry, _) = super::registry_from(read(), vec![], dev()).unwrap();
        assert_eq!(registry.enabled_plugin_ids(), ["@dev:other", "@korri:ssh"]);
        // A snapshot others can write is no authority: no plugin, dev ones too.
        std::fs::set_permissions(&snapshot, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(super::registry_from(read(), vec![], dev()).is_err());
        // One id twice is a snapshot the host did not write.
        std::fs::set_permissions(&snapshot, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&snapshot, serde_json::to_vec(&[&ssh, &ssh]).unwrap()).unwrap();
        assert!(matches!(
            super::registry_from(read(), vec![], dev()),
            Err(crate::plugin::PluginError::DuplicatePluginId(_))
        ));
    }
}
