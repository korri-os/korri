//! ADR 0100 amendment (owner, 2026-12-08): the `paths` of a library release
//! that names its own `program`. Each key has one fixed meaning and one fixed
//! base folder; its value is a path relative to that base, or a list of such
//! paths where the key allows one.
//!
//! | key           | base             | list | Korri does                           |
//! |---------------|------------------|------|--------------------------------------|
//! | `save`        | save root        | yes  | save location, kind save             |
//! | `states`      | save root        | yes  | save location, kind savestate        |
//! | `screenshots` | save root        | yes  | save location, kind screenshot       |
//! | `config`      | save root        | yes  | save location, kind save             |
//! | `logs`        | save root        | yes  | a writable folder, never synced      |
//! | `cache`       | game cache folder| no   | `XDG_CACHE_HOME`, never synced       |
//! | `cwd`         | program's folder | no   | the working folder                   |
//!
//! A list gives one save location per path. The first path takes the bare key
//! (`save`); each later path takes `<key>:<path>`, the path as written
//! without `.` or repeated `/` (`save:slot2`). A later path's key depends only
//! on its key and its own path, never on its place in the list.
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use super::optional_non_null;
use crate::saves::types::{SaveKind, SaveLocation};

#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReleasePaths {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub save: Option<PathList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub states: Option<PathList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub screenshots: Option<PathList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub config: Option<PathList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub logs: Option<PathList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub cache: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub cwd: Option<String>,
}

/// One relative path, or a list of them.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(
    untagged,
    expecting = "a path relative to its base folder, or a list of such paths"
)]
pub enum PathList {
    One(String),
    Many(Vec<String>),
}

impl PathList {
    fn paths(&self) -> &[String] {
        match self {
            Self::One(path) => std::slice::from_ref(path),
            Self::Many(paths) => paths,
        }
    }
}

/// The folders korrid gives `@korri:native` besides the save locations:
/// `PluginLaunchInput.paths`, every path absolute.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchPaths {
    /// The working folder: `paths.cwd` under the program's folder, or that
    /// folder.
    pub cwd: String,
    /// The game's cache folder, or `paths.cache` under it.
    pub cache: String,
    /// The `paths.logs` folders under the save root.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<String>,
}

/// A release's paths, resolved against the folders of one launch.
#[derive(Debug, PartialEq, Eq)]
pub struct Resolved {
    pub save_locations: Vec<SaveLocation>,
    pub paths: LaunchPaths,
}

/// The save-root keys that are save locations, with their kinds.
const SAVE_KEYS: [(&str, SaveKind); 4] = [
    ("save", SaveKind::Save),
    ("states", SaveKind::Savestate),
    ("screenshots", SaveKind::Screenshot),
    ("config", SaveKind::Save),
];

/// A path relative to its base: not empty, no NUL, no root, `.` or `..`.
/// Returns it with `/` between its parts.
fn relative(key: &str, path: &str) -> Result<String, String> {
    let parts: Option<Vec<&str>> = Path::new(path)
        .components()
        .map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect();
    match parts {
        Some(parts) if !parts.is_empty() && !path.contains('\0') => Ok(parts.join("/")),
        _ => Err(format!(
            "paths.{key}: `{path}` must be a path relative to its base folder, without `.` or `..`"
        )),
    }
}

