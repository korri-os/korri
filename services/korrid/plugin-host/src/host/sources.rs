//! Plugin folders from a plugin source (ADR 0107, plugin sources): the
//! device reads the source's `catalog.json`, fetches the record's source
//! archive and its programs' builds by hash, and writes the folder the way
//! `korri-plugin-dev --install` writes one, keeping the previous source and
//! builds for `restore`. The source may be `https://`, `http://` or
//! `file://`; nothing here knows a host.
//!
//! ```text
//! /var/lib/korri-plugins/<name>/
//!   namespace                    the plugin's namespace
//!   source.json                  {source_url, release_version}
//!   plugin/  plugin.previous/    the source, and the one it replaced
//!   programs.json  programs.previous.json  roots/  roots.previous/
//! ```
use super::Host;
use crate::plugin_admin::PluginRefusal as Refusal;
use crate::{
    plugin_folder, process,
    sources::{self, current_platform},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

pub const SOURCE_FILE: &str = "source.json";
const PREVIOUS_SOURCE: &str = "plugin.previous";
const PREVIOUS_PROGRAMS: &str = "programs.previous.json";

/// Where a folder came from: the source's index URL and the release the
/// folder's `plugin/` was installed from.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceRecord {
    pub source_url: String,
    pub release_version: String,
}

/// What the person asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceIntent {
    Install,
    Update,
    Switch,
}

