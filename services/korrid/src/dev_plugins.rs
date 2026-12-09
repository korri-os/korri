//! Plugin folders (ADR 0107): a plugin is a folder of source that names its
//! programs. `nix run .#korri-plugin-dev` copies one to a device, its
//! programs resolved, signed and copied off-device, and korrid loads it
//! without the plugin host, a signature or an approval (ADR 0107 point 6:
//! security is parked; korrid still performs every effect).
//!
//! Two roots, one format, all root-owned and not writable by group or others:
//!
//! ```text
//! /run/korrid-dev/plugins/<name>/        DEV: loads as `@dev:<name>`; a reboot
//!                                        or `korrid-dev-device --revert` drops it
//! /var/lib/korri-plugins/<name>/         product: survives a reboot; loads as
//!                                        `<namespace>:<name>`
//!   plugin/                              the plugin folder: plugin.ts + imports
//!   programs.json                        {"<program>": {"<kind>": …}}
//!   namespace                            product only: `@<namespace>`, written
//!                                        by the install command
//!   programs.previous.json, roots/, roots.previous/
//!                                        the install command's pin, previous
//!                                        build and GC roots; korrid reads none
//! ```
//!
//! `programs.json` names, for each program, the one kind that the command
//! resolved for this device and the build it gave: `{"nix": "/nix/store/…"}`
//! (the build's root) or `{"appimage": {"url", "sha256", "path"}}`, where
//! `url` and `sha256` pin the release file and `path` is the program that runs
//! it. Each declared path `<program>/<key>` becomes a key of the same `files`
//! map that `plugin.nix` file keys fill for an installed plugin, so runners
//! and launch code do not change.
//!
//! The namespace record is the minimal source of a product plugin's
//! namespace until the security pass decides plugin sources (ADR 0107 open
//! decision 1). One folder per name: two namespaces cannot hold the same name
//! on one device.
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
/// The product root. Not under `/var/lib/korri-plugin-host`: that host's
/// recovery refuses entries it does not own in its state root.
pub const PRODUCT_DIRECTORY: &str = "/var/lib/korri-plugins";
const SOURCE_FOLDER: &str = "plugin";
pub const ENTRY: &str = "plugin.ts";
const PROGRAMS_FILE: &str = "programs.json";
const NAMESPACE_FILE: &str = "namespace";
const PROGRAMS_BYTES: u64 = 64 * 1024;
/// The plugin host's limit (`plugin-host/src/dependencies.rs` MAX_PLUGINS).
/// korrid does not link the plugin host, so the value is repeated here.
const MAX_PLUGINS: usize = 128;
// The same inventory rules as plugin-host/source-package.py.
const SOURCE_SUFFIXES: [&str; 5] = [".ts", ".js", ".mjs", ".cjs", ".json"];
const SOURCE_ENTRIES: usize = 512;
const MAX_PATHS: usize = 32;

/// ADR 0107, the approved shape (owner, 2026-12-08): a program is one build,
/// in one or more kinds (`nix = { flake }`, `appimage = { release, asset? }`),
/// and names every path it gives by key. A reference is `<program>/<key>`.
/// The install command resolves the first kind, in declared order, that the
/// device can run.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramDeclaration {
    #[serde(default)]
    pub nix: Option<NixProgram>,
    #[serde(default)]
    pub appimage: Option<AppImageProgram>,
    pub paths: BTreeMap<String, String>,
}

