//! The callback and all declared effects run inside the game unit, after
//! systemd has selected the runtime user and applied its existing sandbox.
use super::{
    redaction::{status_text, LaunchRedaction},
    ProvisionedFile,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, os::unix::process::CommandExt, path::Path, process::Command};
use typeshare::typeshare;

/// Legacy LaunchOverrides.config from library-item.ts; RetroArch rejects replace.
#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LaunchConfigOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub append: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginLaunchOverrides {
    #[serde(default)]
    pub settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<LaunchConfigOverrides>,
}

/// Selected runner facts and named files for launch preparation.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginLaunchInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<PluginDisplay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netplay: Option<crate::netplay::PluginLaunchNetplay>,
    pub runner_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_id: Option<String>,
    pub program: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core_path: Option<String>,
    /// File routes supply contentPath; provider locations supply ref instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_path: Option<String>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub provider_ref: Option<String>,
    pub account_root: String,
    /// This person's save root for the selected game, independent of its ROM path.
    pub save_root: String,
    /// Reconstructible downloads: the storage root's `cache` directory.
    pub cache_root: String,
    /// The runner's own files under their bare keys, plus each exactly
    /// required, installed and enabled plugin's files under `<pluginId>/<key>`.
    pub files: HashMap<String, String>,
    /// Ready runtime paths, under own bare keys or full foreign artifact ids.
    #[typeshare(serialized_as = "HashMap<String, String>")]
    pub artifacts: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<PluginLaunchOverrides>,
    /// ADR 0054: on Android, the installed one of the runner's
    /// `androidPackages`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_package: Option<String>,
}

/// ADR 0054: how an Android runner starts its app. Separate fields, never an
/// `intent:` string. korrid adds the content grant and launch flags itself;
/// a plugin cannot name either.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AndroidLaunch {
    pub package: String,
    /// Omitted: the package's current launcher activity, looked up at launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Only `content`: a read-only grant for exactly this launch's game file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<AndroidLaunchData>,
}

#[typeshare]
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AndroidLaunchData {
    Content,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AndroidLaunchOutput {
    pub android: AndroidLaunch,
    #[serde(
        default,
        rename = "saveLocations",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub save_locations: Vec<crate::saves::types::SaveLocation>,
}

/// Run an Android runner's `launch.prepare` and check its plan against the
/// runner's declared packages. Android runners always have a handler.
pub fn evaluate_android(
    source: &crate::script::source::SourceSnapshot,
    input: &PluginLaunchInput,
    allowed_packages: &[String],
) -> Result<AndroidLaunchOutput, String> {
    if !crate::script::has_plugin_operation_snapshot(source, crate::script::LAUNCH_PREPARE)? {
        return Err(format!(
            "Android runner {} has no launch.prepare handler",
            input.runner_id
        ));
    }
    let encoded = serde_json::to_string(input).map_err(|e| e.to_string())?;
    let result = crate::script::call_plugin_operation_snapshot(
        source,
        crate::script::LAUNCH_PREPARE,
        &encoded,
    )
    .map_err(|failure| failure.to_string())?;
    let plan: AndroidLaunchOutput =
        serde_json::from_str(&result).map_err(|e| format!("invalid Android launch result: {e}"))?;
    validate_android_plan(&plan, input, allowed_packages)?;
    Ok(plan)
}

pub(crate) fn validate_android_plan(
    plan: &AndroidLaunchOutput,
    input: &PluginLaunchInput,
    allowed_packages: &[String],
) -> Result<(), String> {
    let launch = &plan.android;
    if !allowed_packages.contains(&launch.package) {
        return Err(format!(
            "{} is not one of the runner's androidPackages",
            launch.package
        ));
    }
    let java_name = |name: &str| {
        !name.is_empty()
            && name.len() <= 255
            && name.split('.').all(|part| {
                part.chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
            })
    };
    if launch.activity.as_deref().is_some_and(|a| !java_name(a)) {
        return Err("activity must be a class name".into());
    }
    if launch.action.as_deref().is_some_and(|a| !java_name(a)) {
        return Err("action must be an intent action name".into());
    }
    if launch.data.is_some() && input.content_path.is_none() {
        return Err("data: content needs a launch with a game file".into());
    }
    validate_save_locations(&input.save_root, &plan.save_locations)
}

/// Legacy launch plan plus the existing provisioned files/directories.
/// Approval authorizes output; this treaty adds no path or argument policy.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginLaunchOutput {
    pub command: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub env_unset: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default)]
    pub directories: Vec<String>,
    #[serde(default)]
    pub files: Vec<ProvisionedFile>,
    /// Native TOML fragments merged at execution, preserving unrelated keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub toml_updates: Vec<ProvisionedFile>,
    /// Native INI fragments (`[Section]` and `key=value` lines) merged at
    /// execution, as `tomlUpdates` are: each named key changes, everything
    /// else in the file stays, including its encoding. ADR 0102: the Unreal
    /// adapter writes `GameUserSettings.ini` with these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ini_updates: Vec<ProvisionedFile>,
    /// Whole folders under saveRoot, identified by stable runner-declared keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub save_locations: Vec<crate::saves::types::SaveLocation>,
    /// ADR 0014: save locations korrid binds over the program's own save
    /// folders in the launch's bubblewrap mount view (ADR 0015).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub save_binds: Vec<super::binds::SaveBind>,
    /// Nix store folders korrid binds read-only where the program expects
    /// them, in the launch's bubblewrap mount view (ADR 0015).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtime_binds: Vec<super::binds::RuntimeBind>,
    /// ADR 0057: a setting the plugin could not apply as asked, by path:
    /// skipped, or rounded to the nearest native value. The same diagnostics
    /// `settings.validate` returns. korrid reports each error or warning
    /// with the launch and passes none on to the next modifier. An engine
    /// adapter (ADR 0102) knows only at compose whether it can translate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<PluginSettingsDiagnostic>,
    /// ADR 0102: the shared setting paths, from `PluginComposeInput.
    /// sharedSettings`, that this modifier translated into the plan. korrid
    /// then drops the runner's "not supported" warning for them; it counts
    /// only paths the modifier was given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied_settings: Vec<String>,
}

/// The compositor's logical output size, after transform and scaling.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginDisplay {
    pub width: u32,
    pub height: u32,
}

/// ADR 0007 and the first launch.compose treaty. Modifiers own their settings.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginComposeInput {
    pub modifier_id: String,
    pub runner_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_id: Option<String>,
    pub plan: PluginLaunchOutput,
    pub settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    pub config: crate::config::modifiers::ModifierConfigAppend,
    pub files: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<PluginDisplay>,
    /// ADR 0102: Korri's shared settings for this launch that no more
    /// specific translator takes (today: those the runner does not declare in
    /// `settings.describe`), as the runner's `overrides.settings` carries
    /// them. Each value is valid for its shared path. An engine adapter
    /// translates them into the game's native files.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub shared_settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    /// ADR 0102: what korrid found of the game on this device, for an engine
    /// adapter. Absent when korrid confirms no install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<PluginGameFacts>,
}

/// ADR 0102: the facts an engine adapter detects its engine from, and where
/// it finds the game's config files. Plugins read no files, so korrid
/// computes these before compose, from the game's install that discovery
/// confirms (`ludusavi::install`). No values: of a file's contents only an
/// INI file's section and key names. Consumer: the Unreal adapter
/// (`@korri:unreal`, korri-plugins).
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginGameFacts {
    /// The install folder, absolute: the Ludusavi manifest's `<base>`
    /// (`<Steam root>/steamapps/common/<installdir>`).
    pub install: String,
    /// Paths in `install`, relative, breadth first and by name within a
    /// folder. A folder's path ends in `/`. At most `GAME_PATH_DEPTH` levels
    /// and `GAME_PATH_LIMIT` entries; symlinks are listed, never followed.
    /// The Unreal adapter detects Unreal from them (`Engine/Binaries/`,
    /// `<Project>/Content/Paks/<name>.pak`).
    pub paths: Vec<String>,
    /// Existing files in the locations the Ludusavi manifest names for the
    /// game (ADR 0101), with their location's tags. The Unreal adapter finds
    /// `GameUserSettings.ini` here.
    pub files: Vec<PluginGameFile>,
}