impl Host {
    /// `repository install SOURCE ID`, `repository update ID` and
    /// `repository switch ID SOURCE`: the latest record of `id` in the
    /// source, installed as a plugin folder, then its services started.
    pub fn source_install(
        &self,
        curl: &Path,
        source: Option<&str>,
        id: &str,
        intent: SourceIntent,
    ) -> Result<(), Refusal> {
        crate::declaration::validate_id(id)?;
        let (namespace, name) = id.split_once(':').ok_or("a plugin id is @namespace:name")?;
        let folder = self.paths.folders.join(name);
        let installed = self.source_record(name)?;
        let source = match (intent, source, &installed) {
            (SourceIntent::Install, Some(source), None) => source.to_owned(),
            (SourceIntent::Install, Some(_), Some(record)) => {
                return Err(format!(
                    "{id} is installed from {}; use repository update or switch",
                    record.source_url
                )
                .into())
            }
            (SourceIntent::Update, None, Some(record)) => record.source_url.clone(),
            (SourceIntent::Switch, Some(source), Some(_)) => source.to_owned(),
            (_, _, None) => {
                return Err(format!("{id} is not installed from a plugin source").into())
            }
            _ => return Err("repository install SOURCE ID | update ID | switch ID SOURCE".into()),
        };
        if folder.exists() {
            let recorded = folders_namespace(&folder, self.owner_uid)?;
            if recorded != namespace {
                return Err(format!(
                    "{} holds {recorded}:{name}; one folder per name",
                    folder.display()
                )
                .into());
            }
        }
        let index_url = sources::parse_source(&source)?;
        self.check_binding(namespace, name, index_url.as_str())?;
        let work = tempfile::tempdir().map_err(|e| e.to_string())?;
        let index = fetch_index(curl, &index_url, work.path())?;
        let record = index
            .record(id)
            .ok_or_else(|| format!("{index_url} has no {id}"))?;
        // The source, by hash, unpacked where korrid does not look yet.
        let archive = fetch_archive(curl, &index_url, record, work.path())?;
        directory(&self.paths.folders)?;
        directory(&folder)?;
        let staged = folder.join("plugin.new");
        let _ = fs::remove_dir_all(&staged);
        unpack(&archive, &staged)?;
        let declared = declared_programs(&staged)?;

        // Each program's build for this device, copied from the source's
        // cache and checked against every path the folder declares.
        let system = current_platform();
        let mut resolved = BTreeMap::new();
        if !declared.keys().eq(record.programs.keys()) {
            return Err(
                format!("{id}: the record's programs are not the folder's programs").into(),
            );
        }
        for (program, paths) in &declared {
            let build = record.programs[program]
                .get(system)
                .ok_or_else(|| format!("{id}: program {program} has no build for {system}"))?;
            let sources::Build::Nix(nix) = build else {
                return Err(format!(
                    "{id}: program {program}: AppImage programs are not installed yet"
                )
                .into());
            };
            let cache = sources::resolve(
                &index_url,
                index
                    .cache_url
                    .as_deref()
                    .ok_or("the index names no cache_url")?,
            )?;
            let key = index
                .public_key
                .as_deref()
                .ok_or("the index names no publicKey")?;
            // The build and whatever it references, from the source's cache
            // or the device's own caches; Nix checks each signature.
            self.source_root(
                &folder.join("roots").join(program),
                &nix.store_path,
                Some((&cache, key)),
            )?;
            for relative in paths.values() {
                if !Path::new(&nix.store_path).join(relative).exists() {
                    return Err(format!("{id}: program {program} has no {relative}").into());
                }
            }
            resolved.insert(
                program.clone(),
                serde_json::json!({ "nix": nix.store_path }),
            );
        }

        // Pin: a changed program keeps its build as the previous one.
        let current: BTreeMap<String, serde_json::Value> =
            read_json(&folder.join(plugin_folder::PROGRAMS_FILE))?.unwrap_or_default();
        let previous: BTreeMap<String, serde_json::Value> =
            read_json(&folder.join(PREVIOUS_PROGRAMS))?.unwrap_or_default();
        let mut kept: BTreeMap<String, serde_json::Value> = previous
            .into_iter()
            .filter(|(program, _)| resolved.contains_key(program))
            .collect();
        for (program, build) in &current {
            if resolved.get(program).is_some_and(|new| new != build) {
                kept.insert(program.clone(), build.clone());
                self.source_root(
                    &folder.join("roots.previous").join(program),
                    store_path(build)?,
                    None,
                )?;
            }
        }
        for roots in ["roots", "roots.previous"] {
            prune_roots(&folder.join(roots), &resolved)?;
        }

        // The source: the one it replaces becomes the previous one.
        let live = folder.join(plugin_folder::SOURCE_FOLDER);
        if live.exists() {
            let _ = fs::remove_dir_all(folder.join(PREVIOUS_SOURCE));
            fs::rename(&live, folder.join(PREVIOUS_SOURCE)).map_err(|e| e.to_string())?;
        }
        fs::rename(&staged, &live).map_err(|e| e.to_string())?;
        write_file(
            &folder.join(plugin_folder::NAMESPACE_FILE),
            format!("{namespace}\n").as_bytes(),
        )?;
        write_json(&folder.join(PREVIOUS_PROGRAMS), &kept)?;
        write_json(&folder.join(plugin_folder::PROGRAMS_FILE), &resolved)?;
        write_json(
            &folder.join(SOURCE_FILE),
            &SourceRecord {
                source_url: index_url.to_string(),
                release_version: record.release_version.clone(),
            },
        )?;
        println!(
            "{id} {} from {index_url}: {} program(s) for {system}",
            record.release_version,
            resolved.len()
        );
        self.folder_start(name)
    }

