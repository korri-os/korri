//! `korri-publish repository OUTPUT_DIR FOLDER…` (ADR 0107, plugin
//! sources): writes one plugin source, a flat folder of static files that
//! any web server, file share, USB stick or release page can serve. For each
//! plugin folder it writes the archive of the folder's source, builds each
//! Nix program for each system with Nix, and writes every build's closure as
//! a signed Nix binary cache beside `catalog.json`. With `--upstream-cache`,
//! paths that cache already serves are left out; a device substitutes them
//! from its own configured caches. Nothing here names a host.
use crate::{process, sources};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

/// The files `plugin.ts` may import from (`plugin_folder.rs` on the device):
/// source files by suffix, never `manifest.json`.
const SOURCE_SUFFIXES: [&str; 5] = [".ts", ".js", ".mjs", ".cjs", ".json"];
const SOURCE_ENTRIES: usize = 512;
/// The cache is the source's own folder: `nix-cache-info`, narinfos and
/// NARs beside `catalog.json`, with no subfolder, so a flat file list (a
/// release page) serves it as well as a web server does.
const CACHE: &str = ".";

pub struct PublishArgs<'a> {
    pub nix: &'a Path,
    /// `korrid-dev-declaration`, when the caller has it: korrid's own
    /// admission of each folder before anything is built.
    pub declaration: Option<&'a Path>,
    pub secret_key: Option<&'a Path>,
    pub namespace: &'a str,
    pub release: &'a str,
    pub systems: &'a [String],
    /// Binary caches whose paths the source leaves out.
    pub upstream: &'a [String],
    /// `--override-input NAME FLAKE` for every program's flake: an input
    /// the publisher holds outside the repository (Steam's engine map).
    pub overrides: &'a [(String, String)],
    pub output: &'a Path,
    pub folders: &'a [PathBuf],
}

/// One declared program, as `plugin.ts` exports it (ADR 0107).
#[derive(serde::Deserialize)]
struct Program {
    #[serde(default)]
    nix: Option<NixKind>,
    #[serde(default)]
    appimage: Option<serde_json::Value>,
    paths: BTreeMap<String, String>,
}

#[derive(serde::Deserialize)]
struct NixKind {
    flake: String,
}

pub fn publish(args: &PublishArgs<'_>) -> Result<sources::Index, String> {
    if !args
        .namespace
        .strip_prefix('@')
        .is_some_and(sources::is_segment)
        || args.namespace == "@dev"
    {
        return Err("--namespace must be a namespace such as @korri, not @dev".into());
    }
    if args.systems.is_empty() {
        return Err("publish needs at least one --system".into());
    }
    if args.output.exists()
        && fs::read_dir(args.output)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err(format!(
            "{} is not empty: a publish writes a whole source",
            args.output.display()
        ));
    }
    fs::create_dir_all(args.output).map_err(|e| e.to_string())?;
    let mut records = Vec::new();
    let mut builds = Vec::new();
    for folder in args.folders {
        let (record, paths) = publish_folder(args, folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        records.push(record);
        builds.extend(paths);
    }
    records.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    let mut index = sources::Index {
        cache_url: None,
        public_key: None,
        records,
    };
    if !builds.is_empty() {
        let key = args
            .secret_key
            .ok_or("Nix programs need --secret-key to sign the source's cache")?;
        index.public_key = Some(public_key(args.nix, key)?);
        copy_to_cache(args.nix, key, args.output, &builds, args.upstream)?;
        index.cache_url = Some(CACHE.into());
    }
    index.validate()?;
    let mut json = serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?;
    json.push(b'\n');
    write_new(&args.output.join(sources::INDEX), &json)?;
    Ok(index)
}

