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
//! /run/korrid-dev/plugins/<name>/programs.json   {"<program>": {"<kind>": …}}
//! ```
//!
//! `programs.json` names, for each program, the one kind that
//! `korri-plugin-dev` resolved for this device and the store path it gave:
//! `{"nix": "/nix/store/…"}` or
//! `{"appimage": {"url", "sha256", "path": "/nix/store/…"}}`, where `url`
//! and `sha256` pin the release file the device holds.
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
/// The plugin host's limit (`plugin-host/src/dependencies.rs` MAX_PLUGINS).
/// korrid does not link the plugin host, so the value is repeated here.
const MAX_PLUGINS: usize = 128;
// The same inventory rules as plugin-host/source-package.py.
const SOURCE_SUFFIXES: [&str; 5] = [".ts", ".js", ".mjs", ".cjs", ".json"];
const SOURCE_ENTRIES: usize = 512;

/// PLACEHOLDER shape, not approved by the owner (sketch open decisions 2
/// and 3): `programs.<name>` lists one or more kinds,
/// `nix = { flake, run? }` and `appimage = { release, asset? }`.
/// `korri-plugin-dev` resolves the first kind, in declared order, that the
/// device can run. Only the dev route accepts it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramDeclaration {
    #[serde(default)]
    pub nix: Option<NixProgram>,
    #[serde(default)]
    pub appimage: Option<AppImageProgram>,
}

impl ProgramDeclaration {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.nix.is_none() && self.appimage.is_none() {
            return Err("a program needs at least one kind");
        }
        if let Some(appimage) = &self.appimage {
            let repository = appimage
                .release
                .strip_prefix("github:")
                .and_then(|path| path.split_once('/'))
                .filter(|(owner, repository)| {
                    [owner, repository].iter().all(|part| {
                        !part.is_empty()
                            && !part.starts_with('.')
                            && part
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    })
                });
            if repository.is_none() {
                return Err("appimage release must be github:<owner>/<repository>");
            }
            if appimage.asset.as_deref() == Some("") {
                return Err("appimage asset must not be empty");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NixProgram {
    pub flake: String,
    #[serde(default)]
    pub run: Option<String>,
}

/// The latest release of a GitHub repository, never a version. `asset` is a
/// shell glob over the release's file names; without it, every `.AppImage`
/// file. `korri-plugin-dev` picks the one for the device's architecture.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppImageProgram {
    pub release: String,
    #[serde(default)]
    pub asset: Option<String>,
}

/// One entry of `programs.json`: the kind resolved for this device.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ResolvedProgram {
    Nix(PathBuf),
    Appimage(ResolvedAppImage),
}

/// The release file the device holds (`url`, `sha256` as in an artifact
/// file) and the program that runs it in an FHS environment.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolvedAppImage {
    url: String,
    sha256: String,
    path: PathBuf,
}

impl ResolvedProgram {
    fn path(&self) -> Result<&Path, &'static str> {
        match self {
            Self::Nix(path) => Ok(path),
            Self::Appimage(appimage) => {
                if !appimage.url.starts_with("https://") {
                    return Err("appimage url must be https");
                }
                let hex = appimage.sha256.strip_prefix("sha256:").unwrap_or_default();
                if hex.len() != 64 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                    return Err("appimage sha256 must be sha256:<64 lowercase hex>");
                }
                Ok(&appimage.path)
            }
        }
    }
}

/// The dev plugins on this device. A missing directory is none; a broken
/// plugin is logged and left out, so it never takes installed plugins down.
pub fn packages() -> Vec<EnabledPackage> {
    packages_in(Path::new(DIRECTORY), 0)
}

fn packages_in(root: &Path, owner: u32) -> Vec<EnabledPackage> {
    let (packages, left_out) = scan(root, owner);
    for (name, error) in left_out {
        eprintln!("korrid dev plugins: {name} left out: {error}");
    }
    packages
}

/// The loadable dev plugins, and each folder left out with its reason.
fn scan(root: &Path, owner: u32) -> (Vec<EnabledPackage>, Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(root) else {
        return (Vec::new(), Vec::new());
    };
    if let Err(error) = protected_directory(root, owner) {
        return (Vec::new(), vec![(root.display().to_string(), error)]);
    }
    let mut left_out = Vec::new();
    let mut names = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => match entry.file_name().into_string() {
                Ok(name) => names.push(name),
                Err(name) => left_out.push((
                    name.to_string_lossy().into_owned(),
                    "folder names must be UTF-8".to_owned(),
                )),
            },
            Err(error) => left_out.push((root.display().to_string(), error.to_string())),
        }
    }
    names.sort();
    let mut packages = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        if index >= MAX_PLUGINS {
            left_out.push((name, format!("more than {MAX_PLUGINS} dev plugins")));
            continue;
        }
        match package(root, &name, owner) {
            Ok(package) => packages.push(package),
            Err(error) => left_out.push((name, error)),
        }
    }
    (packages, left_out)
}