    /// `restore ID` of a folder from a source: its previous source and
    /// builds become current, and the current ones previous, so a second
    /// restore undoes the first. `source.json` keeps naming the release last
    /// installed.
    pub fn source_restore(&self, id: &str) -> Result<(), Refusal> {
        crate::declaration::validate_id(id)?;
        let (_, name) = id.split_once(':').ok_or("a plugin id is @namespace:name")?;
        let folder = self.paths.folders.join(name);
        if folders_namespace(&folder, self.owner_uid)? != id.split_once(':').map_or("", |p| p.0) {
            return Err(format!("{id} is not this folder's plugin").into());
        }
        let previous_source = folder.join(PREVIOUS_SOURCE);
        if !previous_source.is_dir() {
            return Err(format!("{id} has no previous source to restore").into());
        }
        let current: BTreeMap<String, serde_json::Value> =
            read_json(&folder.join(plugin_folder::PROGRAMS_FILE))?.unwrap_or_default();
        let previous: BTreeMap<String, serde_json::Value> =
            read_json(&folder.join(PREVIOUS_PROGRAMS))?.unwrap_or_default();
        let mut restored = current.clone();
        let mut replaced = BTreeMap::new();
        for (program, build) in &previous {
            if let Some(now) = current.get(program) {
                replaced.insert(program.clone(), now.clone());
            }
            restored.insert(program.clone(), build.clone());
        }
        for (program, build) in &restored {
            self.source_root(
                &folder.join("roots").join(program),
                store_path(build)?,
                None,
            )?;
        }
        for (program, build) in &replaced {
            self.source_root(
                &folder.join("roots.previous").join(program),
                store_path(build)?,
                None,
            )?;
        }
        let live = folder.join(plugin_folder::SOURCE_FOLDER);
        let swap = folder.join("plugin.swap");
        let _ = fs::remove_dir_all(&swap);
        fs::rename(&live, &swap).map_err(|e| e.to_string())?;
        fs::rename(&previous_source, &live).map_err(|e| e.to_string())?;
        fs::rename(&swap, &previous_source).map_err(|e| e.to_string())?;
        write_json(&folder.join(PREVIOUS_PROGRAMS), &replaced)?;
        write_json(&folder.join(plugin_folder::PROGRAMS_FILE), &restored)?;
        println!("{id}: previous source and builds restored");
        self.folder_start(name)
    }

    /// Whether `id` names a folder this host installed from a source.
    pub fn source_installed(&self, id: &str) -> bool {
        id.split_once(':')
            .and_then(|(_, name)| self.source_record(name).ok().flatten())
            .is_some()
    }

    pub(super) fn source_record(&self, name: &str) -> Result<Option<SourceRecord>, Refusal> {
        if !sources::is_segment(name) {
            return Err(format!("{name} is not a plugin name").into());
        }
        read_json(&self.paths.folders.join(name).join(SOURCE_FILE)).map_err(Refusal::from)
    }

