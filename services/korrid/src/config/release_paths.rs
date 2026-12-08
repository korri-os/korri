//! ADR 0100 (owner, 2026-12-08): `paths` on a library release that names its
//! own `program`. A fixed set of keys, each with one meaning and one base
//! folder. A value is a path relative to that base, without `..`; the keys
//! marked "list" also take a list of such paths.
//!
//! | key         | base                   | list | Korri does                       |
//! |-------------|------------------------|------|----------------------------------|
//! | save        | the game's save root   | yes  | save location, kind save         |
//! | states      | the game's save root   | yes  | save location, kind savestate    |
//! | screenshots | the game's save root   | yes  | save location, kind screenshot   |
//! | config      | the game's save root   | yes  | save location, kind save         |
//! | cache       | the game's cache folder| no   | `XDG_CACHE_HOME`; never synced   |
//! | logs        | the game's save root   | yes  | writable; never synced           |
//! | cwd         | the program's folder   | no   | the working folder               |
//!
//! A single path keeps the bare key as its save location key (`save`), so
//! existing history lines up. Every entry of a list takes `<key>:<path>`, so
//! reordering a list never moves history. Going from one path to a list
//! changes the key.
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use super::optional_non_null;
use crate::saves::types::{SaveKind, SaveLocation};

/// One path, or a list of paths.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(untagged)]
pub enum OneOrList {
    One(String),
    List(Vec<String>),
}

/// The `paths` of a release `program`. Every key is optional.
#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReleasePaths {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub save: Option<OneOrList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub states: Option<OneOrList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub screenshots: Option<OneOrList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub config: Option<OneOrList>,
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
    pub logs: Option<OneOrList>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub cwd: Option<String>,
}

/// Without a synced key, the runner gives the program one location, `save`,
/// at `<saveRoot>/save` (ADR 0100). `logs` must stay apart from it too.
const DEFAULT_SAVE: &str = "save";

/// The folders korrid resolved for one launch of a release program, given
/// to `@korri:native` as `PluginLaunchInput.paths`. Its save locations go in
/// `PluginLaunchInput.saveLocations`.
#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProgramPaths {
    /// The folder `XDG_CACHE_HOME` names: writable, never synced.
    pub cache: String,
    /// Writable folders under the save root that are never synced.
    pub logs: Vec<String>,
    /// The program's working folder.
    pub cwd: String,
}

/// The path with only normal parts, joined by `/`; `None` for an empty or
/// absolute path, or one with `..`, `.` alone or NUL.
fn normal(path: &str) -> Option<String> {
    let parts = Path::new(path)
        .components()
        .map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    (!path.contains('\0') && !parts.is_empty()).then(|| parts.join("/"))
}

impl OneOrList {
    fn paths(&self) -> &[String] {
        match self {
            Self::One(path) => std::slice::from_ref(path),
            Self::List(paths) => paths,
        }
    }

    /// `(location key, normal path)` for each path.
    fn keyed(&self, key: &str) -> Vec<(String, String)> {
        self.paths()
            .iter()
            .filter_map(|path| normal(path))
            .map(|path| match self {
                Self::One(_) => (key.to_owned(), path),
                Self::List(_) => (format!("{key}:{path}"), path),
            })
            .collect()
    }
}