/// Build side, for `korri-plugin-dev` before it builds programs: admits a
/// plugin folder's declaration with the code korrid uses for a dev plugin
/// on the device, each declared program standing in for its resolved file.
/// The device still checks the folder, `programs.json`, and the registry
/// that the plugin joins. `sources` is the inventory `korri-publish
/// dev-programs` takes. The error is korrid's text.
pub fn check_declaration(source_root: &Path, sources: &[String]) -> Result<String, String> {
    let mut package = EnabledPackage {
        id: String::new(),
        sources: sources.to_vec(),
        package: source_root.to_path_buf(),
        files: BTreeMap::new(),
        entry: ENTRY.into(),
        requires: Vec::new(),
        hosts: Vec::new(),
        credential_host: None,
        credential_token_url: None,
    };
    let json = crate::plugin::evaluate_package(&package).map_err(|e| e.to_string())?;
    let declaration: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let name = declaration["name"].as_str().unwrap_or_default();
    package.id = format!("{NAMESPACE}:{name}");
    if let Some(programs) = declaration["programs"].as_object() {
        package.files = programs
            .keys()
            .map(|program| (program.clone(), PathBuf::from("/nix/store/unresolved")))
            .collect();
    }
    crate::plugin::admit_evaluated(&package, &json).map_err(|e| e.to_string())?;
    Ok(package.id)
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

/// The resolved file: each program name to its resolved kind, whose path is
/// in the Nix store, written by the dev command after `nix copy`.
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
    let resolved: BTreeMap<String, ResolvedProgram> =
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut programs = BTreeMap::new();
    for (name, program) in &resolved {
        let program = program
            .path()
            .map_err(|reason| format!("program {name}: {reason}"))?;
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
        programs.insert(name.clone(), program.to_path_buf());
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
            r#"{"play":{"nix":"/nix/store/abc-play/bin/play"}}"#,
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
            r#"{"play":{"nix":"/nix/store/abc-play/bin/play"}}"#,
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
            r#"{"play":{"nix":"/nix/store/abc-play"}}"#,
        );
        for (name, programs) in [
            ("outside", r#"{"play":{"nix":"/tmp/play"}}"#),
            ("escape", r#"{"play":{"nix":"/nix/store/../etc/passwd"}}"#),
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
    fn folders_over_the_limit_are_left_out_by_name_with_a_reason() {
        let (root, owner) = tree();
        let names: Vec<String> = (0..MAX_PLUGINS + 2).map(|i| format!("p{i:03}")).collect();
        for name in &names {
            let source = SOURCE.replace("'game'", &format!("'{name}'"));
            write_plugin(
                root.path(),
                name,
                &source,
                r#"{"play":{"nix":"/nix/store/abc-play"}}"#,
            );
        }
        write_plugin(root.path(), "p000-broken", SOURCE, "not json");
        // 131 folders in name order: p000, p000-broken, p001 … p129. The
        // broken one takes one of the 128 places.
        let (packages, left_out) = scan(root.path(), owner);
        assert_eq!(MAX_PLUGINS, 128);
        assert_eq!(packages.len(), 127);
        assert_eq!(packages.last().unwrap().id, "@dev:p126");
        let left_out: Vec<(&str, &str)> = left_out
            .iter()
            .map(|(name, reason)| (name.as_str(), reason.as_str()))
            .collect();
        assert_eq!(left_out.len(), 4, "{left_out:?}");
        assert_eq!(left_out[0].0, "p000-broken");
        assert!(left_out[0].1.contains("programs.json"), "{left_out:?}");
        assert_eq!(
            left_out[1..],
            [
                ("p127", "more than 128 dev plugins"),
                ("p128", "more than 128 dev plugins"),
                ("p129", "more than 128 dev plugins"),
            ]
        );
    }

    #[test]
    fn the_build_side_check_admits_a_declaration_as_the_device_would() {
        let folder = tempfile::Builder::new()
            .prefix("dev-declaration-")
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap();
        let write = |source: &str| {
            fs::create_dir_all(folder.path().join("lib")).unwrap();
            fs::write(folder.path().join("plugin.ts"), source).unwrap();
            fs::write(
                folder.path().join("lib/steps.ts"),
                "export const label = 'Starting'",
            )
            .unwrap();
        };
        let sources = ["lib/steps.ts".to_owned(), "plugin.ts".to_owned()];
        write(SOURCE);
        assert_eq!(
            check_declaration(folder.path(), &sources).unwrap(),
            "@dev:game"
        );
        // A runner whose program is not declared fails here, before a build,
        // with the device's error text.
        write(&SOURCE.replace("program: 'play'", "program: 'other'"));
        let error = check_declaration(folder.path(), &sources).unwrap_err();
        assert_eq!(
            error,
            "plugin evaluation failed: runner play requires file other in its own package"
        );
        // A shape the device refuses.
        write(&SOURCE.replace("run: 'bin/play'", "run: 'bin/play', pin: 'x'"));
        let error = check_declaration(folder.path(), &sources).unwrap_err();
        assert!(error.contains("pin"), "{error}");
    }

    #[test]
    fn programs_are_admitted_only_in_the_dev_namespace() {
        let json = r#"{"name":"game","programs":{"play":{"nix":{"flake":"path:/x#play"}}}}"#;
        crate::plugin::decode_plugin_declaration(NAMESPACE, json).expect("dev plugin");
        let error = crate::plugin::decode_plugin_declaration("@korri", json).unwrap_err();
        assert!(error.to_string().contains("dev plugins"), "{error}");
        for shape in [
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:mgba-emu/mgba"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r","asset":"*-x64.appimage"},"nix":{"flake":"x"}}}}"#,
        ] {
            crate::plugin::decode_plugin_declaration(NAMESPACE, shape).expect(shape);
        }
        for shape in [
            r#"{"name":"game","programs":{"play":{}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"mgba-emu/mgba"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r/x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:../r"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r","asset":""}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r","tag":"1.0"}}}}"#,
            r#"{"name":"game","programs":{"play":{"flatpak":{"app":"x"}}}}"#,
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
            r#"{"play":{"nix":"/nix/store/a"},"extra":{"nix":"/nix/store/b"}}"#,
        );
        let packages = packages_in(root.path(), owner);
        assert!(crate::plugin::PluginRegistry::from_installed(packages).is_err());
    }

    const APPIMAGE_SOURCE: &str = "export const name = 'game'\n\
        export const programs = { play: { appimage: { release: 'github:mgba-emu/mgba' } } }\n\
        export const runners = { play: { program: 'play' } }\n\
        export const handlers = { 'launch.prepare': (input) => ({ command: input.program, args: [] }),\n\
          'settings.render': () => ({ files: [] }) }";
    const SHA: &str = "sha256:fdf0a5c1588e1606c38315735cf48a9f9dca3573f32a3947ebc956f8297e85cd";

    #[test]
    fn a_resolved_appimage_gives_its_runner_the_program_that_runs_it() {
        let (root, owner) = tree();
        let resolved = format!(
            r#"{{"play":{{"appimage":{{"url":"https://github.com/x.appimage","sha256":"{SHA}","path":"/nix/store/abc-play-appimage"}}}}}}"#
        );
        write_plugin(root.path(), "game", APPIMAGE_SOURCE, &resolved);
        let packages = packages_in(root.path(), owner);
        assert_eq!(packages.len(), 1);
        let registry =
            crate::plugin::PluginRegistry::from_installed(packages).expect("dev plugin loads");
        assert_eq!(
            registry.installed_file("@dev:game/play", "play").unwrap(),
            PathBuf::from("/nix/store/abc-play-appimage")
        );
    }

    #[test]
    fn a_resolved_appimage_needs_its_pin_and_a_store_path() {
        let (root, owner) = tree();
        let entry = |url: &str, sha: &str, path: &str| {
            format!(
                r#"{{"play":{{"appimage":{{"url":"{url}","sha256":"{sha}","path":"{path}"}}}}}}"#
            )
        };
        let upper = SHA.to_uppercase().replace("SHA256:", "sha256:");
        for (name, resolved) in [
            ("http", entry("http://github.com/x", SHA, "/nix/store/abc")),
            (
                "short",
                entry("https://github.com/x", "sha256:abc", "/nix/store/abc"),
            ),
            (
                "upper",
                entry("https://github.com/x", &upper, "/nix/store/abc"),
            ),
            ("outside", entry("https://github.com/x", SHA, "/tmp/play")),
            (
                "unpinned",
                r#"{"play":{"appimage":{"path":"/nix/store/abc"}}}"#.into(),
            ),
            (
                "two",
                r#"{"play":{"nix":"/nix/store/a","appimage":"/nix/store/b"}}"#.into(),
            ),
            ("bare", r#"{"play":"/nix/store/abc"}"#.into()),
        ] {
            write_plugin(root.path(), name, APPIMAGE_SOURCE, &resolved);
        }
        assert!(packages_in(root.path(), owner).is_empty());
    }
}