fn publish_folder(
    args: &PublishArgs<'_>,
    folder: &Path,
) -> Result<(sources::Record, Vec<String>), String> {
    let folder = fs::canonicalize(folder).map_err(|e| e.to_string())?;
    let inventory = inventory(&folder)?;
    if let Some(declaration) = args.declaration {
        let admitted = process::run(
            declaration,
            [
                "--namespace".to_owned(),
                args.namespace.to_owned(),
                folder.display().to_string(),
            ]
            .into_iter()
            .chain(inventory.iter().cloned()),
            Duration::from_secs(120),
        )?;
        if !admitted.success {
            return Err(format!(
                "korrid refuses the folder: {}",
                admitted.stderr.trim()
            ));
        }
    }
    let snapshot =
        crate::script::source::SourceSnapshot::package_plugin(&folder, "plugin.ts", &inventory)?;
    let declaration: serde_json::Value =
        serde_json::from_str(&crate::script::eval_plugin_snapshot(&snapshot)?)
            .map_err(|e| e.to_string())?;
    let name = declaration["name"]
        .as_str()
        .filter(|name| sources::is_segment(name))
        .ok_or("plugin.ts must export a lowercase name")?
        .to_owned();
    let text = |key: &str| declaration[key].as_str().map(str::to_owned);
    let programs: BTreeMap<String, Program> = serde_json::from_value(
        declaration
            .get("programs")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({})),
    )
    .map_err(|e| format!("programs: {e}"))?;
    let mut built = BTreeMap::new();
    let mut paths = Vec::new();
    for (program, declared) in &programs {
        let mut systems = BTreeMap::new();
        for system in args.systems {
            let Some(nix) = &declared.nix else {
                if declared.appimage.is_some() {
                    return Err(format!(
                        "program {program}: AppImage programs are not published yet; give it a nix kind"
                    ));
                }
                return Err(format!("program {program} names no kind"));
            };
            let Some(out) = build(args.nix, &folder, &nix.flake, system, args.overrides)
                .map_err(|e| format!("program {program} for {system}: {e}"))?
            else {
                eprintln!("korri-publish: {name}: program {program} has no {system} build");
                continue;
            };
            for relative in declared.paths.values() {
                if !Path::new(&out).join(relative).exists() {
                    return Err(format!(
                        "program {program}: {out}/{relative} does not exist"
                    ));
                }
            }
            paths.push(out.clone());
            systems.insert(
                system.clone(),
                sources::Build::Nix(sources::NixBuild { store_path: out }),
            );
        }
        built.insert(program.clone(), systems);
    }
    let archive = archive(&folder, &inventory)?;
    let sha256 = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(&archive))
    };
    let file = format!("{name}-{}.tar", &sha256[..16]);
    write_new(&args.output.join(&file), &archive)?;
    Ok((
        sources::Record {
            plugin_id: format!("{}:{name}", args.namespace),
            title: text("title"),
            description: text("description"),
            release_version: args.release.to_owned(),
            archive_url: file,
            archive_sha256: sha256,
            programs: built,
        },
        paths,
    ))
}

/// The files the folder ships, sorted: `plugin.ts` and what it imports
/// (`script::plugin_files`), read from the folder's source files. Tests,
/// fixtures and data that `plugin.ts` does not import stay behind. A
/// symlink is refused: the device refuses one too.
pub fn inventory(folder: &Path) -> Result<Vec<String>, String> {
    let candidates = candidates(folder)?;
    let snapshot =
        crate::script::source::SourceSnapshot::package_plugin(folder, "plugin.ts", &candidates)?;
    crate::script::plugin_files(&snapshot)
}

/// Every source file in the folder, by the device's inventory rules: the
/// set `plugin.ts` may import from.
fn candidates(folder: &Path) -> Result<Vec<String>, String> {
    let mut selected = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        for entry in fs::read_dir(folder.join(&relative)).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "source names must be UTF-8")?;
            let child = relative.join(&name);
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                return Err(format!(
                    "source must not contain symlinks: {}",
                    child.display()
                ));
            }
            if kind.is_dir() {
                pending.push(child);
            } else if kind.is_file()
                && child != Path::new("manifest.json")
                && SOURCE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
            {
                selected.push(
                    child
                        .to_str()
                        .ok_or("source names must be UTF-8")?
                        .to_owned(),
                );
            }
        }
    }
    if selected.len() > SOURCE_ENTRIES {
        return Err(format!("source inventory exceeds {SOURCE_ENTRIES} entries"));
    }
    selected.sort();
    Ok(selected)
}

/// The folder's source as a tar a device unpacks: sorted regular files, mode
/// 0644, owner 0, time 0, so the same source gives the same bytes.
pub fn archive(folder: &Path, inventory: &[String]) -> Result<Vec<u8>, String> {
    let mut builder = tar::Builder::new(Vec::new());
    builder.mode(tar::HeaderMode::Deterministic);
    for name in inventory {
        let bytes = fs::read(folder.join(name)).map_err(|e| format!("{name}: {e}"))?;
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_entry_type(tar::EntryType::Regular);
        builder
            .append_data(&mut header, name, bytes.as_slice())
            .map_err(|e| format!("{name}: {e}"))?;
    }
    builder.into_inner().map_err(|e| e.to_string())
}