impl ReleasePaths {
    fn synced(&self) -> [(&'static str, SaveKind, Option<&OneOrList>); 4] {
        [
            ("save", SaveKind::Save, self.save.as_ref()),
            ("states", SaveKind::Savestate, self.states.as_ref()),
            (
                "screenshots",
                SaveKind::Screenshot,
                self.screenshots.as_ref(),
            ),
            ("config", SaveKind::Save, self.config.as_ref()),
        ]
    }

    /// Refuses a path that is empty, absolute, or has `..`; an empty list;
    /// and two folders under the save root that are the same or one inside
    /// the other.
    pub fn validate(&self) -> Result<(), String> {
        let lists = self
            .synced()
            .into_iter()
            .map(|(key, _, value)| (key, value))
            .chain([("logs", self.logs.as_ref())]);
        let mut under_save_root: Vec<(&str, String)> = Vec::new();
        for (key, value) in lists {
            let Some(value) = value else { continue };
            if value.paths().is_empty() {
                return Err(format!("paths.{key} names no path"));
            }
            for path in value.paths() {
                let path = normal(path)
                    .ok_or_else(|| format!("paths.{key} must be relative paths without `..`"))?;
                under_save_root.push((key, path));
            }
        }
        for (key, value) in [("cache", &self.cache), ("cwd", &self.cwd)] {
            if value.as_deref().is_some_and(|path| normal(path).is_none()) {
                return Err(format!("paths.{key} must be a relative path without `..`"));
            }
        }
        if self.synced().iter().all(|(_, _, value)| value.is_none()) {
            under_save_root.push(("save", DEFAULT_SAVE.to_owned()));
        }
        for (index, (key, path)) in under_save_root.iter().enumerate() {
            for (other_key, other) in &under_save_root[index + 1..] {
                if Path::new(path).starts_with(other) || Path::new(other).starts_with(path) {
                    return Err(format!(
                        "paths.{key} `{path}` and paths.{other_key} `{other}` must not be the same folder or one inside the other"
                    ));
                }
            }
        }
        Ok(())
    }

    /// The save locations and folders of one launch. `validate` has
    /// accepted these paths.
    pub fn resolve(
        &self,
        save_root: &Path,
        cache: &Path,
        program: &Path,
    ) -> (Vec<SaveLocation>, ProgramPaths) {
        let text = |path: PathBuf| path.display().to_string();
        let save_locations = self
            .synced()
            .into_iter()
            .filter_map(|(key, kind, value)| Some((key, kind, value?)))
            .flat_map(|(key, kind, value)| {
                value
                    .keyed(key)
                    .into_iter()
                    .map(move |(key, path)| SaveLocation {
                        key,
                        kind: kind.clone(),
                        path: text(save_root.join(path)),
                    })
            })
            .collect();
        let under = |base: &Path, path: &Option<String>| {
            text(
                path.as_deref()
                    .and_then(normal)
                    .map_or_else(|| base.to_owned(), |path| base.join(path)),
            )
        };
        let folder = program.parent().unwrap_or(Path::new("/"));
        let paths = ProgramPaths {
            cache: under(cache, &self.cache),
            logs: self
                .logs
                .iter()
                .flat_map(|logs| logs.paths())
                .filter_map(|path| normal(path))
                .map(|path| text(save_root.join(path)))
                .collect(),
            cwd: under(folder, &self.cwd),
        };
        (save_locations, paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(yaml: &str) -> Vec<(String, String)> {
        let paths: ReleasePaths = serde_yaml::from_str(yaml).unwrap();
        paths.validate().unwrap();
        paths
            .resolve(Path::new("/s"), Path::new("/c"), Path::new("/p/run"))
            .0
            .into_iter()
            .map(|location| (location.key, location.path))
            .collect()
    }

    /// Every path of a list takes `<key>:<path>`, written in normal form,
    /// so adding, removing or reordering entries keeps every other key.
    #[test]
    fn list_keys_do_not_depend_on_order() {
        assert_eq!(
            keys("{save: [a, b//c/./, d]}"),
            [
                ("save:a".into(), "/s/a".into()),
                ("save:b/c".into(), "/s/b/c".into()),
                ("save:d".into(), "/s/d".into()),
            ]
        );
        let before = keys("{states: [main, b, c]}");
        let after = keys("{states: [c, x, b, main]}");
        assert!(before.iter().all(|key| after.contains(key)));
        assert_eq!(
            keys("{states: main}"),
            [("states".into(), "/s/main".into())]
        );
    }

    /// The YAML a person writes comes back the same when discovery writes
    /// the library again.
    #[test]
    fn paths_keep_their_written_shape() {
        let yaml = "save: memcard\nstates:\n- a\n- b\ncwd: data\n";
        let paths: ReleasePaths = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(serde_yaml::to_string(&paths).unwrap(), yaml);
    }
}
