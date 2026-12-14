//! ADR 0102: the bounded facts korrid gives a launch's engine adapters,
//! read from the game's confirmed install and its manifest locations.
use super::*;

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
pub(super) fn ini_structure(path: &Path, budget: &mut usize) -> Option<PluginIniStructure> {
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
    let document = crate::launcher::native_ini::Document::decode(&bytes).ok()?;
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