/// Builds `flake` (relative to the folder when it is a path) for `system`.
/// `None` when the flake has no such output for that system: the program is
/// published without that system.
fn build(
    nix: &Path,
    folder: &Path,
    flake: &str,
    system: &str,
    overrides: &[(String, String)],
) -> Result<Option<String>, String> {
    let (reference, attribute) = flake
        .split_once('#')
        .ok_or_else(|| format!("{flake} names no output (#<attr>)"))?;
    let reference = if reference.starts_with('.') || reference.starts_with('/') {
        fs::canonicalize(folder.join(reference))
            .map_err(|e| format!("{reference}: {e}"))?
            .display()
            .to_string()
    } else {
        reference.to_owned()
    };
    let overrides: Vec<String> = overrides
        .iter()
        .flat_map(|(name, flake)| ["--override-input".to_owned(), name.clone(), flake.clone()])
        .collect();
    let exists = process::run(
        nix,
        [
            "eval".to_owned(),
            "--json".to_owned(),
            format!("{reference}#packages.{system}"),
            "--apply".to_owned(),
            format!(
                "packages: packages ? {}",
                serde_json::to_string(attribute).unwrap()
            ),
        ]
        .into_iter()
        .chain(overrides.iter().cloned()),
        Duration::from_secs(600),
    )?;
    if !exists.success {
        return Err(format!("nix eval failed: {}", exists.stderr.trim()));
    }
    if exists.stdout.trim() != "true" {
        return Ok(None);
    }
    let built = process::run_no_deadline(
        nix,
        [
            "build".to_owned(),
            "--no-link".to_owned(),
            "--json".to_owned(),
            format!("{reference}#packages.{system}.{attribute}"),
        ]
        .into_iter()
        .chain(overrides),
    )?;
    if !built.success {
        return Err(format!("nix build failed: {}", built.stderr.trim()));
    }
    let result: serde_json::Value =
        serde_json::from_str(&built.stdout).map_err(|e| format!("nix build output: {e}"))?;
    let outputs = &result[0]["outputs"];
    let out = outputs["out"]
        .as_str()
        .or_else(|| outputs.as_object()?.values().next()?.as_str())
        .ok_or("nix build named no output")?;
    Ok(Some(out.to_owned()))
}