    /// A namespace belongs to the first source that installed a plugin of
    /// it. Folders without a source (image seeds, korri-plugin-dev) bind
    /// nothing.
    fn check_binding(&self, namespace: &str, name: &str, source: &str) -> Result<(), Refusal> {
        for other in crate::folders::names(&self.paths.folders, self.owner_uid)? {
            if other == name {
                continue;
            }
            let folder = self.paths.folders.join(&other);
            let Ok(recorded) = folders_namespace(&folder, self.owner_uid) else {
                continue;
            };
            if recorded != namespace {
                continue;
            }
            if let Some(record) = self.source_record(&other)? {
                if record.source_url != source {
                    return Err(format!(
                        "{namespace} comes from {} ({namespace}:{other}); a namespace has one source",
                        record.source_url
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    /// A GC root for one build, fetched first when it is missing: from
    /// `cache` (the source's) and the device's configured caches, as
    /// substituters. The device never builds (max-jobs = 0).
    fn source_root(
        &self,
        link: &Path,
        store_path: &str,
        cache: Option<(&Url, &str)>,
    ) -> Result<(), Refusal> {
        directory(link.parent().ok_or("root has no folder")?)?;
        let mut args: Vec<String> = vec!["build".into()];
        if let Some((cache, key)) = cache {
            args.extend([
                "--option".into(),
                "extra-substituters".into(),
                cache.as_str().trim_end_matches('/').into(),
                "--option".into(),
                "extra-trusted-public-keys".into(),
                key.into(),
            ]);
        }
        args.extend([
            "--out-link".into(),
            link.to_str().ok_or("root path is not UTF-8")?.into(),
            store_path.into(),
        ]);
        let rooted = process::run_no_deadline(&self.nix, args)?;
        if !rooted.success {
            return Err(format!("{store_path}: {}", rooted.stderr.trim()).into());
        }
        Ok(())
    }
}

fn folders_namespace(folder: &Path, owner: u32) -> Result<String, Refusal> {
    plugin_folder::recorded_namespace(folder, owner).map_err(Refusal::from)
}

fn store_path(build: &serde_json::Value) -> Result<&str, Refusal> {
    build["nix"]
        .as_str()
        .ok_or_else(|| "only Nix programs are pinned by a source install".into())
}

/// Removes the roots of programs the folder no longer declares.
fn prune_roots(roots: &Path, kept: &BTreeMap<String, serde_json::Value>) -> Result<(), Refusal> {
    let Ok(entries) = fs::read_dir(roots) else {
        return Ok(());
    };
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if !kept.contains_key(name.to_str().unwrap_or_default()) {
            fs::remove_file(entry.path()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The programs and paths the staged `plugin.ts` declares, with the
/// evaluator korrid's folders use.
fn declared_programs(source: &Path) -> Result<BTreeMap<String, BTreeMap<String, String>>, Refusal> {
    let declaration = declaration(source)?;
    let mut programs = BTreeMap::new();
    if let Some(declared) = declaration["programs"].as_object() {
        for (program, value) in declared {
            let paths = value["paths"]
                .as_object()
                .ok_or_else(|| format!("program {program} names no paths"))?
                .iter()
                .map(|(key, path)| {
                    Ok((
                        key.clone(),
                        path.as_str().ok_or("a path is a string")?.to_owned(),
                    ))
                })
                .collect::<Result<_, String>>()?;
            programs.insert(program.clone(), paths);
        }
    }
    Ok(programs)
}

/// The raw declaration of an unpacked folder source, evaluated as korrid's
/// folders evaluate it.
pub(super) fn declaration(source: &Path) -> Result<serde_json::Value, Refusal> {
    let inventory = crate::source_publish::inventory(source)?;
    let snapshot =
        crate::script::source::SourceSnapshot::package_plugin(source, "plugin.ts", &inventory)?;
    serde_json::from_str(&crate::script::eval_plugin_snapshot(&snapshot)?)
        .map_err(|e| Refusal::from(e.to_string()))
}

/// Unpacks a source archive: regular files with source suffixes only,
/// relative paths, each directory 0755 and file 0644.
pub(super) fn unpack(archive: &[u8], target: &Path) -> Result<(), Refusal> {
    directory(target)?;
    let mut count = 0;
    for entry in tar::Archive::new(archive)
        .entries()
        .map_err(|e| e.to_string())?
    {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        let name = path
            .to_str()
            .ok_or("archive names must be UTF-8")?
            .to_owned();
        let clean = path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)));
        if !clean || entry.header().entry_type() != tar::EntryType::Regular {
            return Err(format!("archive entry {name} is not a plain source file").into());
        }
        if !name.ends_with(".ts")
            && !name.ends_with(".js")
            && !name.ends_with(".mjs")
            && !name.ends_with(".cjs")
            && !name.ends_with(".json")
            || name == "manifest.json"
        {
            return Err(format!("archive entry {name} is not plugin source").into());
        }
        count += 1;
        if count > 512 {
            return Err("archive holds more than 512 source files".into());
        }
        let destination = target.join(&path);
        let mut parent = target.to_path_buf();
        for part in path.parent().into_iter().flat_map(Path::components) {
            parent.push(part);
            directory(&parent)?;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        write_file(&destination, &bytes)?;
    }
    if !target.join("plugin.ts").is_file() {
        return Err("archive has no plugin.ts".into());
    }
    Ok(())
}

/// The source's index, read from `index_url`.
pub(super) fn fetch_index(
    curl: &Path,
    index_url: &Url,
    work: &Path,
) -> Result<sources::Index, Refusal> {
    let bytes = fetch(
        curl,
        index_url,
        &work.join(sources::INDEX),
        sources::MAX_INDEX_BYTES,
    )?;
    sources::Index::from_json(&bytes).map_err(|e| format!("{index_url}: {e}").into())
}

/// A record's source archive, checked against the record's SHA-256.
pub(super) fn fetch_archive(
    curl: &Path,
    index_url: &Url,
    record: &sources::Record,
    work: &Path,
) -> Result<Vec<u8>, Refusal> {
    let archive = fetch(
        curl,
        &sources::resolve(index_url, &record.archive_url)?,
        &work.join("archive.tar"),
        sources::MAX_ARCHIVE_BYTES,
    )?;
    let digest = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(&archive))
    };
    if digest != record.archive_sha256 {
        return Err(format!(
            "{}: the archive's SHA-256 is not the record's",
            record.plugin_id
        )
        .into());
    }
    Ok(archive)
}

/// Reads a source file (or index) with curl: `https`, `http` or `file`,
/// bounded in size and time.
fn fetch(curl: &Path, url: &Url, output: &Path, max_bytes: u64) -> Result<Vec<u8>, Refusal> {
    let fetched = process::run(
        curl,
        [
            "--disable",
            "--globoff",
            "--silent",
            "--show-error",
            "--fail",
            "--proto",
            "=https,http,file",
            "--proto-redir",
            "=https,http",
            "--location",
            "--max-redirs",
            "3",
            "--netrc-file",
            "/dev/null",
            "--connect-timeout",
            "10",
            "--max-time",
            "300",
            "--max-filesize",
            &max_bytes.to_string(),
            "--output",
            output.to_str().ok_or("output path is not UTF-8")?,
            "--url",
            url.as_str(),
        ],
        Duration::from_secs(310),
    )?;
    if !fetched.success {
        return Err(format!("{url}: {}", fetched.stderr.trim()).into());
    }
    let bytes = fs::read(output).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("{url} exceeds {max_bytes} bytes").into());
    }
    Ok(bytes)
}

fn directory(path: &Path) -> Result<(), Refusal> {
    match fs::DirBuilder::new().mode(0o755).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(format!("{}: {error}", path.display()).into()),
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string().into())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), Refusal> {
    let mut temporary = PathBuf::from(path);
    temporary.as_mut_os_string().push(".new");
    fs::write(&temporary, bytes).map_err(|e| format!("{}: {e}", temporary.display()))?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))
        .map_err(|e| e.to_string())?;
    fs::rename(&temporary, path).map_err(|e| e.to_string().into())
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), Refusal> {
    let mut bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_file(path, &bytes)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_unpacks_only_plain_source_files() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("lib")).unwrap();
        fs::write(
            folder.path().join("plugin.ts"),
            "import { x } from \"./lib/helper\"\nexport const name = \"demo\" + x\n",
        )
        .unwrap();
        fs::write(folder.path().join("lib/helper.ts"), "export const x = 1\n").unwrap();
        let inventory = crate::source_publish::inventory(folder.path()).unwrap();
        let archive = crate::source_publish::archive(folder.path(), &inventory).unwrap();
        let target = tempfile::tempdir().unwrap();
        unpack(&archive, &target.path().join("plugin")).unwrap();
        assert!(target.path().join("plugin/lib/helper.ts").is_file());

        for (name, kind) in [
            ("../escape.ts", tar::EntryType::Regular),
            ("notes.md", tar::EntryType::Regular),
            ("link.ts", tar::EntryType::Symlink),
        ] {
            let mut builder = tar::Builder::new(Vec::new());
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            header.set_entry_type(kind);
            header.set_mode(0o644);
            // `append_data` refuses `..`; write the raw name as a hostile
            // archive would.
            header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            builder.append(&header, std::io::empty()).unwrap();
            let bad = builder.into_inner().unwrap();
            let target = tempfile::tempdir().unwrap();
            assert!(
                unpack(&bad, &target.path().join("plugin")).is_err(),
                "{name}"
            );
        }
    }
}