impl ProgramDeclaration {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.nix.is_none() && self.appimage.is_none() {
            return Err("a program needs at least one kind");
        }
        if self.paths.is_empty() || self.paths.len() > MAX_PATHS {
            return Err("a program names 1 to 32 paths");
        }
        for (key, path) in &self.paths {
            if !is_segment(key) {
                return Err("a path key must be a lowercase name");
            }
            if path.is_empty()
                || path.len() > 256
                || path.starts_with('/')
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                return Err("a path must be relative, inside the program's build");
            }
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

fn is_segment(value: &str) -> bool {
    value.len() <= 64
        && value
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// A key of a plugin's own `files`: a `plugin.nix` file key, or a plugin
/// folder's `<program>/<path key>` (ADR 0107).
pub fn is_file_key(value: &str) -> bool {
    match value.split_once('/') {
        Some((program, key)) => is_segment(program) && is_segment(key),
        None => is_segment(value),
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NixProgram {
    pub flake: String,
}

/// The latest release of a GitHub repository, never a version. `asset` is a
/// shell glob over the release's file names; without it, every `.AppImage`
/// file. The install command picks the one for the device's architecture.
/// An AppImage is one executable, so only a program with one path can take
/// this kind.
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

/// Where a folder's namespace comes from.
#[derive(Clone, Copy)]
enum Namespace {
    /// Every folder under the root loads in this namespace (`@dev`).
    Fixed(&'static str),
    /// Each folder's `namespace` record (the product root).
    Recorded,
}

/// The dev plugins on this device. A missing directory is none; a broken
/// plugin is logged and left out, so it never takes installed plugins down.
pub fn packages() -> Vec<EnabledPackage> {
    packages_in(Path::new(DIRECTORY), 0)
}

/// The product plugin folders on this device, each in its recorded
/// namespace. A broken folder is logged and left out, as a dev one is.
pub fn product_packages() -> Vec<EnabledPackage> {
    let (packages, left_out) = scan(Path::new(PRODUCT_DIRECTORY), 0, Namespace::Recorded);
    for (name, error) in left_out {
        eprintln!("korrid plugins: {PRODUCT_DIRECTORY}/{name} left out: {error}");
    }
    packages
}

fn packages_in(root: &Path, owner: u32) -> Vec<EnabledPackage> {
    let (packages, left_out) = scan(root, owner, Namespace::Fixed(NAMESPACE));
    for (name, error) in left_out {
        eprintln!("korrid dev plugins: {name} left out: {error}");
    }
    packages
}

/// The loadable plugin folders, and each folder left out with its reason.
fn scan(
    root: &Path,
    owner: u32,
    namespace: Namespace,
) -> (Vec<EnabledPackage>, Vec<(String, String)>) {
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
            left_out.push((name, format!("more than {MAX_PLUGINS} plugin folders")));
            continue;
        }
        match package(root, &name, owner, namespace) {
            Ok(package) => packages.push(package),
            Err(error) => left_out.push((name, error)),
        }
    }
    (packages, left_out)
}

/// Build side, for `korri-plugin-dev` before it builds programs: admits a
/// plugin folder's declaration with the code korrid uses for a plugin
/// folder on the device, each declared path standing in for its resolved
/// file. The device still checks the folder, `programs.json`, and the
/// registry that the plugin joins. `sources` is the inventory `korri-publish
/// dev-programs` takes. The error is korrid's text.
pub fn check_declaration(
    source_root: &Path,
    sources: &[String],
    namespace: &str,
) -> Result<String, String> {
    let mut package = folder_package(String::new(), source_root.to_path_buf(), sources.to_vec());
    let json = crate::plugin::evaluate_package(&package).map_err(|e| e.to_string())?;
    native_free(&json)?;
    let declaration: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let name = declaration["name"].as_str().unwrap_or_default();
    package.id = format!("{namespace}:{name}");
    for (program, paths) in declared_paths(&json)? {
        for key in paths.keys() {
            package.files.insert(
                format!("{program}/{key}"),
                PathBuf::from("/nix/store/unresolved"),
            );
        }
    }
    crate::plugin::admit_evaluated(&package, &json).map_err(|e| e.to_string())?;
    Ok(package.id)
}

fn folder_package(id: String, package: PathBuf, sources: Vec<String>) -> EnabledPackage {
    EnabledPackage {
        id,
        sources,
        package,
        files: BTreeMap::new(),
        entry: ENTRY.into(),
        requires: Vec::new(),
        hosts: Vec::new(),
        credential_host: None,
        credential_token_url: None,
    }
}

/// Each declared program's paths, from the evaluated declaration. The
/// registry checks the rest of the shape when it admits the plugin.
fn declared_paths(json: &str) -> Result<BTreeMap<String, BTreeMap<String, String>>, String> {
    let declaration: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let programs = declaration
        .get("programs")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let programs: BTreeMap<String, ProgramDeclaration> =
        serde_json::from_value(programs).map_err(|e| format!("programs: {e}"))?;
    Ok(programs
        .into_iter()
        .map(|(name, program)| (name, program.paths))
        .collect())
}

/// The DNS names the declaration's `hosts` export names (ADR 0113). The
/// registry admits them only for a `@dev` plugin and checks their shape.
fn declared_hosts(json: &str) -> Result<Vec<String>, String> {
    let declaration: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    match declaration.get("hosts") {
        None => Ok(Vec::new()),
        Some(hosts) => serde_json::from_value(hosts.clone()).map_err(|e| format!("hosts: {e}")),
    }
}

/// Nothing runs a plugin folder's native units or account program yet: such
/// a plugin stays a plugin host package (ADR 0107, "What is built").
fn native_free(json: &str) -> Result<(), String> {
    let declaration: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let services = declaration["services"]
        .as_array()
        .is_some_and(|s| !s.is_empty());
    if services || declaration.get("account").is_some() {
        return Err(
            "a plugin folder cannot declare services or an account yet; keep this plugin a plugin host package"
                .into(),
        );
    }
    Ok(())
}

fn namespace_of(folder: &Path, owner: u32, namespace: Namespace) -> Result<String, String> {
    let recorded = match namespace {
        Namespace::Fixed(fixed) => return Ok(fixed.to_owned()),
        Namespace::Recorded => folder.join(NAMESPACE_FILE),
    };
    let bytes = protected_file(&recorded, owner, 128)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "namespace must be UTF-8")?;
    let namespace = text.strip_suffix('\n').unwrap_or(text);
    if namespace == NAMESPACE
        || !namespace
            .strip_prefix('@')
            .is_some_and(|name| is_segment(name))
    {
        return Err(format!(
            "{} must hold one namespace such as @korri, not @dev",
            recorded.display()
        ));
    }
    Ok(namespace.to_owned())
}

fn package(
    root: &Path,
    name: &str,
    owner: u32,
    namespace: Namespace,
) -> Result<EnabledPackage, String> {
    let folder = root.join(name);
    protected_directory(&folder, owner)?;
    let source = folder.join(SOURCE_FOLDER);
    protected_directory(&source, owner)?;
    let id = format!("{}:{name}", namespace_of(&folder, owner, namespace)?);
    let mut package = folder_package(id, source.clone(), sources(&source, owner)?);
    let resolved = programs(&folder.join(PROGRAMS_FILE), owner)?;
    let json = crate::plugin::evaluate_package(&package).map_err(|e| e.to_string())?;
    native_free(&json)?;
    package.hosts = declared_hosts(&json)?;
    let declared = declared_paths(&json)?;
    if !declared.keys().eq(resolved.keys()) {
        return Err(format!(
            "{} resolved programs do not match its programs export",
            package.id
        ));
    }
    for (program, paths) in declared {
        let (kind, built) = &resolved[&program];
        if *kind == "appimage" && paths.len() != 1 {
            return Err(format!(
                "program {program}: an AppImage is one executable, but the program names {} paths",
                paths.len()
            ));
        }
        for (key, path) in paths {
            let file = if *kind == "appimage" {
                built.clone()
            } else {
                built.join(path)
            };
            package.files.insert(format!("{program}/{key}"), file);
        }
    }
    Ok(package)
}

/// The launch path's view of a plugin folder: `None` when `package` is not a
/// folder's source (`<root>/<name>/plugin` of either root), else its source
/// inventory and files, checked as when the registry loaded it. A plugin
/// folder has no `manifest.json`; this takes its place.
pub fn launch_package(
    package: &Path,
) -> Option<Result<(Vec<String>, BTreeMap<String, PathBuf>), String>> {
    launch_package_in(
        Path::new(DIRECTORY),
        package,
        0,
        Namespace::Fixed(NAMESPACE),
    )
    .or_else(|| {
        launch_package_in(
            Path::new(PRODUCT_DIRECTORY),
            package,
            0,
            Namespace::Recorded,
        )
    })
}

fn launch_package_in(
    root: &Path,
    package: &Path,
    owner: u32,
    namespace: Namespace,
) -> Option<Result<(Vec<String>, BTreeMap<String, PathBuf>), String>> {
    let folder = package.parent()?;
    if package.file_name()? != SOURCE_FOLDER || folder.parent()? != root {
        return None;
    }
    let name = folder.file_name()?.to_str()?;
    Some((|| {
        protected_directory(root, owner)?;
        let package = self::package(root, name, owner, namespace)?;
        Ok((package.sources, package.files))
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

fn protected_file(path: &Path, owner: u32, limit: u64) -> Result<Vec<u8>, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() || metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
        return Err(format!(
            "{} must be a protected regular file",
            path.display()
        ));
    }
    if metadata.len() > limit {
        return Err(format!("{} exceeds {limit} bytes", path.display()));
    }
    fs::read(path).map_err(|e| e.to_string())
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

/// The resolved file: each program name to its resolved kind and its build,
/// in the Nix store, written by the install command after `nix copy`.
fn programs(path: &Path, owner: u32) -> Result<BTreeMap<String, (&'static str, PathBuf)>, String> {
    let bytes = protected_file(path, owner, PROGRAMS_BYTES)?;
    let resolved: BTreeMap<String, ResolvedProgram> =
        serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut programs = BTreeMap::new();
    for (name, program) in &resolved {
        let kind = match program {
            ResolvedProgram::Nix(_) => "nix",
            ResolvedProgram::Appimage(_) => "appimage",
        };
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
        programs.insert(name.clone(), (kind, program.to_path_buf()));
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
        export const programs = { play: { nix: { flake: 'path:/x#play' }, paths: { run: 'bin/play', data: 'share/play' } } }\n\
        export const runners = { play: { program: 'play/run', steps: [{ key: 'game', label }] } }\n\
        export const handlers = { 'launch.prepare': (input) => ({ command: input.program, args: [] }),\n\
          'settings.render': () => ({ files: [] }) }";

    #[test]
    fn a_dev_folder_loads_as_an_enabled_dev_plugin_with_its_programs_as_files() {
        let (root, owner) = tree();
        write_plugin(
            root.path(),
            "game",
            SOURCE,
            r#"{"play":{"nix":"/nix/store/abc-play"}}"#,
        );
        let packages = packages_in(root.path(), owner);
        assert_eq!(packages.len(), 1);
        let package = &packages[0];
        assert_eq!(package.id, "@dev:game");
        assert_eq!(package.sources, ["lib/steps.ts", "plugin.ts"]);
        assert_eq!(
            package.files,
            BTreeMap::from([
                (
                    "play/data".into(),
                    PathBuf::from("/nix/store/abc-play/share/play")
                ),
                (
                    "play/run".into(),
                    PathBuf::from("/nix/store/abc-play/bin/play")
                ),
            ])
        );
        let registry =
            crate::plugin::PluginRegistry::from_installed(packages).expect("dev plugin loads");
        let runner = registry.native_runner("@dev:game/play").unwrap();
        assert_eq!(runner.steps.as_ref().unwrap()[0].label, "Starting");
        assert_eq!(
            registry
                .installed_file("@dev:game/play", "play/run")
                .unwrap(),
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
            r#"{"play":{"nix":"/nix/store/abc-play"}}"#,
        );
        let package = root.path().join("game").join(SOURCE_FOLDER);
        let dev = Namespace::Fixed(NAMESPACE);
        let (sources, programs) = launch_package_in(root.path(), &package, owner, dev)
            .expect("a dev plugin folder")
            .expect("it loads");
        assert_eq!(sources, ["lib/steps.ts", "plugin.ts"]);
        assert_eq!(
            programs["play/run"],
            PathBuf::from("/nix/store/abc-play/bin/play")
        );
        // Any other folder is not a dev plugin.
        for other in [
            root.path().join("game"),
            root.path().join("game/plugin/lib"),
            PathBuf::from("/nix/store/abc-plugin/plugin"),
        ] {
            assert!(launch_package_in(root.path(), &other, owner, dev).is_none());
        }
        // A folder that turned writable after the rescan is refused at launch.
        fs::set_permissions(&package, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(launch_package_in(root.path(), &package, owner, dev)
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
        let (packages, left_out) = scan(root.path(), owner, Namespace::Fixed(NAMESPACE));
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
                ("p127", "more than 128 plugin folders"),
                ("p128", "more than 128 plugin folders"),
                ("p129", "more than 128 plugin folders"),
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
            check_declaration(folder.path(), &sources, NAMESPACE).unwrap(),
            "@dev:game"
        );
        assert_eq!(
            check_declaration(folder.path(), &sources, "@korri").unwrap(),
            "@korri:game"
        );
        // A runner whose program is not declared fails here, before a build,
        // with the device's error text.
        write(&SOURCE.replace("program: 'play/run'", "program: 'play/other'"));
        let error = check_declaration(folder.path(), &sources, NAMESPACE).unwrap_err();
        assert_eq!(
            error,
            "plugin evaluation failed: runner play requires file play/other in its own package"
        );
        // A shape the device refuses.
        write(&SOURCE.replace("flake: 'path:/x#play'", "flake: 'path:/x#play', pin: 'x'"));
        let error = check_declaration(folder.path(), &sources, NAMESPACE).unwrap_err();
        assert!(error.contains("pin"), "{error}");
    }

    #[test]
    fn programs_take_the_approved_shape_in_any_namespace() {
        let json = r#"{"name":"game","programs":{"play":{"nix":{"flake":"path:/x#play"},"paths":{"run":"bin/play"}}}}"#;
        for namespace in [NAMESPACE, "@korri", "@simonwjackson"] {
            crate::plugin::decode_plugin_declaration(namespace, json).expect(namespace);
        }
        for shape in [
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:mgba-emu/mgba"},"paths":{"run":"mgba"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r","asset":"*-x64.appimage"},"nix":{"flake":"x"},"paths":{"run":"bin/x","data":"share/x/a.json"}}}}"#,
        ] {
            crate::plugin::decode_plugin_declaration(NAMESPACE, shape).expect(shape);
        }
        for shape in [
            r#"{"name":"game","programs":{"play":{"paths":{"run":"bin/x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x"},"paths":{}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x","run":"bin/x"},"paths":{"run":"bin/x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x"},"paths":{"run":"/bin/x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x"},"paths":{"run":"../x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x"},"paths":{"run":"bin//x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"nix":{"flake":"x"},"paths":{"Run":"bin/x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{},"paths":{"run":"x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"mgba-emu/mgba"},"paths":{"run":"x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r/x"},"paths":{"run":"x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:../r"},"paths":{"run":"x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r","asset":""},"paths":{"run":"x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"appimage":{"release":"github:o/r","tag":"1.0"},"paths":{"run":"x"}}}}"#,
            r#"{"name":"game","programs":{"play":{"flatpak":{"app":"x"},"paths":{"run":"x"}}}}"#,
            r#"{"name":"game","programs":{"Play":{"nix":{"flake":"x"},"paths":{"run":"x"}}}}"#,
        ] {
            assert!(
                crate::plugin::decode_plugin_declaration(NAMESPACE, shape).is_err(),
                "{shape}"
            );
        }
        assert!(is_file_key("tailscale/account") && is_file_key("program"));
        for key in ["a/b/c", "/a", "a/", "@korri:x/y", "A/b"] {
            assert!(!is_file_key(key), "{key}");
        }
    }

    #[test]
    fn a_plugin_folder_with_services_or_an_account_is_left_out_with_its_reason() {
        let (root, owner) = tree();
        for (name, export) in [
            ("svc", "export const services = ['play/run']"),
            (
                "acct",
                "export const account = { title: 'T', program: 'play/run' }",
            ),
        ] {
            let source = format!(
                "{}\n{export}",
                SOURCE.replace("'game'", &format!("'{name}'"))
            );
            write_plugin(
                root.path(),
                name,
                &source,
                r#"{"play":{"nix":"/nix/store/a"}}"#,
            );
        }
        let (packages, left_out) = scan(root.path(), owner, Namespace::Fixed(NAMESPACE));
        assert!(packages.is_empty());
        assert_eq!(left_out.len(), 2);
        for (_, reason) in &left_out {
            assert!(
                reason.contains("cannot declare services or an account"),
                "{reason}"
            );
        }
    }

    #[test]
    fn a_plugin_folder_must_resolve_exactly_its_declared_programs() {
        let (root, owner) = tree();
        write_plugin(
            root.path(),
            "game",
            SOURCE,
            r#"{"play":{"nix":"/nix/store/a"},"extra":{"nix":"/nix/store/b"}}"#,
        );
        write_plugin(
            root.path(),
            "none",
            &SOURCE.replace("'game'", "'none'"),
            "{}",
        );
        let (packages, left_out) = scan(root.path(), owner, Namespace::Fixed(NAMESPACE));
        assert!(packages.is_empty());
        assert_eq!(
            left_out,
            [
                (
                    "game".to_owned(),
                    "@dev:game resolved programs do not match its programs export".to_owned()
                ),
                (
                    "none".to_owned(),
                    "@dev:none resolved programs do not match its programs export".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_product_folder_loads_in_its_recorded_namespace_beside_its_pin_and_previous() {
        let (root, owner) = tree();
        write_plugin(
            root.path(),
            "game",
            SOURCE,
            r#"{"play":{"nix":"/nix/store/new-play"}}"#,
        );
        // The install command's previous build and GC roots: korrid reads none.
        fs::write(
            root.path().join("game/programs.previous.json"),
            r#"{"play":{"nix":"/nix/store/old-play"}}"#,
        )
        .unwrap();
        fs::create_dir(root.path().join("game/roots")).unwrap();
        let recorded = Namespace::Recorded;
        // No namespace record: left out with its reason.
        let (packages, left_out) = scan(root.path(), owner, recorded);
        assert!(packages.is_empty());
        assert!(left_out[0].1.contains("namespace"), "{left_out:?}");
        for refused in ["@dev\n", "korri\n", "@Korri\n", "@korri\n@other\n"] {
            fs::write(root.path().join("game/namespace"), refused).unwrap();
            assert!(scan(root.path(), owner, recorded).0.is_empty(), "{refused}");
        }
        fs::write(root.path().join("game/namespace"), "@simonwjackson\n").unwrap();
        let (packages, left_out) = scan(root.path(), owner, recorded);
        assert!(left_out.is_empty(), "{left_out:?}");
        assert_eq!(packages[0].id, "@simonwjackson:game");
        assert_eq!(
            packages[0].files["play/run"],
            PathBuf::from("/nix/store/new-play/bin/play")
        );
        let registry = crate::plugin::PluginRegistry::from_installed(packages).unwrap();
        assert!(registry.native_runner("@simonwjackson:game/play").is_ok());
        // The launch path reads the same folder under the same namespace.
        let source = root.path().join("game").join(SOURCE_FOLDER);
        let (_, files) = launch_package_in(root.path(), &source, owner, recorded)
            .unwrap()
            .unwrap();
        assert_eq!(
            files["play/run"],
            PathBuf::from("/nix/store/new-play/bin/play")
        );
        // A namespace record others can write is no record.
        fs::set_permissions(
            root.path().join("game/namespace"),
            fs::Permissions::from_mode(0o666),
        )
        .unwrap();
        assert!(scan(root.path(), owner, recorded).0.is_empty());
    }

    const APPIMAGE_SOURCE: &str = "export const name = 'game'\n\
        export const programs = { play: { appimage: { release: 'github:mgba-emu/mgba' }, paths: { run: 'mgba' } } }\n\
        export const runners = { play: { program: 'play/run' } }\n\
        export const handlers = { 'launch.prepare': (input) => ({ command: input.program, args: [] }),\n\
          'settings.render': () => ({ files: [] }) }";
    const SHA: &str = "sha256:fdf0a5c1588e1606c38315735cf48a9f9dca3573f32a3947ebc956f8297e85cd";

    #[test]
    fn a_resolved_appimage_gives_its_one_path_the_program_that_runs_it() {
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
            registry
                .installed_file("@dev:game/play", "play/run")
                .unwrap(),
            PathBuf::from("/nix/store/abc-play-appimage")
        );
        // A program with two paths cannot take an AppImage: it is one file.
        let two = APPIMAGE_SOURCE.replace(
            "paths: { run: 'mgba' }",
            "paths: { run: 'mgba', data: 'x' }",
        );
        write_plugin(root.path(), "game", &two, &resolved);
        let (packages, left_out) = scan(root.path(), owner, Namespace::Fixed(NAMESPACE));
        assert!(packages.is_empty());
        assert!(left_out[0].1.contains("names 2 paths"), "{left_out:?}");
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

    #[test]
    fn a_dev_folder_reaches_the_hosts_it_names_and_a_product_folder_is_refused_them() {
        let source = "export const name = 'ossicle'\n\
            export const hosts = ['ossicle.example.net']\n\
            export const programs = { player: { nix: { flake: 'path:/x#player' }, paths: { run: 'bin/player' } } }\n\
            export const players = { gst: { program: 'player/run' } }";
        let programs = r#"{"player":{"nix":"/nix/store/abc-player"}}"#;
        let (root, owner) = tree();
        write_plugin(root.path(), "ossicle", source, programs);
        let packages = packages_in(root.path(), owner);
        assert_eq!(packages[0].hosts, ["ossicle.example.net"]);
        let registry = crate::plugin::PluginRegistry::from_installed(packages).unwrap();
        assert_eq!(
            registry.plugin_hosts("@dev:ossicle"),
            ["ossicle.example.net"]
        );
        let player = registry.listening_player().unwrap();
        assert_eq!(
            registry
                .installed_file(&player.id, &player.program)
                .unwrap(),
            PathBuf::from("/nix/store/abc-player/bin/player")
        );
        let (product, owner) = tree();
        write_plugin(product.path(), "ossicle", source, programs);
        fs::write(product.path().join("ossicle/namespace"), "@simonwjackson\n").unwrap();
        let (packages, _) = scan(product.path(), owner, Namespace::Recorded);
        let error = crate::plugin::PluginRegistry::from_installed(packages)
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("only a @dev plugin may declare hosts"),
            "{error}"
        );
    }
}
