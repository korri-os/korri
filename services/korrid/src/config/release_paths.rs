//! ADR 0100 (owner, 2026-12-08): `paths` on a library release that names its
//! own `program`. A fixed set of keys, each with one meaning. A value names
//! its base folder: it starts with a base token, the recommended form, or is
//! an absolute path. korrid refuses a bare relative path, so no path has an
//! invisible base. The keys marked "list" also take a list of such paths.
//!
//! | token           | folder                                   |
//! |-----------------|------------------------------------------|
//! | `{saves}`       | the game's save folder, `<account>/saves/<game>` |
//! | `{cache}`       | the game's cache folder, `<account>/caches/<game>` |
//! | `{account}`     | the account folder                       |
//! | `{program-dir}` | the folder that holds `program`          |
//!
//! | key         | must resolve                      | list | Korri does                     |
//! |-------------|-----------------------------------|------|--------------------------------|
//! | save        | inside the game's save folder     | yes  | save location, kind save       |
//! | states      | inside the game's save folder     | yes  | save location, kind savestate  |
//! | screenshots | inside the game's save folder     | yes  | save location, kind screenshot |
//! | config      | inside the game's save folder     | yes  | save location, kind save       |
//! | cache       | inside the account, not the saves | no   | `XDG_CACHE_HOME`; never synced |
//! | logs        | not inside a synced folder        | yes  | writable; never synced         |
//! | cwd         | anywhere                          | no   | the working folder             |
//!
//! The rules hold for both forms. At load korrid checks what it can know
//! without a device: the form, the token, `..`, and the rules for paths under
//! `{saves}`, `{cache}` and `{account}`. At launch, and for
//! `korri library paths`, it checks every resolved path, symlinks included.
//!
//! A single path keeps the bare key as its save location key (`save`), so
//! existing history lines up. Every entry of a list takes `<key>:<path>`,
//! with the path relative to the game's save folder, so reordering a list
//! never moves history. Going from one path to a list changes the key.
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

/// Without a synced key, the runner gives the program one location, `save`,
/// at `{saves}/save` (ADR 0100). `logs` must stay apart from it too.
const DEFAULT_SAVE: &str = "{saves}/save";
const DEFAULT_CACHE: &str = "{cache}";
const DEFAULT_CWD: &str = "{program-dir}";

/// A base folder token that starts a `paths` value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Base {
    Saves,
    Cache,
    Account,
    ProgramDir,
}

const TOKENS: [(&str, Base); 4] = [
    ("saves", Base::Saves),
    ("cache", Base::Cache),
    ("account", Base::Account),
    ("program-dir", Base::ProgramDir),
];

/// The base folders of one game for one account on this device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layout {
    pub account: PathBuf,
    /// The game's save folder (`saveRoot`).
    pub saves: PathBuf,
    /// The game's cache folder: per game, beside its saves, writable by the
    /// game user and never a save location.
    pub cache: PathBuf,
    pub program_dir: PathBuf,
}

impl Layout {
    pub fn new(account: &Path, game: &str, program: &Path) -> Self {
        let game = crate::host::play_log::encode_uri_component(game);
        Self {
            account: account.to_owned(),
            saves: account.join("saves").join(&game),
            cache: account.join("caches").join(&game),
            program_dir: program.parent().unwrap_or(Path::new("/")).to_owned(),
        }
    }

    fn base(&self, base: Base) -> &Path {
        match base {
            Base::Saves => &self.saves,
            Base::Cache => &self.cache,
            Base::Account => &self.account,
            Base::ProgramDir => &self.program_dir,
        }
    }
}

/// One written path and the folder it names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    /// The `paths` key.
    pub key: &'static str,
    /// The value as written, or korrid's default for an absent key.
    pub written: String,
    /// True when the key is absent and korrid uses its default.
    pub default: bool,
    /// The base token; `None` for an absolute path.
    pub base: Option<Base>,
    /// The resolved path, before symlinks.
    pub path: PathBuf,
    /// True when the key holds a list.
    list: bool,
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