/// The structure of an INI file: section names and the key names in each,
/// never a value. ADR 0102 consumer: the Unreal adapter chooses the section
/// that already carries its keys, since Korri never adds a section. Names
/// are printable text of at most `INI_NAME_CHARS` characters.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginIniStructure {
    pub sections: Vec<PluginIniSection>,
    /// True when korrid left anything out: a name it would not pass on, a
    /// section or key past `INI_SECTION_LIMIT` or `INI_KEY_LIMIT`, a file
    /// over 1 MiB, or the launch's budget for these facts.
    pub truncated: bool,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginIniSection {
    pub name: String,
    pub keys: Vec<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PluginGameFile {
    /// Absolute.
    pub path: String,
    /// The manifest location's tags as written, such as `save` or `config`
    /// (`LudusaviLocation.tags`).
    pub tags: Vec<String>,
    /// For a file whose name ends in `.ini` that korrid can read as UTF-8
    /// or UTF-16LE text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ini: Option<PluginIniStructure>,
}

/// Levels of `PluginGameFacts.paths` below the install folder. Unreal puts
/// its markers four levels down (`<Project>/Binaries/Win64/*-Shipping.exe`).
pub const GAME_PATH_DEPTH: usize = 4;
/// Entries of `PluginGameFacts.paths`. The facts travel in the launch
/// handoff, one argument of the game unit's command line, so they stay small.
pub const GAME_PATH_LIMIT: usize = 256;
const GAME_PATH_BYTES: usize = 32 * 1024;
const GAME_FILE_LIMIT: usize = 64;
/// Bounds of one `PluginIniStructure`.
pub const INI_SECTION_LIMIT: usize = 64;
pub const INI_KEY_LIMIT: usize = 256;
pub const INI_NAME_CHARS: usize = 128;
/// Bytes of names in all of a launch's INI structures.
const INI_STRUCTURE_BYTES: usize = 32 * 1024;
const INI_READ_BYTES: u64 = 1024 * 1024;
/// Levels of files listed below a manifest location that is a folder.
const GAME_FILE_DEPTH: usize = 3;

/// One folder's entries sorted by name, without following symlinks. Names
/// that are not UTF-8 are left out.
fn sorted_entries(dir: &Path) -> Vec<(String, fs::FileType)> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((name, entry.file_type().ok()?))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

/// `*` any run of characters and `?` one character, within one name.
fn wildcard(pattern: &[u8], name: &[u8]) -> bool {
    match (pattern.first(), name.first()) {
        (None, None) => true,
        (Some(b'*'), _) => {
            wildcard(&pattern[1..], name) || (!name.is_empty() && wildcard(pattern, &name[1..]))
        }
        (Some(b'?'), Some(_)) => wildcard(&pattern[1..], &name[1..]),
        (Some(p), Some(n)) if p == n => wildcard(&pattern[1..], &name[1..]),
        _ => false,
    }
}

/// The existing paths a manifest location names: a path, or a glob of `*`,
/// `?` and `**` (any number of folders, up to `GAME_FILE_DEPTH`).
fn expand(pattern: &str) -> Vec<std::path::PathBuf> {
    let mut current = vec![std::path::PathBuf::from("/")];
    for part in pattern.split('/').filter(|part| !part.is_empty()) {
        let mut next = Vec::new();
        for base in &current {
            if part == "**" {
                let mut level = vec![base.clone()];
                for _ in 0..=GAME_FILE_DEPTH {
                    next.extend(level.iter().cloned());
                    level = level
                        .iter()
                        .flat_map(|dir| {
                            sorted_entries(dir)
                                .into_iter()
                                .filter(|(_, kind)| kind.is_dir())
                                .map(|(name, _)| dir.join(name))
                                .collect::<Vec<_>>()
                        })
                        .collect();
                }
            } else if part.contains(['*', '?']) {
                next.extend(
                    sorted_entries(base)
                        .into_iter()
                        .filter(|(name, _)| wildcard(part.as_bytes(), name.as_bytes()))
                        .map(|(name, _)| base.join(name)),
                );
            } else if part != "." && part != ".." {
                next.push(base.join(part));
            }
        }
        next.truncate(GAME_FILE_LIMIT * 4);
        current = next;
    }
    current
}

/// An INI file's names, within the bounds and `budget`. `None` when the
/// file cannot be read as INI text.
fn ini_structure(path: &Path, budget: &mut usize) -> Option<PluginIniStructure> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(INI_READ_BYTES + 1).read_to_end(&mut bytes).ok()?;
    let mut structure = PluginIniStructure {
        sections: Vec::new(),
        truncated: false,
    };
    if bytes.len() as u64 > INI_READ_BYTES {
        structure.truncated = true;
        return Some(structure);
    }
    let document = super::native_ini::Document::decode(&bytes).ok()?;
    let printable = |name: &str| {
        !name.is_empty()
            && name.chars().count() <= INI_NAME_CHARS
            && !name.chars().any(char::is_control)
    };
    let mut keys = 0;
    for (name, names) in document.structure() {
        if !printable(&name) {
            structure.truncated = true;
            continue;
        }
        if structure.sections.len() == INI_SECTION_LIMIT || *budget < name.len() {
            structure.truncated = true;
            break;
        }
        *budget -= name.len();
        let mut section = PluginIniSection {
            name,
            keys: Vec::new(),
        };
        for key in names {
            if !printable(&key) {
                structure.truncated = true;
                continue;
            }
            if keys == INI_KEY_LIMIT || *budget < key.len() {
                structure.truncated = true;
                break;
            }
            *budget -= key.len();
            keys += 1;
            section.keys.push(key);
        }
        structure.sections.push(section);
    }
    Some(structure)
}

/// ADR 0102: the facts korrid gives a launch's engine adapters, from the
/// game's confirmed install and its manifest locations. Bounded; no value
/// from any file, only the names in an INI file's structure.
pub(crate) fn game_facts(game: &crate::ludusavi::GameLocations) -> PluginGameFacts {
    let mut paths = Vec::new();
    let mut bytes = 0;
    let mut queue = std::collections::VecDeque::from([(game.install.clone(), String::new(), 1)]);
    'walk: while let Some((dir, prefix, depth)) = queue.pop_front() {
        for (name, kind) in sorted_entries(&dir) {
            let path = if kind.is_dir() {
                format!("{prefix}{name}/")
            } else {
                format!("{prefix}{name}")
            };
            bytes += path.len();
            if paths.len() == GAME_PATH_LIMIT || bytes > GAME_PATH_BYTES {
                break 'walk;
            }
            if kind.is_dir() && depth < GAME_PATH_DEPTH {
                queue.push_back((dir.join(&name), path.clone(), depth + 1));
            }
            paths.push(path);
        }
    }
    let mut files: Vec<PluginGameFile> = Vec::new();
    let mut structure_budget = INI_STRUCTURE_BYTES;
    'locations: for (pattern, tags) in &game.locations {
        for found in expand(pattern) {
            let mut queue = std::collections::VecDeque::from([(found, 0)]);
            while let Some((path, depth)) = queue.pop_front() {
                let Ok(metadata) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if metadata.is_dir() && depth < GAME_FILE_DEPTH {
                    queue.extend(
                        sorted_entries(&path)
                            .into_iter()
                            .map(|(name, _)| (path.join(name), depth + 1)),
                    );
                } else if metadata.is_file() {
                    let Some(text) = path.to_str() else {
                        continue;
                    };
                    if let Some(known) = files.iter_mut().find(|file| file.path == text) {
                        for tag in tags {
                            if !known.tags.contains(tag) {
                                known.tags.push(tag.clone());
                            }
                        }
                        continue;
                    }
                    if files.len() == GAME_FILE_LIMIT {
                        break 'locations;
                    }
                    let ini = text
                        .to_ascii_lowercase()
                        .ends_with(".ini")
                        .then(|| ini_structure(&path, &mut structure_budget))
                        .flatten();
                    files.push(PluginGameFile {
                        path: text.into(),
                        tags: tags.clone(),
                        ini,
                    });
                }
            }
        }
    }
    PluginGameFacts {
        install: game.install.display().to_string(),
        paths,
        files,
    }
}

/// Put the game facts into a prepared launch's composition, for its
/// modifiers. Only a `plugin-prepare` command with modifiers takes them.
pub(crate) fn add_game_facts(command: &mut [String], game: PluginGameFacts) -> Result<(), String> {
    if command.get(1).map(String::as_str) != Some("plugin-prepare") || command.len() != 6 {
        return Ok(());
    }
    let mut composition: LaunchComposition =
        serde_json::from_str(&command[4]).map_err(|e| e.to_string())?;
    if composition.modifiers.is_empty() {
        return Ok(());
    }
    composition.game = Some(game);
    command[4] = serde_json::to_string(&composition).map_err(|e| e.to_string())?;
    Ok(())
}

