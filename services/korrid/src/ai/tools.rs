//! The AI interface's tools (ADR 0121, point 9): read a file and list a
//! folder, only inside one game's own folders. korrid runs every call; the
//! provider plugin only declares the tools in its vendor's format and
//! carries the results back. Every call is read-only.
//!
//! A path must be absolute, must not hold `..`, must sit under a root as
//! written, and must still sit under a root after its symlinks resolve.
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::RpcFailure;

pub(crate) const READ_FILE: &str = "read_file";
pub(crate) const LIST_FOLDER: &str = "list_folder";

/// The largest part of one file a read returns.
pub(crate) const MAX_READ_BYTES: u64 = 64 * 1024;
/// The most entries one listing returns.
const MAX_ENTRIES: usize = 500;

/// The folders the tools may read: each one real (symlinks resolved).
#[derive(Clone, Debug)]
pub(crate) struct Roots(Vec<PathBuf>);

impl Roots {
    /// The folders among `folders` that exist, resolved. None existing is a
    /// failure: tools with nothing to read are no tools.
    pub(crate) fn new(folders: impl IntoIterator<Item = PathBuf>) -> Result<Self, RpcFailure> {
        let mut roots: Vec<PathBuf> = Vec::new();
        for folder in folders {
            if let Ok(real) = std::fs::canonicalize(&folder) {
                // The file system's root is never one game's folder.
                if real.is_dir() && real.parent().is_some() && !roots.contains(&real) {
                    roots.push(real);
                }
            }
        }
        if roots.is_empty() {
            return Err(RpcFailure::new(
                "GameHasNoFolders",
                "This game has no save folder or program folder on this device yet.",
            ));
        }
        Ok(Self(roots))
    }

    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.0
    }

    fn listed(&self) -> String {
        self.0
            .iter()
            .map(|root| root.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// A tool as korrid declares it, vendor-neutral: the provider plugin turns
/// it into its vendor's format.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ToolSpec {
    pub name: &'static str,
    pub description: String,
    /// A JSON Schema for the call's arguments.
    pub parameters: serde_json::Value,
}

pub(crate) fn specs(roots: &Roots) -> Vec<ToolSpec> {
    let path = serde_json::json!({
        "type": "object",
        "properties": {"path": {"type": "string", "description": "An absolute path"}},
        "required": ["path"],
        "additionalProperties": false
    });
    let within = format!("Only paths inside these folders work: {}.", roots.listed());
    vec![
        ToolSpec {
            name: LIST_FOLDER,
            description: format!(
                "List a folder's entries: each one's name, kind and size. {within}"
            ),
            parameters: path.clone(),
        },
        ToolSpec {
            name: READ_FILE,
            description: format!(
                "Read a text file; at most {} KiB of it come back. {within}",
                MAX_READ_BYTES / 1024
            ),
            parameters: path,
        },
    ]
}

/// One tool call the model asked for, as the provider plugin hands it over.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ToolCall {
    /// The vendor's id for the call, carried back with its result.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

/// What korrid tells the model a call gave.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ToolResult {
    pub id: String,
    pub content: String,
}

/// What a call did, for the caller to see.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiToolCall {
    pub name: String,
    pub path: String,
    /// A short account: the bytes read, the entries listed, or why korrid
    /// refused.
    pub outcome: String,
}

/// Run one call under the checks. A refusal is a result the model reads,
/// not a failure of the question.
pub(crate) fn run(roots: &Roots, call: &ToolCall) -> (ToolResult, AiToolCall) {
    let path = call
        .arguments
        .get("path")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let done = match call.name.as_str() {
        READ_FILE => resolve(roots, &path).and_then(|real| read(&real)),
        LIST_FOLDER => resolve(roots, &path).and_then(|real| list(&real)),
        _ => Err(format!("there is no tool named {}", call.name)),
    };
    let (content, outcome) = match done {
        Ok((content, outcome)) => (content, outcome),
        Err(why) => (format!("Refused: {why}"), format!("refused: {why}")),
    };
    (
        ToolResult {
            id: call.id.clone(),
            content,
        },
        AiToolCall {
            name: call.name.clone(),
            path,
            outcome,
        },
    )
}

