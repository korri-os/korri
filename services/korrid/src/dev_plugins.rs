//! DEV-ONLY plugin route: plugin folders that `nix run .#korri-plugin-dev`
//! copies to a development device, loaded without the plugin host, signing
//! or approval. First proof of the plugin-model sketch
//! (`docs/briefs/2026-12-04-plugin-model-sketch.md`); nothing here is an
//! approved schema.
//!
//! Layout, all root-owned and not writable by group or others:
//!
//! ```text
//! /run/korrid-dev/plugins/<name>/plugin/         the plugin folder: plugin.ts + imports
//! /run/korrid-dev/plugins/<name>/programs.json   {"<program>": "/nix/store/…"}
//! ```
//!
//! `/run/korrid-dev` is where `korrid-dev-device` puts a development korrid:
//! a reboot or `korrid-dev-device --revert` removes both together. Each
//! plugin loads as `@dev:<name>`, a namespace of its own, and the resolved
//! programs fill the same `files` map that `plugin.nix` file keys fill for an
//! installed plugin, so runners and launch code do not change.
use crate::plugin_installation::EnabledPackage;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub const NAMESPACE: &str = "@dev";
pub const DIRECTORY: &str = "/run/korrid-dev/plugins";
const SOURCE_FOLDER: &str = "plugin";
pub const ENTRY: &str = "plugin.ts";
const PROGRAMS_FILE: &str = "programs.json";
const PROGRAMS_BYTES: u64 = 64 * 1024;
const MAX_PLUGINS: usize = 32;
// The same inventory rules as plugin-host/source-package.py.
const SOURCE_SUFFIXES: [&str; 5] = [".ts", ".js", ".mjs", ".cjs", ".json"];
const SOURCE_ENTRIES: usize = 512;

/// PLACEHOLDER shape, not approved by the owner (sketch open decision 2):
/// `programs.<name>.nix = { flake, run? }`. Only the dev route accepts it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramDeclaration {
    pub nix: NixProgram,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NixProgram {
    pub flake: String,
    #[serde(default)]
    pub run: Option<String>,
}

/// The dev plugins on this device. A missing directory is none; a broken
/// plugin is logged and left out, so it never takes installed plugins down.
pub fn packages() -> Vec<EnabledPackage> {
    packages_in(Path::new(DIRECTORY), 0)
}

fn packages_in(root: &Path, owner: u32) -> Vec<EnabledPackage> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    if let Err(error) = protected_directory(root, owner) {
        eprintln!("korrid dev plugins: {}: {error}", root.display());
        return Vec::new();
    }
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
        .into_iter()
        .take(MAX_PLUGINS)
        .filter_map(|name| match package(root, &name, owner) {
            Ok(package) => Some(package),
            Err(error) => {
                eprintln!("korrid dev plugins: {name} left out: {error}");
                None
            }
        })
        .collect()
}

fn package(root: &Path, name: &str, owner: u32) -> Result<EnabledPackage, String> {
    let folder = root.join(name);
    protected_directory(&folder, owner)?;
    let source = folder.join(SOURCE_FOLDER);
    protected_directory(&source, owner)?;
    Ok(EnabledPackage {
        id: format!("{NAMESPACE}:{name}"),
        sources: sources(&source, owner)?,
        package: source,
        files: programs(&folder.join(PROGRAMS_FILE), owner)?,
        entry: ENTRY.into(),
        requires: Vec::new(),
        hosts: Vec::new(),
        credential_host: None,
        credential_token_url: None,
    })
}

/// The launch path's view of a dev plugin: `None` when `package` is not a
/// dev plugin's source folder (`<DIRECTORY>/<name>/plugin`), else its source
/// inventory and resolved programs, checked as when the registry loaded it.
/// A dev plugin has no `manifest.json`; this takes its place.
pub fn launch_package(
    package: &Path,
) -> Option<Result<(Vec<String>, BTreeMap<String, PathBuf>), String>> {
    launch_package_in(Path::new(DIRECTORY), package, 0)
}

fn launch_package_in(
    root: &Path,
    package: &Path,
    owner: u32,
) -> Option<Result<(Vec<String>, BTreeMap<String, PathBuf>), String>> {
    let folder = package.parent()?;
    if package.file_name()? != SOURCE_FOLDER || folder.parent()? != root {
        return None;
    }
    Some((|| {
        protected_directory(root, owner)?;
        protected_directory(folder, owner)?;
        protected_directory(package, owner)?;
        Ok((
            sources(package, owner)?,
            programs(&folder.join(PROGRAMS_FILE), owner)?,
        ))
    })())
}