/// The base and the path under it that `value` names, or why korrid refuses
/// it.
fn parse(key: &str, value: &str) -> Result<(Option<Base>, String), String> {
    let refuse = |why: &str| Err(format!("paths.{key} `{value}` {why}"));
    if value.contains('\0') {
        return refuse("has a NUL");
    }
    if let Some(token) = value.strip_prefix('{') {
        let Some((name, rest)) = token.split_once('}') else {
            return refuse("opens a token without closing it");
        };
        if name == "content" {
            return refuse("starts with {content}, the game's file; a path names a folder");
        }
        let Some((_, base)) = TOKENS.iter().find(|(token, _)| *token == name) else {
            return refuse(&format!(
                "starts with the unknown token {{{name}}}; use {{saves}}, {{cache}}, {{account}} or {{program-dir}}"
            ));
        };
        return match rest {
            "" => Ok((Some(*base), String::new())),
            _ => match rest.strip_prefix('/').and_then(normal) {
                Some(path) => Ok((Some(*base), path)),
                None => refuse(&format!(
                    "must have `/` and a path without `..` after {{{name}}}"
                )),
            },
        };
    }
    if !value.starts_with('/') {
        return refuse(
            "has no base folder; start it with a token such as {saves} or write an absolute path",
        );
    }
    match normal(value.trim_start_matches('/')) {
        Some(path) => Ok((None, format!("/{path}"))),
        None if value.trim_start_matches('/').is_empty() => refuse("names the root folder"),
        None => refuse("must not have `..`"),
    }
}

impl OneOrList {
    fn paths(&self) -> &[String] {
        match self {
            Self::One(path) => std::slice::from_ref(path),
            Self::List(paths) => paths,
        }
    }
}

const SYNCED: [&str; 4] = ["save", "states", "screenshots", "config"];

fn kind(key: &str) -> SaveKind {
    match key {
        "states" => SaveKind::Savestate,
        "screenshots" => SaveKind::Screenshot,
        _ => SaveKind::Save,
    }
}