fn public_key(nix: &Path, secret_key: &Path) -> Result<String, String> {
    let secret = fs::read(secret_key).map_err(|e| format!("{}: {e}", secret_key.display()))?;
    let mut child = std::process::Command::new(nix)
        .args(["key", "convert-secret-to-public"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(&secret)
        .map_err(|e| e.to_string())?;
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "nix key convert-secret-to-public: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Writes the builds' closures as a signed binary cache in `output`, flat:
/// Nix writes NARs under `nar/`, and each narinfo's `URL` is moved to the
/// file beside it. `URL` is outside the signed fingerprint.
fn copy_to_cache(
    nix: &Path,
    secret_key: &Path,
    output: &Path,
    paths: &[String],
    upstream: &[String],
) -> Result<(), String> {
    // A binary cache refuses a path whose references it lacks, so the whole
    // closure goes in first and the paths an upstream cache serves come out
    // after.
    let key = fs::canonicalize(secret_key).map_err(|e| e.to_string())?;
    let store = format!(
        "file://{}?compression=zstd&secret-key={}",
        fs::canonicalize(output)
            .map_err(|e| e.to_string())?
            .display(),
        key.display()
    );
    let copied = process::run_no_deadline(
        nix,
        ["copy", "--no-check-sigs", "--to", &store]
            .into_iter()
            .map(str::to_owned)
            .chain(paths.iter().cloned()),
    )?;
    if !copied.success {
        return Err(format!(
            "nix copy to the source's cache: {}",
            copied.stderr.trim()
        ));
    }
    if !upstream.is_empty() {
        let curl = std::env::var_os("KORRI_PLUGIN_CURL")
            .map(PathBuf::from)
            .ok_or("--upstream-cache needs curl (KORRI_PLUGIN_CURL)")?;
        let narinfos: Vec<String> = fs::read_dir(output)
            .map_err(|e| e.to_string())?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.ends_with(".narinfo"))
            .collect();
        for cache in upstream {
            let served = served_by(&curl, cache, &narinfos)?;
            for name in served {
                let narinfo = output.join(&name);
                let Ok(text) = fs::read_to_string(&narinfo) else {
                    continue;
                };
                if let Some(nar) = text.lines().find_map(|line| line.strip_prefix("URL: ")) {
                    let _ = fs::remove_file(output.join(nar));
                }
                fs::remove_file(&narinfo).map_err(|e| e.to_string())?;
            }
        }
    }
    flatten(output)
}

/// The narinfos `cache` serves: HTTP 200 for `<cache>/<name>`. A 404 is
/// absent; any other answer stops the publish rather than guess.
fn served_by(curl: &Path, cache: &str, narinfos: &[String]) -> Result<Vec<String>, String> {
    let base = cache.trim_end_matches('/');
    let mut served = Vec::new();
    let mut pending: Vec<String> = narinfos.to_vec();
    // A cache that asks to slow down (HTTP 429, 5xx) gets its unanswered
    // names again, fewer at a time, after a pause.
    for attempt in 0..6u32 {
        if pending.is_empty() {
            break;
        }
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(10 * u64::from(attempt)));
        }
        let mut retry = Vec::new();
        for batch in pending.chunks(128) {
            let mut args: Vec<String> = [
                "--silent",
                "--globoff",
                "--location",
                "--head",
                "--parallel",
                "--parallel-max",
                if attempt == 0 { "8" } else { "2" },
                "--max-time",
                "60",
                "--write-out",
                "%{http_code} %{url}\\n",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            for name in batch {
                args.push("--url".into());
                args.push(format!("{base}/{name}"));
                // Each URL needs its own --output with --parallel.
                args.push("--output".into());
                args.push("/dev/null".into());
            }
            let result = process::run(curl, args, Duration::from_secs(900))?;
            let mut answered = std::collections::BTreeSet::new();
            for line in result.stdout.lines() {
                let Some((status, url)) = line.split_once(' ') else {
                    continue;
                };
                let name = url.rsplit('/').next().unwrap_or_default().to_owned();
                match status {
                    "200" => served.push(name.clone()),
                    "404" => {}
                    _ => continue,
                }
                answered.insert(name);
            }
            retry.extend(
                batch
                    .iter()
                    .filter(|name| !answered.contains(*name))
                    .cloned(),
            );
        }
        pending = retry;
    }
    if let Some(name) = pending.first() {
        return Err(format!(
            "{base}/{name}: no 200 or 404 after retries ({} names unanswered)",
            pending.len()
        ));
    }
    Ok(served)
}

fn flatten(output: &Path) -> Result<(), String> {
    let nar = output.join("nar");
    for entry in fs::read_dir(output).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path
            .extension()
            .is_none_or(|extension| extension != "narinfo")
        {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let flat: String = text
            .lines()
            .map(|line| match line.strip_prefix("URL: nar/") {
                Some(file) => format!("URL: {file}\n"),
                None => format!("{line}\n"),
            })
            .collect();
        fs::write(&path, flat).map_err(|e| e.to_string())?;
    }
    if nar.is_dir() {
        for entry in fs::read_dir(&nar).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            fs::rename(entry.path(), output.join(entry.file_name())).map_err(|e| e.to_string())?;
        }
        fs::remove_dir(&nar).map_err(|e| e.to_string())?;
    }
    // The file store also makes empty `log` and `realisations` folders; a
    // folder with anything in it means a cache this source cannot serve flat.
    for entry in fs::read_dir(output).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            fs::remove_dir(&path)
                .map_err(|e| format!("{}: not a flat cache: {e}", path.display()))?;
        }
    }
    Ok(())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inventory_and_archive_follow_the_device_rules_and_are_reproducible() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("fixtures")).unwrap();
        fs::create_dir_all(folder.path().join("lib")).unwrap();
        for (name, text) in [
            (
                "plugin.ts",
                "import type { T } from \"./types\"\n\
                 import { x } from \"./helper\"\n\
                 const n: T = x\n\
                 export const name = \"demo\" + n\n",
            ),
            (
                "helper.ts",
                "import { y } from \"./lib/data.cjs\"\nexport const x = y\n",
            ),
            (
                "lib/data.cjs",
                "module.exports = { y: require(\"./answer.json\").a }\n",
            ),
            ("lib/answer.json", "{\"a\": 1}\n"),
            ("unused.ts", "export const z = 2\n"),
            ("plugin.test.ts", "import { name } from \"./plugin\"\n"),
            ("types.ts", "export type T = number\n"),
            ("fixtures/bench.json", "{}\n"),
            ("manifest.json", "{}\n"),
            ("README.md", "# demo\n"),
            ("program.nix", "{ }\n"),
        ] {
            fs::write(folder.path().join(name), text).unwrap();
        }
        let inventory = inventory(folder.path()).unwrap();
        // Only what plugin.ts imports, transitively: no test, no unused
        // module, no type-only file, no data nothing reads.
        assert_eq!(
            inventory,
            ["helper.ts", "lib/answer.json", "lib/data.cjs", "plugin.ts"]
        );
        let first = archive(folder.path(), &inventory).unwrap();
        assert_eq!(first, archive(folder.path(), &inventory).unwrap());
        let mut names = Vec::new();
        for entry in tar::Archive::new(first.as_slice()).entries().unwrap() {
            let entry = entry.unwrap();
            assert_eq!(entry.header().mode().unwrap(), 0o644);
            names.push(entry.path().unwrap().display().to_string());
        }
        assert_eq!(names, inventory);
        std::os::unix::fs::symlink("plugin.ts", folder.path().join("link.ts")).unwrap();
        assert!(super::inventory(folder.path())
            .unwrap_err()
            .contains("symlinks"));
    }
}