fn protected_directory(path: &Path, owner: u32) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_dir() || metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
        return Err(format!(
            "{} must be a directory of its owner, not writable by others",
            path.display()
        ));
    }
    Ok(())
}

/// The plugin folder's source inventory, sorted: every regular file with a
/// source suffix, as `source-package.py` selects it. Symlinks are refused.
fn sources(source: &Path, owner: u32) -> Result<Vec<String>, String> {
    let mut selected = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let directory = source.join(&relative);
        for entry in fs::read_dir(&directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "source names must be UTF-8")?;
            let child = relative.join(&name);
            let metadata = entry.metadata().map_err(|e| e.to_string())?;
            if metadata.file_type().is_symlink() {
                return Err(format!(
                    "source must not contain symlinks: {}",
                    child.display()
                ));
            }
            if metadata.is_dir() {
                protected_directory(&source.join(&child), owner)?;
                pending.push(child);
            } else if metadata.is_file()
                && name != "manifest.json"
                && SOURCE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
            {
                selected.push(
                    child
                        .to_str()
                        .ok_or("source names must be UTF-8")?
                        .to_owned(),
                );
            }
            if selected.len() > SOURCE_ENTRIES {
                return Err(format!("source inventory exceeds {SOURCE_ENTRIES} entries"));
            }
        }
    }
    selected.sort();
    Ok(selected)
}