impl ReleasePaths {
    fn lists(&self) -> [(&'static str, Option<&PathList>); 5] {
        [
            ("save", self.save.as_ref()),
            ("states", self.states.as_ref()),
            ("screenshots", self.screenshots.as_ref()),
            ("config", self.config.as_ref()),
            ("logs", self.logs.as_ref()),
        ]
    }

    /// Every save-root path by key, checked: lists are not empty, and no
    /// folder under the save root repeats or holds another one.
    fn save_root_paths(&self) -> Result<Vec<(&'static str, Vec<String>)>, String> {
        let mut all: Vec<(&str, String)> = Vec::new();
        let mut keyed = Vec::new();
        for (key, list) in self.lists() {
            let Some(list) = list else { continue };
            if list.paths().is_empty() {
                return Err(format!("paths.{key} lists no path"));
            }
            let mut paths = Vec::new();
            for path in list.paths() {
                let path = relative(key, path)?;
                if let Some((other, _)) = all.iter().find(|(_, other)| {
                    Path::new(other).starts_with(&path) || Path::new(&path).starts_with(other)
                }) {
                    return Err(format!(
                        "paths.{key}: `{path}` repeats or nests a folder of paths.{other}; each folder under the save root has one use"
                    ));
                }
                all.push((key, path.clone()));
                paths.push(path);
            }
            keyed.push((key, paths));
        }
        Ok(keyed)
    }

    /// Checks every path; korrid refuses the library file otherwise.
    pub fn check(&self) -> Result<(), String> {
        self.save_root_paths()?;
        for (key, path) in [("cache", &self.cache), ("cwd", &self.cwd)] {
            if let Some(path) = path {
                relative(key, path)?;
            }
        }
        Ok(())
    }

    /// The release's folders for one launch: save locations under
    /// `save_root`, logs under it, the cache under `cache_folder` and the
    /// working folder under the program's folder.
    pub fn resolve(
        &self,
        save_root: &Path,
        cache_folder: &Path,
        program: &Path,
    ) -> Result<Resolved, String> {
        let under = |base: &Path, key: &str, path: &Option<String>| -> Result<PathBuf, String> {
            Ok(match path {
                Some(path) => base.join(relative(key, path)?),
                None => base.to_path_buf(),
            })
        };
        let text = |path: PathBuf| path.display().to_string();
        let mut save_locations = Vec::new();
        let mut logs = Vec::new();
        for (key, paths) in self.save_root_paths()? {
            let kind = SAVE_KEYS
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, kind)| kind);
            for (index, path) in paths.iter().enumerate() {
                let folder = text(save_root.join(path));
                match kind {
                    Some(kind) => save_locations.push(SaveLocation {
                        key: location_key(key, index, path),
                        kind: kind.clone(),
                        path: folder,
                    }),
                    None => logs.push(folder),
                }
            }
        }
        let program_folder = program.parent().unwrap_or(Path::new("/"));
        Ok(Resolved {
            save_locations,
            paths: LaunchPaths {
                cwd: text(under(program_folder, "cwd", &self.cwd)?),
                cache: text(under(cache_folder, "cache", &self.cache)?),
                logs,
            },
        })
    }
}

/// The save location key of the `index`th path of a list: the bare key for
/// the first, `<key>:<path>` for every later one.
fn location_key(key: &str, index: usize, path: &str) -> String {
    if index == 0 {
        key.to_owned()
    } else {
        format!("{key}:{path}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(yaml: &str) -> Vec<(String, String)> {
        let paths: ReleasePaths = serde_yaml::from_str(yaml).unwrap();
        paths
            .resolve(Path::new("/s"), Path::new("/c"), Path::new("/p/run"))
            .unwrap()
            .save_locations
            .into_iter()
            .map(|location| (location.key, location.path))
            .collect()
    }

    /// The first path of a list takes the bare key; every later path takes
    /// `<key>:<path>`, written without `.` or repeated `/`.
    #[test]
    fn a_list_gives_the_first_path_the_bare_key_and_each_later_one_its_own() {
        assert_eq!(
            keys("{save: [a, b//c/./, d]}"),
            [
                ("save".into(), "/s/a".into()),
                ("save:b/c".into(), "/s/b/c".into()),
                ("save:d".into(), "/s/d".into()),
            ]
        );
    }

    /// A later path's key does not depend on its place in the list: adding,
    /// removing or reordering later paths keeps every other key. Only the
    /// first path decides which folder holds the bare key.
    #[test]
    fn later_keys_stay_when_the_list_changes_order() {
        let before = keys("{states: [main, b, c]}");
        let after = keys("{states: [main, c, x, b]}");
        for key in before {
            assert!(after.contains(&key), "{key:?}");
        }
    }

    /// `config` is a save location of kind save; `logs` is none.
    #[test]
    fn config_is_a_save_and_logs_are_not() {
        let paths: ReleasePaths = serde_yaml::from_str("{config: cfg, logs: [l1, l2]}").unwrap();
        let resolved = paths
            .resolve(Path::new("/s"), Path::new("/c"), Path::new("/p/run"))
            .unwrap();
        assert_eq!(
            resolved.save_locations,
            [SaveLocation {
                key: "config".into(),
                kind: SaveKind::Save,
                path: "/s/cfg".into(),
            }]
        );
        assert_eq!(resolved.paths.logs, ["/s/l1", "/s/l2"]);
        assert_eq!(resolved.paths.cwd, "/p");
        assert_eq!(resolved.paths.cache, "/c");
    }

    /// The YAML a person writes comes back the same.
    #[test]
    fn paths_keep_their_written_shape() {
        let yaml = "save: memcard\nstates:\n- a\n- b\ncwd: data\n";
        let paths: ReleasePaths = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(serde_yaml::to_string(&paths).unwrap(), yaml);
    }
}