/// Named plugin settings operations share the nested settings vocabulary.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSettingsDescribeInput {
    pub id: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSettingsDescribeOutput {
    /// Supported Korri-owned paths. schema describes only plugin-owned settings.
    #[serde(default)]
    pub shared: Vec<korri_settings_treaty::SharedSetting>,
    #[typeshare(serialized_as = "LaunchJsonValue")]
    pub schema: serde_json::Value,
    pub revision: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSettingsValidateInput {
    pub values: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    pub revision: String,
}

#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginSettingsDiagnosticSeverity {
    Error,
    Warning,
    Info,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PluginSettingsDiagnostic {
    pub code: String,
    pub severity: PluginSettingsDiagnosticSeverity,
    pub message: String,
    #[serde(default)]
    pub path: Vec<String>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PluginSettingsValidateOutput {
    pub valid: bool,
    #[serde(default)]
    pub diagnostics: Vec<PluginSettingsDiagnostic>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSettingsRenderInput {
    pub id: String,
    pub settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<PluginDisplay>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginSettingsRenderOutput {
    pub args: Vec<String>,
}

/// Private CLI handoff, not a plugin declaration or persisted configuration.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolvedLaunchModifier {
    pub modifier_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_change: Option<String>,
    pub manifest: std::path::PathBuf,
    pub entry: String,
    pub settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    pub config: crate::config::modifiers::ModifierConfigAppend,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchComposition {
    /// The same route without the one-launch layer, for native-file rollback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistent: Option<PersistentPreparation>,
    /// Private native credential source; never passed to a plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netplay_config_source: Option<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sunshine_args: Option<Vec<String>>,
    /// ADR 0083: the engine host korrid starts beside an engine-runner game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam_engine: Option<crate::steam_engine::host::HostPlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::host::display_placement::Placement>,
    pub modifiers: Vec<ResolvedLaunchModifier>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub args: crate::launch_settings::LaunchArgs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<PluginDisplay>,
    /// ADR 0015: true only when `bubblewrap::wraps` said no for this launch.
    /// Absent means wrapped, so a handoff without it never runs unwrapped.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_bubblewrap: bool,
    /// `PluginComposeInput.sharedSettings` for every modifier of this launch.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub shared_settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    /// `PluginComposeInput.game`, computed by korrid before preparation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<PluginGameFacts>,
    /// The runner's "not supported" warnings for `shared_settings`, shown
    /// after composition for each path no modifier applied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_warnings: Vec<super::typed_settings::LaunchWarning>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PersistentPreparation {
    pub settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
    pub modifiers: Vec<ResolvedLaunchModifier>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub shared_settings: HashMap<String, crate::config::cascade::LaunchSettingValue>,
}

pub fn evaluate(source: &str, input: &PluginLaunchInput) -> Result<PluginLaunchOutput, String> {
    evaluate_snapshot(
        &crate::script::source::SourceSnapshot::plugin(source)?,
        input,
    )
}

pub fn evaluate_snapshot(
    source: &crate::script::source::SourceSnapshot,
    input: &PluginLaunchInput,
) -> Result<PluginLaunchOutput, String> {
    if !crate::script::has_plugin_operation_snapshot(source, crate::script::LAUNCH_PREPARE)? {
        return default_launch(input);
    }
    let mut input = input.clone();
    if let Some(overrides) = &mut input.overrides {
        super::typed_settings::validate_runner(
            source,
            &mut overrides.settings,
            &input.runner_id,
            "",
        )?;
    }
    let encoded = serde_json::to_string(&input).map_err(|e| e.to_string())?;
    let result = crate::script::call_plugin_operation_snapshot(
        source,
        crate::script::LAUNCH_PREPARE,
        &encoded,
    )
    .map_err(|failure| failure.to_string())?;
    let mut plan: PluginLaunchOutput =
        serde_json::from_str(&result).map_err(|e| format!("invalid launch result: {e}"))?;
    crate::steam_engine::saves::declare(
        &input.runner_id,
        &input.save_root,
        &mut plan.save_locations,
    );
    validate_plan(&plan, &input.account_root, &input.save_root)?;
    validate_save_locations(&input.save_root, &plan.save_locations)?;
    validate_binds(&input.save_root, &plan)?;
    Ok(plan)
}

/// The plan's binds (`binds.rs`), after its save locations passed
/// `validate_save_locations`.
fn validate_binds(save_root: &str, plan: &PluginLaunchOutput) -> Result<(), String> {
    super::binds::validate(
        save_root,
        &plan.save_locations,
        &plan.save_binds,
        &plan.runtime_binds,
    )
}

pub(super) fn validate_default_launch(
    runner_id: &str,
    content_path: Option<&str>,
    provider_ref: Option<&str>,
    overrides: Option<&PluginLaunchOverrides>,
) -> Result<(), String> {
    let refusal = |reason| {
        format!(
            "runner {} has no launch.prepare handler, so it {reason}",
            runner_id
        )
    };
    if content_path.is_none() && provider_ref.is_some() {
        return Err(refusal("cannot start provider references"));
    }
    if let Some(overrides) = overrides {
        if !overrides.settings.is_empty() {
            return Err(refusal("takes no settings"));
        }
        if overrides.config.is_some() {
            return Err(refusal("takes no config override"));
        }
    }
    Ok(())
}

fn default_launch(input: &PluginLaunchInput) -> Result<PluginLaunchOutput, String> {
    validate_default_launch(
        &input.runner_id,
        input.content_path.as_deref(),
        input.provider_ref.as_deref(),
        input.overrides.as_ref(),
    )?;
    let content = input.content_path.as_ref().ok_or_else(|| {
        format!(
            "runner {} has no launch.prepare handler, so it requires a content path",
            input.runner_id
        )
    })?;
    Ok(PluginLaunchOutput {
        command: input.program.clone(),
        args: vec![content.clone()],
        env: HashMap::new(),
        env_unset: Vec::new(),
        cwd: None,
        directories: Vec::new(),
        files: Vec::new(),
        toml_updates: Vec::new(),
        ini_updates: Vec::new(),
        save_locations: Vec::new(),
        save_binds: Vec::new(),
        runtime_binds: Vec::new(),
        diagnostics: Vec::new(),
        applied_settings: Vec::new(),
    })
}

#[derive(Deserialize)]
struct LaunchManifest {
    entry: String,
    sources: Vec<String>,
    #[serde(default)]
    files: HashMap<String, String>,
}

fn package_snapshot(
    manifest: &Path,
    entry: &str,
) -> Result<(crate::script::source::SourceSnapshot, LaunchManifest), String> {
    let package = manifest
        .parent()
        .ok_or("plugin manifest has no package directory")?;
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(manifest)
        .and_then(|file| file.take(512 * 1024 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read plugin manifest {}: {e}", manifest.display()))?;
    if bytes.len() > 512 * 1024 {
        return Err("plugin manifest exceeds 512 KiB".into());
    }
    let manifest: LaunchManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid plugin manifest: {e}"))?;
    if entry != manifest.entry {
        return Err("launch source is not the packaged plugin entry".into());
    }
    let snapshot = crate::script::source::SourceSnapshot::package_plugin(
        package,
        &manifest.entry,
        &manifest.sources,
    )?;
    Ok((snapshot, manifest))
}

/// Why preparation refused, and the situation when korrid knows it: a
/// launch option (a modifier) that refused to compose this launch is
/// `LaunchOptionNeedsSetup`, so the person can set it up or turn it off.
#[derive(Clone, Debug, PartialEq)]
pub struct PrepareFailure {
    pub message: String,
    pub cause: Option<crate::FailureCause>,
}

impl std::fmt::Display for PrepareFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl From<String> for PrepareFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            cause: None,
        }
    }
}

impl From<&str> for PrepareFailure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl From<PrepareFailure> for String {
    fn from(failure: PrepareFailure) -> Self {
        failure.message
    }
}

/// All preparation and composition must finish before any declared effect.
pub fn prepare(
    source: &Path,
    input: &PluginLaunchInput,
    composition: &LaunchComposition,
) -> Result<PluginLaunchOutput, String> {
    prepare_with_diagnostics(source, input, composition)
        .map(|prepared| prepared.plan)
        .map_err(String::from)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PreparedLaunch {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) temporary_toml: Vec<super::native_config_transaction::OneLaunchToml>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) temporary_ini: Vec<super::native_config_transaction::OneLaunchIni>,
    /// The plugins' own diagnostics from preparation and composition.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) warnings: Vec<super::typed_settings::LaunchWarning>,
    pub(crate) plan: PluginLaunchOutput,
    /// Exact packaged hooks contributed by the selected modifiers, in wrapping order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) display_change: Vec<String>,
    runner_argv: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) release_id: Option<String>,
    /// ADR 0015: the runner argv inside `plan` runs under bubblewrap. Always
    /// written, so a handoff without it is refused rather than run unwrapped.
    pub(crate) bubblewrap: bool,
}

impl PreparedLaunch {
    /// This launch's native configuration writes, for
    /// `native_config_transaction::Transaction`.
    pub(crate) fn native_writes(&self) -> super::native_config_transaction::NativeWrites {
        super::native_config_transaction::NativeWrites {
            toml: self.plan.toml_updates.clone(),
            temporary_toml: self.temporary_toml.clone(),
            ini: self.plan.ini_updates.clone(),
            temporary_ini: self.temporary_ini.clone(),
        }
    }
}

/// Private CLI handoff: evaluate once in the host, before journaling saves.
pub(crate) fn prepare_handoff(
    source: &Path,
    input: &PluginLaunchInput,
    composition: &LaunchComposition,
    release_id: &str,
) -> Result<String, PrepareFailure> {
    let mut prepared = prepare_with_diagnostics(source, input, composition)?;
    prepared.release_id = Some(release_id.into());
    Ok(serde_json::to_string(&prepared).map_err(|e| e.to_string())?)
}

/// Host-only preparation stage. The unit accepts only the resulting plugin-launch
/// handoff, never this declaration request. This is not a plugin operation.
pub fn prepare_command(command: &[String]) -> Result<Vec<String>, PrepareFailure> {
    if command.get(1).map(String::as_str) != Some("plugin-prepare") {
        return Ok(command.to_vec());
    }
    if command.len() != 6 {
        return Err("invalid plugin preparation request".into());
    }
    let input: PluginLaunchInput = serde_json::from_str(&command[3]).map_err(|e| e.to_string())?;
    let composition: LaunchComposition =
        serde_json::from_str(&command[4]).map_err(|e| e.to_string())?;
    let handoff = prepare_handoff(Path::new(&command[2]), &input, &composition, &command[5])?;
    let mut command = command.to_vec();
    command[1] = "plugin-launch".into();
    command[5] = handoff;
    Ok(command)
}

/// The runner's own defaults, before place values and modifier composition.
/// Snapshot facts use this effect-free launch.prepare operation, not the final plan.
pub fn runner_prepare_plan(command: &[String]) -> Result<PluginLaunchOutput, String> {
    if !matches!(
        command.get(1).map(String::as_str),
        Some("plugin-prepare" | "plugin-launch")
    ) || command.len() != 6
    {
        return Err("invalid plugin preparation command".into());
    }
    let source = Path::new(&command[2]);
    let package = source
        .parent()
        .ok_or("plugin source has no package directory")?;
    let entry = source
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("invalid plugin entry")?;
    let (snapshot, _) = package_snapshot(&package.join("manifest.json"), entry)?;
    let input: PluginLaunchInput = serde_json::from_str(&command[3]).map_err(|e| e.to_string())?;
    let plan = evaluate_snapshot(&snapshot, &input)?;
    validate_plan(&plan, &input.account_root, &input.save_root)?;
    Ok(plan)
}

/// Effect-free inspection of the same prepared handoff that the unit executes.
pub fn prepared_plan(command: &[String]) -> Result<PluginLaunchOutput, String> {
    let command = prepare_command(command)?;
    declared_saves(&command)?
        .map(|(_, v)| v.plan)
        .ok_or_else(|| "launch command has no plugin preparation".into())
}

pub fn merge_place_values(plan: &mut PluginLaunchOutput, composition: &LaunchComposition) {
    for (key, value) in &composition.env {
        match value {
            Some(value) => {
                plan.env_unset.retain(|v| v != key);
                plan.env.insert(key.clone(), value.clone());
            }
            None => {
                plan.env.remove(key);
                if !plan.env_unset.contains(key) {
                    plan.env_unset.push(key.clone());
                }
            }
        }
    }
    plan.args = composition
        .args
        .prepend
        .iter()
        .chain(&plan.args)
        .chain(&composition.args.append)
        .cloned()
        .collect();
    if composition.cwd.is_some() {
        plan.cwd = composition.cwd.clone();
    }
}

pub(crate) fn declared_saves(
    command: &[String],
) -> Result<Option<(PluginLaunchInput, PreparedLaunch)>, String> {
    if command.get(1).map(String::as_str) != Some("plugin-launch") {
        return Ok(None);
    }
    if command.len() != 6 {
        return Err("invalid prepared plugin handoff".into());
    }
    let input: PluginLaunchInput = serde_json::from_str(&command[3]).map_err(|e| e.to_string())?;
    let prepared: PreparedLaunch = serde_json::from_str(&command[5]).map_err(|e| e.to_string())?;
    validate_plan(&prepared.plan, &input.account_root, &input.save_root)?;
    validate_save_locations(&input.save_root, &prepared.plan.save_locations)?;
    validate_binds(&input.save_root, &prepared.plan)?;
    Ok(Some((input, prepared)))
}

/// A plugin's diagnostics as launch warnings, at most 64, each with the
/// plugin's id and build.
fn diagnostics_warnings(
    diagnostics: Vec<PluginSettingsDiagnostic>,
    id: &str,
    build: &str,
    redaction: &LaunchRedaction,
) -> Vec<super::typed_settings::LaunchWarning> {
    diagnostics
        .into_iter()
        .filter(|d| d.severity != PluginSettingsDiagnosticSeverity::Info)
        .take(64)
        .map(|d| super::typed_settings::LaunchWarning {
            setting: status_text(&d.path.join("."), 200),
            runner_id: id.into(),
            build: build.into(),
            message: status_text(&redaction.text(&d.message), 300),
        })
        .collect()
}

fn prepare_with_diagnostics(
    source: &Path,
    input: &PluginLaunchInput,
    composition: &LaunchComposition,
) -> Result<PreparedLaunch, PrepareFailure> {
    let mut redaction = LaunchRedaction::from_composition(composition)?;
    let package = source
        .parent()
        .ok_or("plugin source has no package directory")?;
    let entry = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid plugin entry")?;
    let (snapshot, _) = package_snapshot(&package.join("manifest.json"), entry)?;
    let mut input = input.clone();
    input.display = composition.display.clone();
    let mut plan = evaluate_snapshot(&snapshot, &input)?;
    let mut warnings = diagnostics_warnings(
        std::mem::take(&mut plan.diagnostics),
        &input.runner_id,
        &package.display().to_string(),
        &redaction,
    );
    // Only a modifier reports what it applied of the shared settings.
    plan.applied_settings.clear();
    let given: std::collections::BTreeSet<String> =
        crate::config::cascade::leaves(&composition.shared_settings)
            .0
            .into_iter()
            .map(|(path, _)| path)
            .collect();
    let mut applied = std::collections::BTreeSet::new();
    merge_place_values(&mut plan, composition);
    validate_plan(&plan, &input.account_root, &input.save_root)?;
    redaction.add_env(plan.env.values().cloned());
    let runner_argv = std::iter::once(plan.command.clone())
        .chain(plan.args.clone())
        .collect();
    // ADR 0015: wrap the runner before any modifier composes it, so a
    // modifier such as Gamescope stays outside bubblewrap.
    let bubblewrap = !composition.without_bubblewrap;
    if bubblewrap {
        super::bubblewrap::wrap(&mut plan, &input.save_root, &super::bubblewrap::korrid()?)?;
        validate_plan(&plan, &input.account_root, &input.save_root)?;
    } else if let Some(message) = super::binds::drop_unwrapped(
        &mut plan.save_locations,
        &mut plan.save_binds,
        &mut plan.runtime_binds,
    ) {
        warnings.push(super::typed_settings::LaunchWarning {
            setting: "bubblewrap.enabled".into(),
            runner_id: input.runner_id.clone(),
            build: package.display().to_string(),
            message,
        });
    }
    // The wrapped runner stays korrid's: every modifier's argv must end with
    // it unchanged, so a modifier can put programs before it but never drop
    // or change it.
    let wrapped_child: Option<Vec<String>> = bubblewrap.then(|| argv(&plan));
    let mut display_change = Vec::new();
    for modifier in &composition.modifiers {
        let mut compose = || -> Result<PluginLaunchOutput, String> {
            let (snapshot, manifest) = package_snapshot(&modifier.manifest, &modifier.entry)?;
            for (key, path) in &manifest.files {
                if !Path::new(path).is_absolute() || !Path::new(path).exists() {
                    return Err(format!(
                        "modifier file {key} is missing or not absolute: {path}"
                    ));
                }
            }
            if let Some(key) = &modifier.display_change {
                let program = manifest
                    .files
                    .get(key)
                    .ok_or_else(|| format!("displayChange file {key} is missing"))?;
                if !Path::new(program).is_absolute() || !Path::new(program).is_file() {
                    return Err("displayChange hook must be a packaged executable file".into());
                }
                display_change.push(program.clone());
            }
            let mut settings = modifier.settings.clone();
            super::typed_settings::validate(
                &snapshot,
                &mut settings,
                &modifier.modifier_id,
                &modifier.manifest.display().to_string(),
            )?;
            let request = PluginComposeInput {
                modifier_id: modifier.modifier_id.clone(),
                runner_id: input.runner_id.clone(),
                family_id: input.family_id.clone(),
                plan: plan.clone(),
                settings,
                config: modifier.config.clone(),
                files: manifest.files,
                display: composition.display.clone(),
                shared_settings: composition.shared_settings.clone(),
                game: composition.game.clone(),
            };
            let result = crate::script::call_plugin_operation_snapshot(
                &snapshot,
                crate::script::LAUNCH_COMPOSE,
                &serde_json::to_string(&request).map_err(|e| e.to_string())?,
            )
            .map_err(|failure| redaction.operation_failure(&failure))?;
            let output: PluginLaunchOutput = serde_json::from_str(&result).map_err(|error| {
                status_text(
                    &redaction.text(&format!("invalid compose result: {error}")),
                    300,
                )
            })?;
            // A modifier's native updates meet the same rules as the
            // runner's: inside accountRoot, outside saveRoot, never also a
            // whole-file target.
            validate_plan(&output, &input.account_root, &input.save_root)?;
            validate_save_locations(&input.save_root, &output.save_locations)?;
            validate_binds(&input.save_root, &output)?;
            // The binds are the runner's, and already in the wrapped argv,
            // with the folders of the save locations they name.
            if output.save_binds != plan.save_binds
                || output.runtime_binds != plan.runtime_binds
                || super::bubblewrap::bind_arguments(&output, &input.save_root)
                    != super::bubblewrap::bind_arguments(&plan, &input.save_root)
            {
                return Err("a modifier cannot change the runner's binds".into());
            }
            if let Some(child) = &wrapped_child {
                if !argv(&output).ends_with(child) {
                    return Err(super::bubblewrap::DROPPED.into());
                }
            }
            Ok(output)
        };
        plan = compose().map_err(|reason| PrepareFailure {
            message: format!(
                "modifier {}: {}",
                modifier.modifier_id,
                status_text(&reason, 1024)
            ),
            cause: Some(crate::FailureCause::LaunchOptionNeedsSetup),
        })?;
        applied.extend(
            std::mem::take(&mut plan.applied_settings)
                .into_iter()
                .filter(|path| given.contains(path)),
        );
        warnings.extend(diagnostics_warnings(
            std::mem::take(&mut plan.diagnostics),
            &modifier.modifier_id,
            &modifier
                .manifest
                .parent()
                .unwrap_or(&modifier.manifest)
                .display()
                .to_string(),
            &redaction,
        ));
        crate::steam_engine::saves::declare(
            &input.runner_id,
            &input.save_root,
            &mut plan.save_locations,
        );
    }
    // ADR 0057 and 0102: the runner's "not supported" warning stands only
    // for a value no modifier applied.
    warnings.extend(
        composition
            .pending_warnings
            .iter()
            .filter(|warning| !applied.contains(&warning.setting))
            .cloned(),
    );
    redaction.add_env(plan.env.values().cloned());
    let (temporary_toml, temporary_ini) = if let Some(persistent) = composition.persistent.as_ref()
    {
        let mut baseline_input = input.clone();
        baseline_input
            .overrides
            .get_or_insert_with(Default::default)
            .settings = persistent.settings.clone();
        let mut baseline_composition = composition.clone();
        baseline_composition.persistent = None;
        baseline_composition.modifiers = persistent.modifiers.clone();
        baseline_composition.shared_settings = persistent.shared_settings.clone();
        let baseline = prepare_with_diagnostics(source, &baseline_input, &baseline_composition)?;
        let changes = super::native_config_transaction::changes(
            &baseline.plan.toml_updates,
            &plan.toml_updates,
        )?;
        for change in &changes {
            if Path::new(&change.effective.path).starts_with(&input.save_root) {
                return Err("temporary native configuration must be outside saveRoot".into());
            }
        }
        let ini_changes = super::native_config_transaction::ini_changes(
            &baseline.plan.ini_updates,
            &plan.ini_updates,
        )?;
        plan.toml_updates = baseline.plan.toml_updates;
        plan.ini_updates = baseline.plan.ini_updates;
        (changes, ini_changes)
    } else {
        (Vec::new(), Vec::new())
    };
    Ok(PreparedLaunch {
        temporary_toml,
        temporary_ini,
        warnings,
        plan,
        display_change,
        runner_argv,
        release_id: None,
        bubblewrap,
    })
}

fn argv(plan: &PluginLaunchOutput) -> Vec<String> {
    std::iter::once(plan.command.clone())
        .chain(plan.args.iter().cloned())
        .collect()
}

/// The engine host plan of a plugin launch, when its runner is the Steam
/// engine runner.
pub(crate) fn steam_engine_plan(
    command: &[String],
) -> Result<Option<crate::steam_engine::host::HostPlan>, String> {
    if command.get(1).map(String::as_str) != Some("plugin-launch") {
        return Ok(None);
    }
    let composition: LaunchComposition =
        serde_json::from_str(command.get(4).ok_or("missing launch composition")?)
            .map_err(|e| e.to_string())?;
    Ok(composition.steam_engine)
}

pub(crate) fn sunshine_args(command: &[String]) -> Result<Option<Vec<String>>, String> {
    if command.get(1).map(String::as_str) != Some("plugin-launch") {
        return Ok(None);
    }
    let composition: LaunchComposition =
        serde_json::from_str(command.get(4).ok_or("missing launch composition")?)
            .map_err(|e| e.to_string())?;
    Ok(composition.sunshine_args)
}

/// Resolve existing ancestors too, because launch declarations precede mkdir.
/// Canonicalization follows symlinks before checking the save-root boundary.
pub fn validate_save_locations(
    root: &str,
    locations: &[crate::saves::types::SaveLocation],
) -> Result<(), String> {
    use std::path::{Component, PathBuf};
    fn resolve(path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute() {
            return Err("save paths must be absolute".into());
        }
        let mut result = PathBuf::new();
        for component in path.components() {
            match component {
                Component::ParentDir => {
                    result.pop();
                }
                Component::CurDir => {}
                other => {
                    result.push(other.as_os_str());
                    match fs::symlink_metadata(&result) {
                        Ok(_) => {
                            result = result.canonicalize().map_err(|e| e.to_string())?;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error.to_string()),
                    }
                }
            }
        }
        Ok(result)
    }
    let root = resolve(Path::new(root))?;
    let mut keys = std::collections::BTreeSet::new();
    for location in locations {
        if location.key.is_empty() || location.key.contains('\0') || !keys.insert(&location.key) {
            return Err("save location keys must be non-empty and unique".into());
        }
        let path = resolve(Path::new(&location.path))?;
        if path == root || !path.starts_with(&root) {
            return Err("save location must resolve inside saveRoot".into());
        }
        if path.exists() && !path.is_dir() {
            return Err("save location must be a whole folder".into());
        }
    }
    Ok(())
}

fn validate_plan(
    plan: &PluginLaunchOutput,
    account_root: &str,
    save_root: &str,
) -> Result<(), String> {
    for update in &plan.toml_updates {
        super::native_toml::validate(update)?;
        super::native_toml::validate_location(Path::new(account_root), update)?;
        if plan
            .files
            .iter()
            .any(|file| Path::new(&file.path) == Path::new(&update.path))
        {
            return Err(
                "native TOML updates cannot share a target with whole-file replacements".into(),
            );
        }
    }
    for update in &plan.ini_updates {
        super::native_ini::validate(update)?;
        super::native_ini::validate_location(Path::new(account_root), update)?;
        if Path::new(&update.path).starts_with(save_root) {
            return Err("native INI updates must be outside saveRoot".into());
        }
        let target = Path::new(&update.path);
        if plan
            .files
            .iter()
            .any(|file| Path::new(&file.path) == target)
        {
            return Err(
                "native INI updates cannot share a target with whole-file replacements".into(),
            );
        }
        if plan
            .toml_updates
            .iter()
            .any(|toml| Path::new(&toml.path) == target)
        {
            return Err("a native file cannot take both TOML and INI updates".into());
        }
    }
    if plan.command.is_empty() || plan.command.contains('\0') {
        return Err("launch command must be non-empty and contain no NUL".into());
    }
    if plan.args.iter().any(|v| v.contains('\0'))
        || plan.cwd.as_ref().is_some_and(|v| v.contains('\0'))
    {
        return Err("launch arguments and cwd must contain no NUL".into());
    }
    if plan
        .env
        .iter()
        .any(|(key, value)| key.is_empty() || key.contains(['=', '\0']) || value.contains('\0'))
        || plan
            .env_unset
            .iter()
            .any(|key| key.is_empty() || key.contains(['=', '\0']))
    {
        return Err("launch environment contains an invalid name or NUL".into());
    }
    Ok(())
}

/// Used by the host before the unit starts. The handoff is authored only by korrid.
pub(crate) fn has_modifiers(command: &[String]) -> bool {
    command
        .get(1)
        .is_some_and(|v| v == "plugin-launch" || v == "plugin-prepare")
        && command
            .get(4)
            .and_then(|v| serde_json::from_str::<LaunchComposition>(v).ok())
            .is_some_and(|v| !v.modifiers.is_empty())
}

/// CLI-only entrypoint. Refuse root even when invoked outside the unit.
///
/// `launch_mask` is the signal mask korrid inherited, for the composed
/// launch, when korrid's main has blocked SIGTERM for plugin-launch (#648).
/// A stop that arrives before the composed launch starts then stays pending
/// here, and the game does not start.
pub fn execute(
    _source: &Path,
    input: &str,
    composition: &str,
    prepared: &str,
    launch_mask: Option<&libc::sigset_t>,
) -> Result<(), String> {
    if unsafe { libc::geteuid() } == 0 {
        return Err("plugin launch effects require an unprivileged runtime user".into());
    }
    let input: PluginLaunchInput = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let composition: LaunchComposition =
        serde_json::from_str(composition).map_err(|e| e.to_string())?;
    let prepared = serde_json::from_str::<PreparedLaunch>(prepared).map_err(|e| e.to_string())?;
    let writes = prepared.native_writes();
    let PreparedLaunch {
        plan: output,
        runner_argv,
        bubblewrap,
        ..
    } = prepared;
    validate_plan(&output, &input.account_root, &input.save_root)?;
    validate_save_locations(&input.save_root, &output.save_locations)?;
    validate_binds(&input.save_root, &output)?;
    if bubblewrap {
        super::bubblewrap::program()?;
        let binds = super::bubblewrap::bind_arguments(&output, &input.save_root);
        if !super::bubblewrap::holds(&argv(&output), &runner_argv, &binds) {
            return Err(super::bubblewrap::DROPPED.into());
        }
    } else if !output.save_binds.is_empty() || !output.runtime_binds.is_empty() {
        return Err("binds need bubblewrap, and this launch runs without it".into());
    }
    let mut redaction = LaunchRedaction::from_composition(&composition)?;
    redaction.add_env(output.env.values().cloned());
    let mut environment: std::collections::BTreeMap<_, _> = std::env::vars().collect();
    for key in &output.env_unset {
        environment.remove(key);
    }
    environment.extend(output.env.clone());
    redaction.add_env(environment.into_values());
    crate::host::launch_diagnostics::write_redaction_words(&redaction.words())?;
    // Only native append words and environment values are private. Keep the
    // fixed/typed flags and the runner command/arguments useful for diagnosis.
    eprintln!(
        "korrid plugin-launch plan: {}",
        serde_json::json!({
            "command": output.command,
            "args": redaction.argv(&output.args, &runner_argv),
            "env": output.env.keys().map(|key| (key, "[redacted]")).collect::<std::collections::BTreeMap<_,_>>(),
            "envUnset": output.env_unset, "cwd": output.cwd,
        })
    );
    let temporary = writes.targets().any(|target| target.one_launch);
    if temporary && unsafe { libc::getpid() } != 1 {
        return Err("one-launch settings require the managed game's private PID namespace".into());
    }
    // Every INI target, and every temporary target, stays out of the
    // synchronized saves, also through symlinks.
    let outside_saves: Vec<&ProvisionedFile> = writes
        .targets()
        .filter(|target| target.ini || target.one_launch)
        .map(|target| target.update)
        .collect();
    if !outside_saves.is_empty() {
        match Path::new(&input.save_root).canonicalize() {
            Ok(save_root) => {
                for update in outside_saves {
                    let target = Path::new(&update.path)
                        .canonicalize()
                        .map_err(|e| e.to_string())?;
                    if target.starts_with(&save_root) {
                        return Err("temporary native configuration must not be included in synchronized saves".into());
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    for update in writes.targets().map(|target| target.update) {
        for file in &output.files {
            let same = Path::new(&file.path) == Path::new(&update.path)
                || Path::new(&file.path)
                    .canonicalize()
                    .ok()
                    .is_some_and(|target| {
                        Path::new(&update.path).canonicalize().ok().as_ref() == Some(&target)
                    });
            if same {
                return Err(
                    "native configuration updates cannot share a target with whole-file replacements".into(),
                );
            }
        }
    }
    // ADR 0015: refuse before any declared effect and before any modifier
    // starts. Korri never starts the game without bubblewrap instead.
    if bubblewrap {
        super::bubblewrap::probe()?;
    }
    // ADR 0015: as the namespace's init, plugin-launch hears every
    // bubblewrap-enter of this launch and waits for it, so a modifier around
    // it cannot hide its failure behind its own exit status, its early exit
    // or the environment it passes on.
    let refusals = if bubblewrap && unsafe { libc::getpid() } == 1 {
        Some(super::bubblewrap::Refusals::listen()?)
    } else {
        None
    };
    if stop_arrived() {
        stopped_before_start();
    }
    // ADR 0101: a Steam engine launch makes its native writes at the engine
    // host's launch hold, after Steam Cloud's download; every other launch
    // makes them now. The game never starts before them. The hold gets its
    // own copy of the same writes: TOML and INI, persistent and one-launch.
    let native_writes = if composition.steam_engine.is_some() && unsafe { libc::getpid() } == 1 {
        let (account_root, has_writes, writes) = (
            std::path::PathBuf::from(&input.account_root),
            !writes.is_empty(),
            writes.clone(),
        );
        WriteMoment::AtHold(
            crate::steam_engine::hold::LaunchHold::start(
                crate::steam_engine::hold::channel()?,
                move || super::native_config_transaction::Transaction::begin(&account_root, writes),
                // As the namespace's init: end the launch, so no game starts
                // without its settings.
                || unsafe {
                    libc::kill(-1, libc::SIGKILL);
                },
            )?
            .with_writes(has_writes),
        )
    } else {
        WriteMoment::Now(super::native_config_transaction::Transaction::begin(
            Path::new(&input.account_root),
            writes,
        )?)
    };
    for directory in &output.directories {
        fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    }
    // A save bind's folder exists before bubblewrap binds it, also before
    // the game's first save.
    for bind in &output.save_binds {
        if let Some(location) = output.save_locations.iter().find(|l| l.key == bind.key) {
            fs::create_dir_all(&location.path).map_err(|e| e.to_string())?;
        }
    }
    for file in &output.files {
        let path = Path::new(&file.path);
        let parent = path.parent().ok_or("launch file has no parent")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        // Preserve atomic replacement, now with the runtime user's authority.
        use std::io::Write;
        let temporary = parent.join(format!(".korri-launch-{:016x}.tmp", rand::random::<u64>()));
        let result = (|| -> std::io::Result<()> {
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            output.write_all(file.content.as_bytes())?;
            output.sync_all()?;
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.map_err(|e| e.to_string())?;
        fs::File::open(parent)
            .and_then(|file| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    if input.netplay.is_some() {
        crate::netplay::password::install()?;
    }
    let mut command = Command::new(output.command);
    command.args(output.args);
    for key in output.env_unset {
        command.env_remove(key);
    }
    command.envs(output.env);
    if let Some(cwd) = output.cwd {
        command.current_dir(cwd);
    }
    if let Some(&mask) = launch_mask {
        // The composed launch gets the mask korrid inherited, not the
        // blocked SIGTERM. A stop pending in the child ends it before exec.
        unsafe {
            command.pre_exec(move || {
                match libc::pthread_sigmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut()) {
                    0 => Ok(()),
                    error => Err(std::io::Error::from_raw_os_error(error)),
                }
            });
        }
    }
    if stop_arrived() {
        if let Some(native_transaction) = native_writes.made()? {
            native_transaction.finish()?;
        }
        stopped_before_start();
    }
    // The game unit sets PrivatePIDs=yes, so this process is PID 1 of the
    // game's PID namespace. The kernel drops every signal sent to a namespace
    // init that has no handler for it, so a game exec'd here without a SIGTERM
    // handler ignores systemd's stop until the stop timeout and SIGKILL.
    if unsafe { libc::getpid() } == 1 {
        let (status, refusal) = match refusals {
            Some(refusals) => {
                let launch = command.spawn().map_err(|e| e.to_string())?.id() as libc::pid_t;
                pass_on_an_early_stop(launch);
                let ended = refusals.wait(launch)?;
                (ended.status, ended.refusal)
            }
            None => (run_as_namespace_init(command)?, None),
        };
        let native_transaction = native_writes.made();
        if temporary {
            // PID 1's exit would kill these orphans anyway. Reap them before
            // restoring files so no surviving game worker can rewrite them.
            unsafe {
                libc::kill(-1, libc::SIGKILL);
            }
            loop {
                let waited = unsafe { libc::waitpid(-1, std::ptr::null_mut(), 0) };
                if waited >= 0 {
                    continue;
                }
                if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                    break;
                }
            }
        }
        if let Some(native_transaction) = native_transaction? {
            native_transaction.finish().map_err(|error| {
                format!("game exited with {status}; native configuration recovery pending: {error}")
            })?;
        }
        if let Some(reason) = refusal {
            // bubblewrap-enter redacted its own environment's values; these
            // are the composition's words and the launch's environment.
            return Err(status_text(&redaction.text(&reason), 1024));
        }
        if let Err(error) = crate::host::launch_diagnostics::write_exit_status(status) {
            eprintln!("korrid plugin-launch exit diagnostics: {error}");
        }
        std::process::exit(status);
    }
    if let Some(native_transaction) = native_writes.made()? {
        native_transaction.finish()?;
    }
    Err(format!("cannot exec composed launch: {}", command.exec()))
}

/// ADR 0101: when korrid makes a launch's native writes.
enum WriteMoment {
    /// Before the game starts: every launch but a Steam engine one.
    Now(super::native_config_transaction::Transaction),
    /// At the Steam engine host's launch hold, after Steam Cloud's download.
    AtHold(crate::steam_engine::hold::LaunchHold<super::native_config_transaction::Transaction>),
}

impl WriteMoment {
    /// After the game: the writes to restore, `None` when an engine launch
    /// never reached its hold, or why the writes at the hold failed.
    fn made(self) -> Result<Option<super::native_config_transaction::Transaction>, String> {
        match self {
            Self::Now(transaction) => Ok(Some(transaction)),
            Self::AtHold(hold) => hold.finish(),
        }
    }
}

/// Whether a stop (SIGTERM) is pending in this process. korrid's main blocks
/// SIGTERM for plugin-launch, so a stop stays pending instead of being lost:
/// as PID 1 of the game's PID namespace, the kernel drops a default,
/// unblocked SIGTERM (#648).
fn stop_arrived() -> bool {
    let mut pending: libc::sigset_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::sigpending(&mut pending) == 0 && libc::sigismember(&pending, libc::SIGTERM) == 1
    }
}

/// A stop came before the composed launch started: end with the status of a
/// program that SIGTERM ended, as `bubblewrap-exec` does, and start nothing.
fn stopped_before_start() -> ! {
    eprintln!(
        "korrid plugin-launch: a stop arrived before the game started; Korri did not start it"
    );
    if let Err(error) = crate::host::launch_diagnostics::write_exit_status(128 + libc::SIGTERM) {
        eprintln!("korrid plugin-launch exit diagnostics: {error}");
    }
    std::process::exit(128 + libc::SIGTERM)
}

/// systemd sends a stop once, to the processes that exist at that moment. A
/// stop that reached plugin-launch between its last check and the fork never
/// reached `launch`, so plugin-launch passes it on. A stop that came after
/// the fork reached `launch` as well; it gets a second SIGTERM only when the
/// stop came in the instant between its exec and this check.
fn pass_on_an_early_stop(launch: libc::pid_t) {
    if stop_arrived() {
        unsafe {
            libc::kill(launch, libc::SIGTERM);
        }
    }
}

/// Native systemd status survives this process's early exit. It is then read
/// by the same UnitFailed path as ExecMainStatus, without reading the journal.
pub fn notify_failure(reason: &str) {
    #[cfg(target_os = "android")]
    use std::os::android::net::SocketAddrExt;
    #[cfg(target_os = "linux")]
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::{
        ffi::OsStrExt,
        net::{SocketAddr, UnixDatagram},
    };
    let Some(socket) = std::env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let send = || -> std::io::Result<()> {
        let socket = socket.as_bytes();
        let address = match socket.strip_prefix(b"@") {
            Some(name) => SocketAddr::from_abstract_name(name)?,
            None => SocketAddr::from_pathname(std::ffi::OsStr::from_bytes(socket))?,
        };
        let datagram = UnixDatagram::unbound()?;
        datagram.connect_addr(&address)?;
        let reason = status_text(reason, 1024);
        datagram.send(format!("STATUS=plugin-launch: {reason}").as_bytes())?;
        Ok(())
    };
    if let Err(error) = send() {
        eprintln!("korrid plugin-launch: cannot report failure status: {error}");
    }
}

/// Run the game as an ordinary process and wait for it, reaping orphans.
///
/// The unit's KillMode=control-group delivers stop signals to every process
/// in the unit, so the game receives SIGTERM itself; this init forwards none.
/// Returns the game's exit status in the shell's encoding.
fn run_as_namespace_init(mut command: Command) -> Result<i32, String> {
    let game = command.spawn().map_err(|e| e.to_string())?.id() as libc::pid_t;
    pass_on_an_early_stop(game);
    loop {
        let mut status = 0;
        let pid = unsafe { libc::waitpid(-1, &mut status, 0) };
        if pid == -1 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("waiting for the game failed: {error}"));
        }
        if pid == game {
            return Ok(exit_code(status));
        }
    }
}

pub(crate) fn exit_code(status: libc::c_int) -> i32 {
    if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::exit_code;

    #[test]
    fn exit_code_keeps_the_game_status() {
        assert_eq!(exit_code(0), 0);
        assert_eq!(exit_code(7 << 8), 7);
        assert_eq!(exit_code(libc::SIGTERM), 128 + libc::SIGTERM);
        assert_eq!(exit_code(libc::SIGKILL | 0x80), 128 + libc::SIGKILL);
    }
}

#[cfg(test)]
mod place_merge_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn layer_environment_unsets_arguments_and_cwd_merge_once_around_plugin_values() {
        let mut plan:PluginLaunchOutput=serde_json::from_value(json!({"command":"/bin/true","args":["plugin"],"env":{"KEEP":"plugin","CHANGE":"plugin","REMOVE":"plugin"},"envUnset":["SET"],"cwd":"/plugin"})).unwrap();
        let composition:LaunchComposition=serde_json::from_value(json!({"modifiers":[],"env":{"CHANGE":"layer","REMOVE":null,"SET":"layer"},"args":{"prepend":["before"],"append":["after"]},"cwd":"/layer"})).unwrap();
        merge_place_values(&mut plan, &composition);
        assert_eq!(plan.args, ["before", "plugin", "after"]);
        assert_eq!(plan.cwd.as_deref(), Some("/layer"));
        assert_eq!(
            plan.env,
            HashMap::from([
                ("KEEP".into(), "plugin".into()),
                ("CHANGE".into(), "layer".into()),
                ("SET".into(), "layer".into())
            ])
        );
        assert_eq!(plan.env_unset, ["REMOVE"]);
    }
}

#[cfg(test)]
mod modifier_ini_tests {
    //! A modifier's `iniUpdates` take the same path as the runner's TOML:
    //! korrid validates them, keeps one-launch values apart, and the native
    //! transaction applies and restores them (ADR 0056, ADR 0102).
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    const SECTION: &str = "[/Script/Engine.GameUserSettings]";

    fn package(dir: &Path, source: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("plugin.ts"), source).unwrap();
        fs::write(
            dir.join("manifest.json"),
            r#"{"entry":"plugin.ts","sources":["plugin.ts"]}"#,
        )
        .unwrap();
        dir.join("plugin.ts")
    }

    fn utf16(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    /// An engine adapter in miniature: it writes `bUseVSync` from the shared
    /// setting into the first game file korrid names, and reports a warning.
    const ADAPTER: &str = r#"
      export const name = "engine"
      export const title = "Engine"
      export const handlers = {
        "launch.compose": input => {
          const vsync = input.sharedSettings?.video?.vsync
          if (vsync === undefined || input.game === undefined) return input.plan
          return { ...input.plan,
            iniUpdates: [...(input.plan.iniUpdates ?? []), { path: input.game.files[0].path,
              content: "[/Script/Engine.GameUserSettings]\nbUseVSync=" + (vsync ? "True" : "False") + "\n" }],
            diagnostics: [{ code: "rounded", severity: "warning", message: "applying 50%", path: ["video", "render-scale"] }],
            appliedSettings: ["video.vsync", "video.render-scale"] }
        },
      }
    "#;

    struct Fixture {
        _root: tempfile::TempDir,
        account: PathBuf,
        ini: PathBuf,
        runner: PathBuf,
        modifier: ResolvedLaunchModifier,
        input: PluginLaunchInput,
    }

    fn fixture(runner_source: &str) -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let account = root.path().join("account");
        let ini = account.join("pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini");
        fs::create_dir_all(ini.parent().unwrap()).unwrap();
        fs::write(
            &ini,
            utf16(&format!(
                "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1280\r\n"
            )),
        )
        .unwrap();
        let runner = package(&root.path().join("runner"), runner_source);
        let modifier_source = package(&root.path().join("modifier"), ADAPTER);
        let input: PluginLaunchInput = serde_json::from_value(json!({
            "runnerId": "@test:runner/runner",
            "program": "/bin/true",
            "ref": "1",
            "accountRoot": account.display().to_string(),
            "saveRoot": account.join("saves/game").display().to_string(),
            "cacheRoot": root.path().join("cache").display().to_string(),
            "files": {},
            "artifacts": {},
        }))
        .unwrap();
        Fixture {
            account,
            ini,
            runner,
            modifier: ResolvedLaunchModifier {
                modifier_id: "@test:engine/engine".into(),
                display_change: None,
                manifest: modifier_source.with_file_name("manifest.json"),
                entry: "plugin.ts".into(),
                settings: Default::default(),
                config: Default::default(),
            },
            input,
            _root: root,
        }
    }

    impl Fixture {
        fn composition(
            &self,
            shared: serde_json::Value,
            persistent: Option<serde_json::Value>,
        ) -> LaunchComposition {
            LaunchComposition {
                modifiers: vec![self.modifier.clone()],
                without_bubblewrap: true,
                shared_settings: serde_json::from_value(shared).unwrap(),
                game: Some(PluginGameFacts {
                    install: "/games/Game".into(),
                    paths: vec!["Engine/".into()],
                    files: vec![PluginGameFile {
                        path: self.ini.display().to_string(),
                        tags: vec!["save".into()],
                        ini: None,
                    }],
                }),
                persistent: persistent.map(|shared| PersistentPreparation {
                    settings: Default::default(),
                    modifiers: vec![self.modifier.clone()],
                    shared_settings: serde_json::from_value(shared).unwrap(),
                }),
                ..Default::default()
            }
        }

        fn prepare(
            &self,
            composition: &LaunchComposition,
        ) -> Result<PreparedLaunch, PrepareFailure> {
            let command = vec![
                "korrid".into(),
                "plugin-prepare".into(),
                self.runner.display().to_string(),
                serde_json::to_string(&self.input).unwrap(),
                serde_json::to_string(composition).unwrap(),
                "release".into(),
            ];
            let command = prepare_command(&command)?;
            Ok(serde_json::from_str(&command[5]).unwrap())
        }
    }

    const RUNNER: &str = r#"
      export const name = "runner"
      export const title = "Runner"
      export const handlers = { "launch.prepare": input => ({ command: input.program, args: [] }) }
    "#;

    #[test]
    fn a_modifiers_ini_updates_are_applied_and_its_one_launch_values_restored() {
        let game = fixture(RUNNER);
        let composition = game.composition(
            json!({"video": {"vsync": true}}),
            Some(json!({"video": {"vsync": false}})),
        );
        let prepared = game.prepare(&composition).unwrap();
        // The persistent value is a direct write; the one-launch value is a
        // temporary change on top of it.
        assert_eq!(prepared.plan.ini_updates.len(), 1);
        assert!(prepared.plan.ini_updates[0]
            .content
            .contains("bUseVSync=False"));
        assert_eq!(prepared.temporary_ini.len(), 1);
        assert!(prepared.temporary_ini[0]
            .effective
            .content
            .contains("bUseVSync=True"));
        // The adapter's diagnostic is a launch warning, and the plan keeps none.
        assert!(prepared.plan.diagnostics.is_empty());
        assert_eq!(prepared.warnings.len(), 1);
        assert_eq!(prepared.warnings[0].setting, "video.render-scale");
        assert_eq!(prepared.warnings[0].runner_id, "@test:engine/engine");
        // Preparation writes nothing.
        assert_eq!(
            fs::read(&game.ini).unwrap(),
            utf16(&format!(
                "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1280\r\n"
            ))
        );

        let transaction = super::super::native_config_transaction::Transaction::begin(
            &game.account,
            prepared.native_writes(),
        )
        .unwrap();
        assert_eq!(
            fs::read(&game.ini).unwrap(),
            utf16(&format!(
                "{SECTION}\r\nbUseVSync=True\r\nResolutionSizeX=1280\r\n"
            ))
        );
        // The game's menu changes a key Korri does not set.
        fs::write(
            &game.ini,
            utf16(&format!(
                "{SECTION}\r\nbUseVSync=True\r\nResolutionSizeX=1920\r\n"
            )),
        )
        .unwrap();
        transaction.finish().unwrap();
        assert_eq!(
            fs::read(&game.ini).unwrap(),
            utf16(&format!(
                "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1920\r\n"
            ))
        );
    }

    /// ADR 0057: the runner's "not supported" warning stands only for a
    /// shared value no modifier applied. A path the modifier was not given
    /// does not count.
    #[test]
    fn a_shared_value_an_adapter_applied_has_no_runner_warning() {
        let game = fixture(RUNNER);
        let mut composition =
            game.composition(json!({"video": {"vsync": true, "fps-limit": 30}}), None);
        let pending = |setting: &str| super::super::typed_settings::LaunchWarning {
            setting: setting.into(),
            runner_id: "@test:runner/runner".into(),
            build: "runner".into(),
            message: "not supported by @test:runner/runner".into(),
        };
        composition.pending_warnings = vec![pending("video.vsync"), pending("video.fps-limit")];
        let prepared = game.prepare(&composition).unwrap();
        let mut shown: Vec<_> = prepared
            .warnings
            .iter()
            .map(|w| (w.setting.as_str(), w.runner_id.as_str()))
            .collect();
        shown.sort();
        // vsync was applied; fps-limit was not; render-scale was claimed but
        // never given, and only the adapter's own warning names it.
        assert_eq!(
            shown,
            [
                ("video.fps-limit", "@test:runner/runner"),
                ("video.render-scale", "@test:engine/engine"),
            ]
        );
        assert!(prepared.plan.applied_settings.is_empty());
    }

    #[test]
    fn modifier_ini_updates_meet_the_runner_rules() {
        let game = fixture(RUNNER);
        for (target, reason) in [
            (
                game.account.join("saves/game/GameUserSettings.ini"),
                "outside saveRoot",
            ),
            (
                PathBuf::from("/etc/GameUserSettings.ini"),
                "inside accountRoot",
            ),
        ] {
            let mut composition = game.composition(json!({"video": {"vsync": true}}), None);
            composition.game.as_mut().unwrap().files[0].path = target.display().to_string();
            let failure = game.prepare(&composition).err().unwrap();
            assert!(failure.message.contains(reason), "{}", failure.message);
            assert_eq!(
                failure.cause,
                Some(crate::FailureCause::LaunchOptionNeedsSetup)
            );
        }
        // The same file as a whole-file replacement or a TOML target.
        for runner in [
            RUNNER.replace("args: [] }", "args: [], files: [{ path: input.accountRoot + '/pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini', content: '' }] }"),
            RUNNER.replace("args: [] }", "args: [], tomlUpdates: [{ path: input.accountRoot + '/pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini', content: '' }] }"),
        ] {
            let game = fixture(&runner);
            let composition = game.composition(json!({"video": {"vsync": true}}), None);
            let failure = game.prepare(&composition).err().unwrap();
            assert!(
                failure.message.contains("whole-file") || failure.message.contains("both TOML and INI"),
                "{}",
                failure.message
            );
        }
    }

    /// ADR 0102: a runner that translates a shared setting keeps it. korrid
    /// gives an engine adapter only what the runner does not declare, so the
    /// runner's own key is not overwritten.
    #[test]
    fn a_key_the_runner_translates_is_not_overwritten_by_an_adapter() {
        let runner = r#"
          export const name = "runner"
          export const title = "Runner"
          export const handlers = {
            "settings.describe": () => ({ shared: ["video.vsync"], revision: "1", schema: { type: "object", properties: {} } }),
            "launch.prepare": input => ({ command: input.program, args: [], iniUpdates: [{
              path: input.accountRoot + "/pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini",
              content: "[/Script/Engine.GameUserSettings]\nbUseVSync=" + (input.overrides.settings.video.vsync ? "True" : "False") + "\n" }] }),
          }
        "#;
        let mut game = fixture(runner);
        let mut settings = serde_json::from_value(json!({"video": {"vsync": false}})).unwrap();
        let snapshot = crate::script::source::SourceSnapshot::plugin(runner).unwrap();
        let check = super::super::typed_settings::validate_runner(
            &snapshot,
            &mut settings,
            "@test:runner/runner",
            "build",
        )
        .unwrap();
        assert!(check.untranslated.is_empty());
        game.input.overrides = Some(PluginLaunchOverrides {
            settings,
            config: None,
        });
        // korrid fills sharedSettings from the runner check: vsync is not in it.
        let composition =
            game.composition(serde_json::to_value(&check.untranslated).unwrap(), None);
        let prepared = game.prepare(&composition).unwrap();
        assert_eq!(prepared.plan.ini_updates.len(), 1);
        super::super::native_config_transaction::Transaction::begin(
            &game.account,
            prepared.native_writes(),
        )
        .unwrap()
        .finish()
        .unwrap();
        assert_eq!(
            fs::read(&game.ini).unwrap(),
            utf16(&format!(
                "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1280\r\n"
            ))
        );
        // A runner that does not declare it leaves it to the adapter.
        let mut settings =
            serde_json::from_value(json!({"video": {"vsync": true, "fps-limit": 30}})).unwrap();
        let check = super::super::typed_settings::validate_runner(
            &crate::script::source::SourceSnapshot::plugin(RUNNER).unwrap(),
            &mut settings,
            "@test:runner/runner",
            "build",
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&check.untranslated).unwrap(),
            json!({"video": {"vsync": true, "fps-limit": 30}})
        );
        let mut deferred: Vec<_> = check
            .untranslated_warnings
            .iter()
            .map(|w| (w.setting.as_str(), w.message.as_str()))
            .collect();
        deferred.sort();
        assert_eq!(
            deferred,
            [
                ("video.fps-limit", "not supported by @test:runner/runner"),
                ("video.vsync", "not supported by @test:runner/runner"),
            ]
        );
    }

    #[test]
    fn game_facts_list_the_install_breadth_first_and_the_manifest_files() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("common/HOT WHEELS UNLEASHED");
        for dir in [
            "Engine/Binaries/ThirdParty",
            "hotwheels/Binaries/Win64",
            "hotwheels/Content/Paks",
            "deep/a/b/c/d",
        ] {
            fs::create_dir_all(install.join(dir)).unwrap();
        }
        for file in [
            "hotwheels.exe",
            "hotwheels/Binaries/Win64/hotwheels-Win64-Shipping.exe",
            "hotwheels/Content/Paks/pakchunk0-WindowsNoEditor.pak",
            "deep/a/b/c/d/too-deep.txt",
        ] {
            fs::write(install.join(file), b"").unwrap();
        }
        std::os::unix::fs::symlink("/", install.join("link")).unwrap();
        let saved = root.path().join("pfx/hotwheels/Saved");
        fs::create_dir_all(saved.join("SaveGames")).unwrap();
        fs::create_dir_all(saved.join("Config/WindowsNoEditor")).unwrap();
        let mut utf16 = vec![0xff, 0xfe];
        for unit in "[ScalabilityGroups]\r\nsg.ResolutionQuality=100.000000\r\n[/Script/hotwheels.GameSpecificGameUserSettings]\r\nResolutionScale=100\r\nbUseVSync=True\r\n[Bad\u{7}]\r\nk=1\r\n".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(saved.join("SaveGames/GameUserSettings.ini"), utf16).unwrap();
        fs::write(saved.join("SaveGames/PlayerProfile.sav"), b"").unwrap();
        fs::write(saved.join("Config/WindowsNoEditor/Engine.ini"), b"").unwrap();
        let facts = game_facts(&crate::ludusavi::GameLocations {
            install: install.clone(),
            locations: vec![
                (
                    saved.join("Config/WindowsNoEditor").display().to_string(),
                    vec!["config".into()],
                ),
                (
                    saved.join("Save*").display().to_string(),
                    vec!["save".into()],
                ),
                (
                    root.path().join("missing").display().to_string(),
                    vec!["config".into()],
                ),
            ],
        });
        assert_eq!(facts.install, install.display().to_string());
        assert_eq!(
            &facts.paths[..5],
            ["Engine/", "deep/", "hotwheels/", "hotwheels.exe", "link"]
        );
        assert!(facts
            .paths
            .contains(&"hotwheels/Content/Paks/pakchunk0-WindowsNoEditor.pak".to_owned()));
        assert!(facts.paths.contains(&"deep/a/b/c/".to_owned()));
        assert!(!facts
            .paths
            .iter()
            .any(|path| path.contains("too-deep") || path.starts_with("link/")));
        assert_eq!(
            facts.files,
            vec![
                PluginGameFile {
                    path: saved
                        .join("Config/WindowsNoEditor/Engine.ini")
                        .display()
                        .to_string(),
                    tags: vec!["config".into()],
                    ini: Some(PluginIniStructure {
                        sections: vec![],
                        truncated: false,
                    }),
                },
                PluginGameFile {
                    path: saved
                        .join("SaveGames/GameUserSettings.ini")
                        .display()
                        .to_string(),
                    tags: vec!["save".into()],
                    // Names only: no value reaches a plugin.
                    ini: Some(PluginIniStructure {
                        sections: vec![
                            PluginIniSection {
                                name: "ScalabilityGroups".into(),
                                keys: vec!["sg.ResolutionQuality".into()],
                            },
                            PluginIniSection {
                                name: "/Script/hotwheels.GameSpecificGameUserSettings".into(),
                                keys: vec!["ResolutionScale".into(), "bUseVSync".into()],
                            },
                        ],
                        truncated: true,
                    }),
                },
                PluginGameFile {
                    path: saved
                        .join("SaveGames/PlayerProfile.sav")
                        .display()
                        .to_string(),
                    tags: vec!["save".into()],
                    ini: None,
                },
            ]
        );
    }

    #[test]
    fn game_facts_stay_within_their_bounds() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..(GAME_PATH_LIMIT + 10) {
            fs::write(root.path().join(format!("{index:04}.dat")), b"").unwrap();
        }
        let facts = game_facts(&crate::ludusavi::GameLocations {
            install: root.path().into(),
            locations: vec![(root.path().display().to_string(), vec!["config".into()])],
        });
        assert_eq!(facts.paths.len(), GAME_PATH_LIMIT);
        assert_eq!(facts.files.len(), GAME_FILE_LIMIT);
        // One INI file over the section and key bounds.
        let mut text = String::new();
        for section in 0..(INI_SECTION_LIMIT + 1) {
            text.push_str(&format!("[S{section}]\n"));
            for key in 0..5 {
                text.push_str(&format!("k{key}=1\n"));
            }
        }
        let ini = root.path().join("big.ini");
        fs::write(&ini, text).unwrap();
        let mut budget = INI_STRUCTURE_BYTES;
        let structure = ini_structure(&ini, &mut budget).unwrap();
        assert!(structure.truncated);
        assert_eq!(
            structure
                .sections
                .iter()
                .map(|s| s.keys.len())
                .sum::<usize>(),
            INI_KEY_LIMIT
        );
        assert!(structure.sections.len() <= INI_SECTION_LIMIT);
        let mut small = 10;
        assert!(ini_structure(&ini, &mut small).unwrap().sections.len() < 3);
        fs::write(&ini, vec![b'#'; INI_READ_BYTES as usize + 1]).unwrap();
        assert_eq!(
            ini_structure(&ini, &mut budget),
            Some(PluginIniStructure {
                sections: vec![],
                truncated: true
            })
        );
    }

    #[test]
    fn game_facts_reach_only_a_prepared_launch_with_modifiers() {
        let facts = PluginGameFacts {
            install: "/games/Game".into(),
            paths: vec![],
            files: vec![],
        };
        let with = |composition: &LaunchComposition| -> Vec<String> {
            vec![
                "korrid".into(),
                "plugin-prepare".into(),
                "/p/plugin.ts".into(),
                "{}".into(),
                serde_json::to_string(composition).unwrap(),
                "release".into(),
            ]
        };
        let mut bare = with(&LaunchComposition::default());
        add_game_facts(&mut bare, facts.clone()).unwrap();
        assert_eq!(bare, with(&LaunchComposition::default()));
        let modified = LaunchComposition {
            modifiers: vec![ResolvedLaunchModifier {
                modifier_id: "@test:engine/engine".into(),
                display_change: None,
                manifest: "/m/manifest.json".into(),
                entry: "plugin.ts".into(),
                settings: Default::default(),
                config: Default::default(),
            }],
            ..Default::default()
        };
        let mut command = with(&modified);
        add_game_facts(&mut command, facts.clone()).unwrap();
        let composition: LaunchComposition = serde_json::from_str(&command[4]).unwrap();
        assert_eq!(composition.game, Some(facts));
    }
}