/// The real path for `raw`, if it is inside the roots before and after its
/// symlinks resolve.
pub(crate) fn resolve(roots: &Roots, raw: &str) -> Result<PathBuf, String> {
    let path = Path::new(raw);
    if raw.is_empty() || !path.is_absolute() {
        return Err("give an absolute path".into());
    }
    if path.components().any(|part| part == Component::ParentDir) {
        return Err("a path may not hold ..".into());
    }
    let inside = |path: &Path| roots.paths().iter().any(|root| path.starts_with(root));
    if !inside(path) {
        return Err(format!("{raw} is outside the game's folders"));
    }
    let real = std::fs::canonicalize(path).map_err(|_| format!("{raw} does not exist"))?;
    if !inside(&real) {
        return Err(format!("{raw} leads outside the game's folders"));
    }
    Ok(real)
}

fn read(real: &Path) -> Result<(String, String), String> {
    let meta = std::fs::metadata(real).map_err(|error| error.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(real)
        .and_then(|file| file.take(MAX_READ_BYTES).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    let size = meta.len();
    let cut = if size > MAX_READ_BYTES {
        format!("\n[Only the first {MAX_READ_BYTES} of {size} bytes.]")
    } else {
        String::new()
    };
    match String::from_utf8(bytes) {
        Ok(text) => Ok((format!("{text}{cut}"), format!("read {size} bytes"))),
        Err(_) => Ok((
            format!("A binary file of {size} bytes; it is not text."),
            format!("binary, {size} bytes"),
        )),
    }
}

fn list(real: &Path) -> Result<(String, String), String> {
    if !real.is_dir() {
        return Err("not a folder".into());
    }
    let mut lines = Vec::new();
    let mut total = 0;
    for entry in std::fs::read_dir(real).map_err(|error| error.to_string())? {
        let Ok(entry) = entry else { continue };
        total += 1;
        if lines.len() == MAX_ENTRIES {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let line = match entry.file_type() {
            Ok(kind) if kind.is_symlink() => format!("link {name}"),
            Ok(kind) if kind.is_dir() => format!("folder {name}/"),
            Ok(_) => format!(
                "file {name} ({} bytes)",
                entry.metadata().map(|meta| meta.len()).unwrap_or(0)
            ),
            Err(_) => format!("unknown {name}"),
        };
        lines.push(line);
    }
    lines.sort();
    if total > MAX_ENTRIES {
        lines.push(format!("[Only {MAX_ENTRIES} of {total} entries.]"));
    }
    let content = if lines.is_empty() {
        format!("{} is empty.", real.display())
    } else {
        format!("{}:\n{}", real.display(), lines.join("\n"))
    };
    Ok((content, format!("{total} entries")))
}

/// The game's own folders for the device owner: its save folder and each
/// release program's folder.
pub(crate) fn game_roots(
    host: &crate::host::HostRuntime,
    game_id: &str,
) -> Result<Roots, RpcFailure> {
    let root = host.route_root()?;
    let account = crate::saves::account_root(root, &host.launch_person()?)
        .map_err(|message| RpcFailure::new("DeviceNeedsOwner", message))?;
    let state = crate::config::snapshot::ConfigSnapshotCoordinator::new(root).reload();
    if let Some(diagnostic) = &state.diagnostic {
        return Err(crate::snapshot_diagnostic_failure(diagnostic));
    }
    let game = state.snapshot.library.get(game_id).ok_or_else(|| {
        RpcFailure::new(
            "GameNotFound",
            "This game is not in the library. Check the game ID with `korri library games list`.",
        )
    })?;
    let saves =
        crate::config::release_paths::Layout::new(&account, game_id, Path::new("/"), None).saves;
    let programs = game.releases.iter().filter_map(|release| {
        let program = release.program.as_ref()?;
        Some(
            crate::config::release_paths::Layout::new(
                &account,
                game_id,
                Path::new(&program.0),
                None,
            )
            .program_dir,
        )
    });
    Roots::new(std::iter::once(saves).chain(programs))
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