/// The resolved file: each program name to an absolute path in the Nix
/// store, written by the dev command after `nix copy`.
fn programs(path: &Path, owner: u32) -> Result<BTreeMap<String, PathBuf>, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() || metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
        return Err(format!(
            "{} must be a protected regular file",
            path.display()
        ));
    }
    if metadata.len() > PROGRAMS_BYTES {
        return Err(format!("{} exceeds {PROGRAMS_BYTES} bytes", path.display()));
    }
    let programs: BTreeMap<String, PathBuf> =
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    for (name, program) in &programs {
        let store = program
            .strip_prefix("/nix/store")
            .map_err(|_| format!("program {name} must be in /nix/store"))?;
        if store.as_os_str().is_empty()
            || store
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(format!("program {name} must be a plain /nix/store path"));
        }
    }
    Ok(programs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn tree() -> (tempfile::TempDir, u32) {
        let root = tempfile::Builder::new()
            .prefix("dev-plugins-")
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
        (root, unsafe { libc::geteuid() })
    }

    fn write_plugin(root: &Path, name: &str, source: &str, programs: &str) {
        let source_dir = root.join(name).join(SOURCE_FOLDER);
        fs::create_dir_all(source_dir.join("lib")).unwrap();
        for dir in [root.join(name), source_dir.clone(), source_dir.join("lib")] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(source_dir.join("plugin.ts"), source).unwrap();
        fs::write(
            source_dir.join("lib/steps.ts"),
            "export const label = 'Starting'",
        )
        .unwrap();
        fs::write(source_dir.join("README.md"), "not a source").unwrap();
        fs::write(root.join(name).join(PROGRAMS_FILE), programs).unwrap();
    }

    const SOURCE: &str = "import { label } from './lib/steps'\n\
        export const name = 'game'\n\
        export const programs = { play: { nix: { flake: 'path:/x#play', run: 'bin/play' } } }\n\
        export const runners = { play: { program: 'play', steps: [{ key: 'game', label }] } }\n\
        export const handlers = { 'launch.prepare': (input) => ({ command: input.program, args: [] }),\n\
          'settings.render': () => ({ files: [] }) }";

    #[test]
    fn a_dev_folder_loads_as_an_enabled_dev_plugin_with_its_programs_as_files() {
        let (root, owner) = tree();
        write_plugin(
            root.path(),
            "game",
            SOURCE,
            r#"{"play":"/nix/store/abc-play/bin/play"}"#,
        );
        let packages = packages_in(root.path(), owner);
        assert_eq!(packages.len(), 1);
        let package = &packages[0];
        assert_eq!(package.id, "@dev:game");
        assert_eq!(package.sources, ["lib/steps.ts", "plugin.ts"]);
        assert_eq!(
            package.files["play"],
            PathBuf::from("/nix/store/abc-play/bin/play")
        );
        let registry =
            crate::plugin::PluginRegistry::from_installed(packages).expect("dev plugin loads");
        let runner = registry.native_runner("@dev:game/play").unwrap();
        assert_eq!(runner.steps.as_ref().unwrap()[0].label, "Starting");
        assert_eq!(
            registry.installed_file("@dev:game/play", "play").unwrap(),
            PathBuf::from("/nix/store/abc-play/bin/play")
        );
    }

    #[test]
    fn the_launch_path_reads_a_dev_folder_without_a_manifest() {
        let (root, owner) = tree();
        write_plugin(
            root.path(),
            "game",
            SOURCE,
            r#"{"play":"/nix/store/abc-play/bin/play"}"#,
        );
        let package = root.path().join("game").join(SOURCE_FOLDER);
        let (sources, programs) = launch_package_in(root.path(), &package, owner)
            .expect("a dev plugin folder")
            .expect("it loads");
        assert_eq!(sources, ["lib/steps.ts", "plugin.ts"]);
        assert_eq!(
            programs["play"],
            PathBuf::from("/nix/store/abc-play/bin/play")
        );
        // Any other folder is not a dev plugin.
        for other in [
            root.path().join("game"),
            root.path().join("game/plugin/lib"),
            PathBuf::from("/nix/store/abc-plugin/plugin"),
        ] {
            assert!(launch_package_in(root.path(), &other, owner).is_none());
        }
        // A folder that turned writable after the rescan is refused at launch.
        fs::set_permissions(&package, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(launch_package_in(root.path(), &package, owner)
            .unwrap()
            .is_err());
    }

    #[test]
    fn a_broken_dev_folder_is_left_out_and_never_the_others() {
        let (root, owner) = tree();
        write_plugin(
            root.path(),
            "good",
            &SOURCE.replace("'game'", "'good'"),
            r#"{"play":"/nix/store/abc-play"}"#,
        );
        for (name, programs) in [
            ("outside", r#"{"play":"/tmp/play"}"#),
            ("escape", r#"{"play":"/nix/store/../etc/passwd"}"#),
            ("garbage", "not json"),
        ] {
            write_plugin(root.path(), name, SOURCE, programs);
        }
        write_plugin(root.path(), "writable", SOURCE, "{}");
        fs::set_permissions(
            root.path().join("writable").join(SOURCE_FOLDER),
            fs::Permissions::from_mode(0o777),
        )
        .unwrap();
        write_plugin(root.path(), "linked", SOURCE, "{}");
        symlink("/etc/hostname", root.path().join("linked/plugin/host.json")).unwrap();
        let ids: Vec<String> = packages_in(root.path(), owner)
            .into_iter()
            .map(|package| package.id)
            .collect();
        assert_eq!(ids, ["@dev:good"]);
        assert!(packages_in(&root.path().join("missing"), owner).is_empty());
    }

    #[test]
    fn programs_are_admitted_only_in_the_dev_namespace() {
        let json = r#"{"name":"game","programs":{"play":{"nix":{"flake":"path:/x#play"}}}}"#;
        crate::plugin::decode_plugin_declaration(NAMESPACE, json).expect("dev plugin");
        let error = crate::plugin::decode_plugin_declaration("@korri", json).unwrap_err();
        assert!(error.to_string().contains("dev plugins"), "{error}");
        for shape in [
            r#"{"name":"game","programs":{"play":{"appimage":{}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x","pin":"y"}}}}"#,
            r#"{"name":"game","programs":{"Play":{"nix":{"flake":"x"}}}}"#,
        ] {
            assert!(
                crate::plugin::decode_plugin_declaration(NAMESPACE, shape).is_err(),
                "{shape}"
            );
        }
    }

    #[test]
    fn a_dev_plugin_must_resolve_exactly_its_declared_programs() {
        let (root, owner) = tree();
        write_plugin(
            root.path(),
            "game",
            SOURCE,
            r#"{"play":"/nix/store/a","extra":"/nix/store/b"}"#,
        );
        let packages = packages_in(root.path(), owner);
        assert!(crate::plugin::PluginRegistry::from_installed(packages).is_err());
    }
}
