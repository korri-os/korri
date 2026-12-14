//! A plugin folder on disk (ADR 0107), read one way by korrid
//! (`dev_plugins`) and by the root plugin host, which runs a product
//! folder's services (ADR 0117). Only `std` and `serde`: the plugin host
//! includes this file as it includes `plugin_references.rs`.
//!
//! ```text
//! <root>/<name>/
//!   plugin/          the plugin folder: plugin.ts + imports
//!   programs.json    {"<program>": {"<kind>": …}}, written by the install command
//!   namespace        product root only: `@<namespace>`
//! ```
//!
//! `programs.json` names, for each program, the one kind that the install
//! command resolved for this device and the build it gave: `{"nix":
//! "/nix/store/…"}` (the build's root) or `{"appimage": {"url", "sha256",
//! "path"}}`, where `url` and `sha256` pin the release file and `path` is the
//! program that runs it.
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// The product root. Not under `/var/lib/korri-plugin-host`: that host's
/// recovery refuses entries it does not own in its state root.
pub const PRODUCT_DIRECTORY: &str = "/var/lib/korri-plugins";
pub const SOURCE_FOLDER: &str = "plugin";
pub const ENTRY: &str = "plugin.ts";
pub const PROGRAMS_FILE: &str = "programs.json";
pub const NAMESPACE_FILE: &str = "namespace";
const PROGRAMS_BYTES: u64 = 64 * 1024;
// The suffixes of korri-publish's candidates (plugin-host source_publish.rs);
// an installed folder holds only what its source archive shipped.
const SOURCE_SUFFIXES: [&str; 5] = [".ts", ".js", ".mjs", ".cjs", ".json"];
const SOURCE_ENTRIES: usize = 512;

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

/// A resolved program: its kind (`nix` or `appimage`) and its build.
pub type Resolved = BTreeMap<String, (&'static str, PathBuf)>;

pub fn protected_directory(path: &Path, owner: u32) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_dir() || metadata.uid() != owner || metadata.mode() & 0o022 != 0 {
        return Err(format!(
            "{} must be a directory of its owner, not writable by others",
            path.display()
        ));
    }
    Ok(())
}

pub fn protected_file(path: &Path, owner: u32, limit: u64) -> Result<Vec<u8>, String> {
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

/// The namespace recorded beside a product folder, as written: the caller
/// checks its grammar.
pub fn recorded_namespace(folder: &Path, owner: u32) -> Result<String, String> {
    let bytes = protected_file(&folder.join(NAMESPACE_FILE), owner, 128)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "namespace must be UTF-8")?;
    Ok(text.strip_suffix('\n').unwrap_or(text).to_owned())
}

/// The plugin folder's source inventory, sorted: every regular file with a
/// source suffix, as `source-package.py` selects it. Symlinks are refused.
pub fn sources(source: &Path, owner: u32) -> Result<Vec<String>, String> {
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
pub fn programs(path: &Path, owner: u32) -> Result<Resolved, String> {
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

/// Each declared path `<program>/<key>` as its file on this device: the
/// path inside a Nix build, or the program that runs an AppImage. The
/// resolved programs must be exactly the declared ones.
pub fn files(
    plugin: &str,
    declared: BTreeMap<String, BTreeMap<String, String>>,
    resolved: &Resolved,
) -> Result<BTreeMap<String, PathBuf>, String> {
    if !declared.keys().eq(resolved.keys()) {
        return Err(format!(
            "{plugin} resolved programs do not match its programs export"
        ));
    }
    let mut files = BTreeMap::new();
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
            files.insert(format!("{program}/{key}"), file);
        }
    }
    Ok(files)
}