impl ReleasePaths {
    fn written(&self) -> [(&'static str, Option<&OneOrList>); 5] {
        [
            ("save", self.save.as_ref()),
            ("states", self.states.as_ref()),
            ("screenshots", self.screenshots.as_ref()),
            ("config", self.config.as_ref()),
            ("logs", self.logs.as_ref()),
        ]
    }

    /// Every path, with korrid's defaults for absent `save`, `cache` and
    /// `cwd`, resolved lexically against `layout`. Refuses a bare relative
    /// path, an unknown token, `..` and an empty list.
    pub fn entries(&self, layout: &Layout) -> Result<Vec<Entry>, String> {
        let mut values: Vec<(&'static str, &str, bool, bool)> = Vec::new();
        for (key, value) in self.written() {
            let Some(value) = value else { continue };
            if value.paths().is_empty() {
                return Err(format!("paths.{key} names no path"));
            }
            let list = matches!(value, OneOrList::List(_));
            values.extend(
                value
                    .paths()
                    .iter()
                    .map(|path| (key, path.as_str(), false, list)),
            );
        }
        if SYNCED
            .iter()
            .all(|key| values.iter().all(|value| value.0 != *key))
        {
            values.insert(0, ("save", DEFAULT_SAVE, true, false));
        }
        values.push(match &self.cache {
            Some(cache) => ("cache", cache.as_str(), false, false),
            None => ("cache", DEFAULT_CACHE, true, false),
        });
        values.push(match &self.cwd {
            Some(cwd) => ("cwd", cwd.as_str(), false, false),
            None => ("cwd", DEFAULT_CWD, true, false),
        });
        values
            .into_iter()
            .map(|(key, written, default, list)| {
                let (base, path) = parse(key, written)?;
                let path = match base {
                    Some(base) if path.is_empty() => layout.base(base).to_owned(),
                    Some(base) => layout.base(base).join(path),
                    None => PathBuf::from(path),
                };
                Ok(Entry {
                    key,
                    written: written.to_owned(),
                    default,
                    base,
                    path,
                    list,
                })
            })
            .collect()
    }

    /// The check at load, where no account or device is known: the form of
    /// every path, and the rules for paths under `{saves}`, `{cache}` and
    /// `{account}`. Absolute and `{program-dir}` paths wait for the launch.
    pub fn validate(&self, game: &str, program: &Path) -> Result<(), String> {
        let layout = Layout::new(Path::new("/account"), game, program);
        let entries = self.entries(&layout)?;
        let known: Vec<&Entry> = entries
            .iter()
            .filter(|entry| matches!(entry.base, Some(Base::Saves | Base::Cache | Base::Account)))
            .collect();
        check(&known, &layout, |path| Ok(path.to_owned()))
    }

    /// The save locations and folders of one launch, every path checked on
    /// this device, symlinks included.
    pub fn resolve(&self, layout: &Layout) -> Result<(Vec<SaveLocation>, ProgramPaths), String> {
        let entries = self.entries(layout)?;
        check(&entries.iter().collect::<Vec<_>>(), layout, |path| {
            crate::saves::real_path(path)
        })?;
        let text = |path: &Path| path.display().to_string();
        let real_saves = crate::saves::real_path(&layout.saves)?;
        let save_locations = entries
            .iter()
            // The default `save` is the runner's to declare (ADR 0100).
            .filter(|entry| SYNCED.contains(&entry.key) && !entry.default)
            .map(|entry| {
                let key = if entry.list {
                    let under = match entry.path.strip_prefix(&layout.saves) {
                        Ok(under) => under.to_owned(),
                        Err(_) => crate::saves::real_path(&entry.path)?
                            .strip_prefix(&real_saves)
                            .map_err(|_| format!("paths.{} left the save folder", entry.key))?
                            .to_owned(),
                    };
                    format!("{}:{}", entry.key, under.display())
                } else {
                    entry.key.to_owned()
                };
                Ok(SaveLocation {
                    key,
                    kind: kind(entry.key),
                    path: text(&entry.path),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let one = |key: &str| {
            entries
                .iter()
                .find(|entry| entry.key == key)
                .map(|entry| text(&entry.path))
                .unwrap_or_default()
        };
        let paths = ProgramPaths {
            cache: one("cache"),
            logs: entries
                .iter()
                .filter(|entry| entry.key == "logs")
                .map(|entry| text(&entry.path))
                .collect(),
            cwd: one("cwd"),
        };
        Ok((save_locations, paths))
    }
}

/// The containment rules on `entries`, each path and base made real by
/// `real`: synced keys inside the game's save folder and not the folder
/// itself; `cache` inside the account, not the account itself and not inside
/// any game's saves; `logs` not inside another game's saves; and no two
/// folders among the synced keys and `logs` the same or one inside the other.
fn check(
    entries: &[&Entry],
    layout: &Layout,
    real: impl Fn(&Path) -> Result<PathBuf, String>,
) -> Result<(), String> {
    let account = real(&layout.account)?;
    let saves = real(&layout.saves)?;
    let all_saves = real(&layout.account.join("saves"))?;
    let mut folders: Vec<(&Entry, PathBuf)> = Vec::new();
    for entry in entries {
        let path = real(&entry.path)?;
        let (key, written) = (entry.key, &entry.written);
        let inside = |base: &Path| path.starts_with(base) && path != base;
        let refusal = match key {
            "cache" if !inside(&account) || path.starts_with(&all_saves) => {
                Some("must be inside the account folder and not inside the saves")
            }
            "logs" if path.starts_with(&all_saves) && !path.starts_with(&saves) => {
                Some("must not be inside another game's saves")
            }
            _ if SYNCED.contains(&key) && !inside(&saves) => {
                Some("must be inside the game's save folder, {saves}/…")
            }
            _ => None,
        };
        if let Some(why) = refusal {
            return Err(format!("paths.{key} `{written}` {why}"));
        }
        if SYNCED.contains(&key) || key == "logs" {
            folders.push((entry, path));
        }
    }
    for (index, (entry, path)) in folders.iter().enumerate() {
        for (other, other_path) in &folders[index + 1..] {
            if path.starts_with(other_path) || other_path.starts_with(path) {
                return Err(format!(
                    "paths.{} `{}` and paths.{} `{}` must not be the same folder or one inside the other",
                    entry.key, entry.written, other.key, other.written
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        Layout::new(Path::new("/a"), "g", Path::new("/p/run"))
    }

    fn paths(yaml: &str) -> ReleasePaths {
        serde_yaml::from_str(yaml).unwrap()
    }

    fn keys(yaml: &str) -> Vec<(String, String)> {
        let paths = paths(yaml);
        paths.validate("g", Path::new("/p/run")).unwrap();
        paths
            .resolve(&layout())
            .unwrap()
            .0
            .into_iter()
            .map(|location| (location.key, location.path))
            .collect()
    }

    /// Every path of a list takes `<key>:<path>`, the path relative to the
    /// save folder in normal form, so adding, removing or reordering entries
    /// keeps every other key. An absolute path keys as its token form does.
    #[test]
    fn list_keys_do_not_depend_on_order_or_form() {
        assert_eq!(
            keys("{save: ['{saves}/a', '{saves}/b//c/./', /a/saves/g/d]}"),
            [
                ("save:a".into(), "/a/saves/g/a".into()),
                ("save:b/c".into(), "/a/saves/g/b/c".into()),
                ("save:d".into(), "/a/saves/g/d".into()),
            ]
        );
        let before = keys("{states: ['{saves}/main', '{saves}/b']}");
        let after = keys("{states: ['{saves}/x', '{saves}/b', '{saves}/main']}");
        assert!(before.iter().all(|key| after.contains(key)));
        assert_eq!(
            keys("{states: '{saves}/main'}"),
            [("states".into(), "/a/saves/g/main".into())]
        );
    }

    /// Each key shows its written form and the folder it names; absent
    /// `save`, `cache` and `cwd` show korrid's defaults.
    #[test]
    fn entries_show_the_written_form_and_the_resolved_folder() {
        let shown = |yaml: &str| {
            paths(yaml)
                .entries(&layout())
                .unwrap()
                .into_iter()
                .map(|e| (e.key, e.written, e.default, e.path.display().to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown("{}"),
            [
                (
                    "save",
                    "{saves}/save".into(),
                    true,
                    "/a/saves/g/save".into()
                ),
                ("cache", "{cache}".into(), true, "/a/caches/g".into()),
                ("cwd", "{program-dir}".into(), true, "/p".into()),
            ]
        );
        assert_eq!(
            shown("{states: '{saves}/s', logs: /var/log/g, cache: '{account}/c'}")[..2],
            [
                ("states", "{saves}/s".into(), false, "/a/saves/g/s".into()),
                ("logs", "/var/log/g".into(), false, "/var/log/g".into()),
            ]
        );
    }

    /// A bare relative path, an unknown token and `..` are refused in every
    /// key, with the key and the written value in the reason.
    #[test]
    fn a_path_without_a_base_or_with_an_unknown_token_is_refused() {
        for (yaml, why) in [
            ("{save: memcard}", "paths.save `memcard` has no base folder"),
            ("{cwd: bin}", "paths.cwd `bin` has no base folder"),
            ("{cache: '{tmp}/x'}", "unknown token {tmp}"),
            ("{logs: ['{contentPath}']}", "unknown token {contentPath}"),
            ("{save: '{saves}/a/../b'}", "after {saves}"),
            ("{cwd: /opt/../etc}", "must not have `..`"),
        ] {
            let message = paths(yaml).entries(&layout()).unwrap_err();
            assert!(message.contains(why), "{yaml}: {message}");
        }
    }

    /// The YAML a person writes comes back the same when discovery writes
    /// the library again.
    #[test]
    fn paths_keep_their_written_shape() {
        let yaml =
            "save: '{saves}/memcard'\nstates:\n- '{saves}/a'\n- /x/b\ncwd: '{program-dir}'\n";
        assert_eq!(serde_yaml::to_string(&paths(yaml)).unwrap(), yaml);
    }
}
