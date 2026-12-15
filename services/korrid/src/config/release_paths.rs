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
//! | `{content-dir}` | the folder that holds the game's file; `cwd` only |
//! | `{game-dir}`    | the game's own folder in its storage; `cwd` only |
//!
//! `{content-dir}` and `{game-dir}` name the game's own files, which never
//! sync and are not Korri's to write, so only `cwd` may start with them. A
//! path below them takes no `..`, as everywhere.
//!
//! `{game-dir}` (owner, 2026-12-09) is the first folder below the storage
//! root (device.yaml `storage:`) on the path to the game file: the storage
//! of a ROM source and the account's storage alike. A game file directly in
//! its storage root has no such folder: the root may hold one game or many,
//! so korrid refuses rather than guess (`Layout::game_dir`).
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
//! No path may be inside `{saves}/.layer` or `{saves}/.layer-work`, the
//! sandbox's layer (ADR 0015, `saves/layer.rs`).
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
//!
//! The same tokens, `{content}` and the display size also stand in the
//! release program's place `args` and `env` (`expand_value`).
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
pub const DEFAULT_SAVE: &str = "{saves}/save";
const DEFAULT_CACHE: &str = "{cache}";
const DEFAULT_CWD: &str = "{program-dir}";

/// A base folder token that starts a `paths` value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Base {
    Saves,
    Cache,
    Account,
    ProgramDir,
    /// The folder that holds the game's file.
    ContentDir,
    /// The game's own folder: the first folder below its storage root.
    GameDir,
}

const TOKENS: [(&str, Base); 6] = [
    ("saves", Base::Saves),
    ("cache", Base::Cache),
    ("account", Base::Account),
    ("program-dir", Base::ProgramDir),
    ("content-dir", Base::ContentDir),
    ("game-dir", Base::GameDir),
];

/// The game's file on this device, as a launch finds it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameFile {
    pub path: PathBuf,
    /// The root of the storage that holds the file (device.yaml `storage:`,
    /// or korrid's own `roms`); `None` for a file korrid keeps itself (an
    /// artifact, a package or a download).
    pub storage_root: Option<PathBuf>,
}

/// The folder, under the account's `saves` and `caches`, that holds the
/// folders of a game's later release programs (`Layout::for_release`).
const RELEASES_FOLDER: &str = ".releases";

/// Whose folders a release program uses.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReleaseScope {
    /// The game's own folders. Its saves keep the game's save history.
    Game,
    /// Folders of this catalog release only. They stay on this device: no
    /// save history reads or writes them.
    Release(String),
}

/// The release that owns the game's own folders: the first release, in
/// catalog order, that names a program (ADR 0100, 2026-12-15 amendment).
fn root_owner(game: &super::library::LibraryItemPayload) -> Option<&str> {
    game.releases
        .iter()
        .find(|release| release.program.is_some())
        .map(|release| release.id.0.as_str())
}

/// The folder of `base` (`saves`, `caches`) that a later release program
/// of `game_id` uses.
fn release_folder(account: &Path, base: &str, game_id: &str, release_id: &str) -> PathBuf {
    account
        .join(base)
        .join(RELEASES_FOLDER)
        .join(path_segment(game_id))
        .join(path_segment(release_id))
}

impl ReleaseScope {
    /// The scope of the catalog release `release_id` of `game`: the first
    /// release that names a program is the game's.
    pub fn of(game: &super::library::LibraryItemPayload, release_id: &str) -> Self {
        if root_owner(game).is_none_or(|owner| owner == release_id) {
            Self::Game
        } else {
            Self::Release(release_id.to_owned())
        }
    }

    /// As `of`, for a launch for the account at `account`. A release
    /// program that has folders of its own was launched as a later one: if
    /// it now comes first, the release order changed, and the game's saves
    /// would move to it. korrid refuses every release program of the game
    /// until the order is restored.
    pub fn for_launch(
        game: &super::library::LibraryItemPayload,
        game_id: &str,
        release_id: &str,
        account: &Path,
    ) -> Result<Self, String> {
        if let Some(owner) = root_owner(game) {
            let own = release_folder(account, "saves", game_id, owner);
            if own.exists() {
                return Err(format!(
                    "release {owner} comes first among {game_id}'s release programs, but it has saves of its own in {}. The game's saves belong to the release program that came first: restore the release order in catalog/library.yaml",
                    own.display()
                ));
            }
        }
        Ok(Self::of(game, release_id))
    }
}

/// One path segment for an id: encoded, and never `.` or `..`.
fn path_segment(id: &str) -> String {
    let encoded = crate::uri_component::encode(id);
    if encoded.bytes().all(|byte| byte == b'.') {
        encoded.replace('.', "%2E")
    } else {
        encoded
    }
}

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
    /// The game's file; `None` for a launch from a provider reference or a
    /// game with no file on this device.
    pub content: Option<GameFile>,
}

impl Layout {
    pub fn new(account: &Path, game: &str, program: &Path, content: Option<GameFile>) -> Self {
        let game = crate::uri_component::encode(game);
        Self {
            account: account.to_owned(),
            saves: account.join("saves").join(&game),
            cache: account.join("caches").join(&game),
            program_dir: program.parent().unwrap_or(Path::new("/")).to_owned(),
            content,
        }
    }

    /// The folders of one catalog release's program. The game's first
    /// release that names a program keeps the game's own folders; every
    /// later one gets folders of its own, so two programs for one game never
    /// share saves, settings, a sandbox layer or a cache (owner, 2026-12-15).
    pub fn for_release(
        account: &Path,
        game_id: &str,
        scope: &ReleaseScope,
        program: &Path,
        content: Option<GameFile>,
    ) -> Self {
        let layout = Self::new(account, game_id, program, content);
        match scope {
            ReleaseScope::Game => layout,
            ReleaseScope::Release(release_id) => Self {
                saves: release_folder(account, "saves", game_id, release_id),
                cache: release_folder(account, "caches", game_id, release_id),
                ..layout
            },
        }
    }

    /// The layout korrid checks at load, where no account, device or game
    /// file is known.
    fn at_load(game: &str, program: &Path) -> Self {
        let content = GameFile {
            path: PathBuf::from("/storage/game/file"),
            storage_root: Some(PathBuf::from("/storage")),
        };
        Self::new(Path::new("/account"), game, program, Some(content))
    }

    /// The game's file, or why a value that names `token` has none.
    fn file(&self, token: &str) -> Result<&GameFile, String> {
        self.content
            .as_ref()
            .ok_or_else(|| format!("names {{{token}}}, but this launch has no game file"))
    }

    /// `{game-dir}` (owner, 2026-12-09): the first folder below the storage
    /// root on the path to the game file. A file directly in its storage
    /// root is refused: the root may hold one game or many.
    pub fn game_dir(&self) -> Result<PathBuf, String> {
        let file = self.file("game-dir")?;
        let Some(root) = &file.storage_root else {
            return Err(format!(
                "names {{game-dir}}, but the game file `{}` is not in a storage folder, so it has no game folder",
                file.path.display()
            ));
        };
        let mut parts = file
            .path
            .strip_prefix(root)
            .unwrap_or(Path::new(""))
            .components();
        match (parts.next(), parts.next()) {
            (Some(Component::Normal(folder)), Some(_)) => Ok(root.join(folder)),
            _ => Err(format!(
                "names {{game-dir}}, but the game file `{}` is directly in its storage folder `{}`, which may hold one game or many; korrid does not guess the game's folder: use {{content-dir}}, or put the game in its own folder there",
                file.path.display(),
                root.display()
            )),
        }
    }

    /// The folder `base` names, or why there is none.
    fn base(&self, base: Base) -> Result<PathBuf, String> {
        Ok(match base {
            Base::Saves => self.saves.clone(),
            Base::Cache => self.cache.clone(),
            Base::Account => self.account.clone(),
            Base::ProgramDir => self.program_dir.clone(),
            Base::ContentDir => {
                let file = self.file("content-dir")?;
                file.path.parent().unwrap_or(Path::new("/")).to_owned()
            }
            Base::GameDir => self.game_dir()?,
        })
    }

    /// The folder `base` names, joined with `rest`, or why there is none.
    fn join(&self, base: Base, rest: &str) -> Result<PathBuf, String> {
        let folder = self.base(base)?;
        Ok(match rest {
            "" => folder,
            rest => folder.join(rest),
        })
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
                "starts with the unknown token {{{name}}}; use {{saves}}, {{cache}}, {{account}}, {{program-dir}} or, in cwd, {{content-dir}} or {{game-dir}}"
            ));
        };
        if matches!(base, Base::ContentDir | Base::GameDir) && key != "cwd" {
            return refuse(&format!(
                "starts with {{{name}}}, the game's own files, which never sync; only cwd may name it"
            ));
        }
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
                    Some(base) => layout
                        .join(base, &path)
                        .map_err(|why| format!("paths.{key} `{written}` {why}"))?,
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
    /// `{account}`. Absolute, `{program-dir}`, `{content-dir}` and
    /// `{game-dir}` paths wait for the launch.
    pub fn validate(&self, game: &str, program: &Path) -> Result<(), String> {
        let layout = Layout::at_load(game, program);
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
                location(entry, layout, |path| {
                    crate::saves::real_path(path)?
                        .strip_prefix(&real_saves)
                        .map(Path::to_owned)
                        .map_err(|_| format!("paths.{} left the save folder", entry.key))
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

impl ReleasePaths {
    /// The save locations a launch of `@korri:native` keys, without symlinks
    /// resolved: the release's own, or the runner's default `save` at
    /// `{saves}/save` when it names none (ADR 0100). ADR 0122 uses it to
    /// carry a game's saves into a newly accepted location.
    pub fn synced_locations(&self, layout: &Layout) -> Result<Vec<SaveLocation>, String> {
        self.entries(layout)?
            .iter()
            .filter(|entry| SYNCED.contains(&entry.key))
            .map(|entry| {
                location(entry, layout, |_| {
                    Err(format!("paths.{} is outside the save folder", entry.key))
                })
            })
            .collect()
    }
}

/// The save location of a synced `entry`: a single path keeps the bare
/// key, a list entry takes `<key>:<path under the save folder>`. `outside`
/// places a path that is not lexically under the save folder.
fn location(
    entry: &Entry,
    layout: &Layout,
    outside: impl Fn(&Path) -> Result<PathBuf, String>,
) -> Result<SaveLocation, String> {
    let key = if entry.list {
        let under = match entry.path.strip_prefix(&layout.saves) {
            Ok(under) => under.to_owned(),
            Err(_) => outside(&entry.path)?,
        };
        format!("{}:{}", entry.key, under.display())
    } else {
        entry.key.to_owned()
    };
    Ok(SaveLocation {
        key,
        kind: kind(entry.key),
        path: entry.path.display().to_string(),
    })
}

/// ADR 0122: a save location that save detection may propose and that a
/// release's `rejectedLocations` may hold: `{saves}/<path>`, outside the
/// sandbox's layer, without `.`, `..` or empty parts.
pub fn proposable(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("{saves}/") else {
        return false;
    };
    let first = rest.split('/').next().unwrap_or_default();
    first != crate::saves::layer::UPPER
        && first != crate::saves::layer::WORK
        && rest
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// ADR 0100: a token in a place `args` or `env` value of a launch through
/// `@korri:native/program`. The base folders and `{content}` are path tokens;
/// the display size is a number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Token {
    Base(Base),
    Content,
    DisplayWidth,
    DisplayHeight,
}

const VALUE_TOKENS: &str = "{saves}, {cache}, {account}, {program-dir}, {content-dir}, {game-dir}, {content}, {display-width} or {display-height}";

fn value_token(name: &str) -> Option<Token> {
    match name {
        "content" => Some(Token::Content),
        "display-width" => Some(Token::DisplayWidth),
        "display-height" => Some(Token::DisplayHeight),
        _ => TOKENS
            .iter()
            .find(|(token, _)| *token == name)
            .map(|(_, base)| Token::Base(*base)),
    }
}

/// The facts a place value's tokens name for one launch.
pub struct Facts<'a> {
    /// The folders and the game's file.
    pub layout: &'a Layout,
    /// What `{display-width}` and `{display-height}` become.
    pub display: DisplayFact,
}

/// What a place value's display tokens become (issue #718).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayFact {
    /// A launch: the display width and height that plugins get as
    /// `display`, or `None` when korrid does not know them, which refuses a
    /// value that names them.
    Launch(Option<(u32, u32)>),
    /// A read that starts nothing (the route preflight, a save read): the
    /// tokens stay as written.
    Read,
}

/// One checked place value: its display tokens, and at most one path token
/// with the normal path after it.
struct Value<'a> {
    /// Each `{name}` as (start, end, token), in order.
    tokens: Vec<(usize, usize, Token)>,
    path: Option<(Token, String)>,
    text: &'a str,
}

/// Reads `value`, or says why korrid refuses it. A `{name}` whose name is
/// not a token is refused; other braces are text. A path token starts the
/// value or follows its first `=` (`--save={saves}/x`) and ends it: nothing
/// after it, or `/` and a path without `..`. `{content}` takes no path.
fn read_value<'a>(label: &str, value: &'a str) -> Result<Value<'a>, String> {
    let refuse = |why: String| Err(format!("{label} `{value}` {why}"));
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(open) = value[at..].find('{').map(|i| at + i) {
        let name_end = value[open + 1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .map_or(value.len(), |i| open + 1 + i);
        let name = &value[open + 1..name_end];
        at = open + 1;
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        if !value[name_end..].starts_with('}') {
            if value_token(name).is_some() {
                return refuse(format!("opens {{{name} without closing it"));
            }
            continue;
        }
        let Some(token) = value_token(name) else {
            return refuse(format!(
                "uses the unknown token {{{name}}}; use {VALUE_TOKENS}"
            ));
        };
        tokens.push((open, name_end + 1, token));
        at = name_end + 1;
    }
    let mut path = None;
    for (index, &(start, end, token)) in tokens.iter().enumerate() {
        if matches!(token, Token::DisplayWidth | Token::DisplayHeight) {
            continue;
        }
        let name = &value[start + 1..end - 1];
        if !(start == 0 || value[..start].find('=') == Some(start - 1)) || index + 1 < tokens.len()
        {
            return refuse(format!(
                "must start with {{{name}}} or have it right after its first `=`, with nothing but a path after it"
            ));
        }
        let rest = match (&value[end..], token) {
            ("", _) => String::new(),
            (_, Token::Content) => {
                return refuse("must end with {content}, the game's file".into())
            }
            (rest, _) => match rest.strip_prefix('/').and_then(normal) {
                Some(rest) => rest,
                None => {
                    return refuse(format!(
                        "must have `/` and a path without `..` after {{{name}}}"
                    ))
                }
            },
        };
        path = Some((token, rest));
    }
    Ok(Value {
        tokens,
        path,
        text: value,
    })
}

/// A path under the account's saves must be inside this game's save folder:
/// a value cannot hand the program another game's saves. `real` makes each
/// path real (lexical at load, through symlinks at launch).
fn check_value_path(
    label: &str,
    value: &str,
    path: &Path,
    layout: &Layout,
    real: impl Fn(&Path) -> Result<PathBuf, String>,
) -> Result<(), String> {
    let path = real(path)?;
    if path.starts_with(real(&layout.account.join("saves"))?)
        && !path.starts_with(real(&layout.saves)?)
    {
        return Err(format!(
            "{label} `{value}` must not name another game's saves"
        ));
    }
    Ok(())
}

/// The check at load of a place `args` or `env` value of a release program:
/// known tokens in their places, no `..`, and the save rule for paths under
/// `{saves}`, `{cache}` and `{account}`. `{program-dir}`, `{content-dir}`
/// and `{game-dir}` wait for the launch.
pub fn check_value(label: &str, value: &str, game: &str, program: &Path) -> Result<(), String> {
    let layout = Layout::at_load(game, program);
    match read_value(label, value)?.path {
        Some((Token::Base(base @ (Base::Saves | Base::Cache | Base::Account)), rest)) => {
            let path = layout.join(base, &rest)?;
            check_value_path(label, value, &path, &layout, |p| Ok(p.to_owned()))
        }
        _ => Ok(()),
    }
}

/// `value` with every token replaced for this launch. A path is checked on
/// this device, symlinks included.
pub fn expand_value(label: &str, value: &str, facts: &Facts) -> Result<String, String> {
    let read = read_value(label, value)?;
    let missing = |what: &str| Err(format!("{label} `{value}` {what}"));
    let mut out = String::new();
    let mut at = 0;
    for &(start, end, token) in &read.tokens {
        out.push_str(&read.text[at..start]);
        at = end;
        match token {
            Token::DisplayWidth | Token::DisplayHeight => {
                let (width, height) =
                    match facts.display {
                        DisplayFact::Launch(Some(size)) => size,
                        DisplayFact::Launch(None) => return missing(
                            "names the display size, which korrid does not know for this launch",
                        ),
                        DisplayFact::Read => {
                            out.push_str(&read.text[start..end]);
                            continue;
                        }
                    };
                let number = if token == Token::DisplayWidth {
                    width
                } else {
                    height
                };
                out.push_str(&number.to_string());
            }
            Token::Content => match &facts.layout.content {
                Some(content) => out.push_str(&content.path.display().to_string()),
                None => return missing("names {content}, but this launch has no game file"),
            },
            Token::Base(base) => {
                let Some((_, rest)) = &read.path else {
                    unreachable!("read_value keeps the path")
                };
                let path = match facts.layout.join(base, rest) {
                    Ok(path) => path,
                    Err(why) => return missing(&why),
                };
                check_value_path(label, value, &path, facts.layout, crate::saves::real_path)?;
                out.push_str(&path.display().to_string());
                at = read.text.len();
            }
        }
    }
    out.push_str(&read.text[at..]);
    Ok(out)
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
        // ADR 0015: the sandbox's layer and its work folders are Korri's.
        let layer = [crate::saves::layer::UPPER, crate::saves::layer::WORK]
            .iter()
            .any(|folder| path.starts_with(saves.join(folder)));
        let refusal =
            refusal.or(layer.then_some("must not be inside {saves}/.layer or {saves}/.layer-work"));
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
        Layout::new(
            Path::new("/a"),
            "g",
            Path::new("/p/run"),
            Some(file("/roms/game.nsp", Some("/"))),
        )
    }

    fn file(path: &str, storage_root: Option<&str>) -> GameFile {
        GameFile {
            path: path.into(),
            storage_root: storage_root.map(PathBuf::from),
        }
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

    fn facts(layout: &Layout) -> Facts<'_> {
        Facts {
            layout,
            display: DisplayFact::Launch(Some((1920, 1080))),
        }
    }

    /// A place value's tokens become the folders, the game file and the
    /// display size of the launch; other text and braces stay as written.
    #[test]
    fn place_values_expand_their_tokens() {
        let layout = layout();
        let expand = |value: &str| expand_value("args.append[0]", value, &facts(&layout)).unwrap();
        for (value, expanded) in [
            ("{saves}/save", "/a/saves/g/save"),
            ("{saves}", "/a/saves/g"),
            ("--cache={cache}/mesa", "--cache=/a/caches/g/mesa"),
            ("{account}/shared", "/a/shared"),
            ("{program-dir}/Data", "/p/Data"),
            ("{content}", "/roms/game.nsp"),
            ("--rom={content}", "--rom=/roms/game.nsp"),
            ("{content-dir}", "/roms"),
            ("--data={content-dir}/Data", "--data=/roms/Data"),
            ("{game-dir}", "/roms"),
            ("GAME={game-dir}/Data", "GAME=/roms/Data"),
            ("{display-width}x{display-height}", "1920x1080"),
            ("-w {display-width}", "-w 1920"),
            ("{\"a\":1} {1} { saves }", "{\"a\":1} {1} { saves }"),
            ("plain", "plain"),
        ] {
            assert_eq!(expand(value), expanded, "{value}");
        }
    }

    /// Unknown tokens, `..`, a path token in the middle of a value and paths
    /// into another game's saves are refused with the key and the reason.
    #[test]
    fn place_values_with_unknown_tokens_or_escapes_are_refused() {
        for (value, why) in [
            ("{save}/x", "unknown token {save}"),
            ("{contentPath}", "unknown token {contentPath}"),
            ("{saves/x", "opens {saves without closing it"),
            ("{saves}/../other", "without `..` after {saves}"),
            ("{saves}x", "after {saves}"),
            ("{content}/x", "must end with {content}"),
            ("{content-dir}/../up", "without `..` after {content-dir}"),
            ("{content-dir}x", "after {content-dir}"),
            ("x{content-dir}", "must start with {content-dir}"),
            ("{game-dir}/../up", "without `..` after {game-dir}"),
            ("{game-dir}x", "after {game-dir}"),
            ("-d {game-dir}", "must start with {game-dir}"),
            ("x{saves}", "must start with {saves}"),
            ("{saves}:{cache}", "must start with {saves}"),
            (
                "{account}/saves/other/s",
                "must not name another game's saves",
            ),
            ("{account}/saves", "must not name another game's saves"),
        ] {
            let message = check_value("env.SAVE_DIR", value, "g", Path::new("/p/run")).unwrap_err();
            assert!(
                message.starts_with(&format!("env.SAVE_DIR `{value}` ")),
                "{message}"
            );
            assert!(message.contains(why), "{value}: {message}");
        }
        let layout = Layout {
            content: None,
            ..layout()
        };
        let no_facts = Facts {
            layout: &layout,
            display: DisplayFact::Launch(None),
        };
        let refused = |value| expand_value("args.append[0]", value, &no_facts).unwrap_err();
        assert!(refused("{display-width}").contains("display size"));
        // Issue #718: a read starts nothing, so its display tokens stay as
        // written and its paths still expand.
        let read = Facts {
            layout: &layout,
            display: DisplayFact::Read,
        };
        assert_eq!(
            expand_value("env.SIZE", "-w {display-width} -h {display-height}", &read).unwrap(),
            "-w {display-width} -h {display-height}"
        );
        assert_eq!(
            expand_value("env.SAVE", "{saves}/save", &read).unwrap(),
            "/a/saves/g/save"
        );
        assert!(refused("{content}").contains("no game file"));
        assert_eq!(
            refused("{content-dir}/Data"),
            "args.append[0] `{content-dir}/Data` names {content-dir}, but this launch has no game file"
        );
        assert_eq!(
            refused("--data={game-dir}/Data"),
            "args.append[0] `--data={game-dir}/Data` names {game-dir}, but this launch has no game file"
        );
    }

    /// The owner's `{game-dir}` (2026-12-09): the first folder below the
    /// storage root on the path to the game file, for the AYN Thor's real
    /// layouts (device.yaml `storage:` and `locations`, read 2026-12-09).
    #[test]
    fn the_game_folder_is_the_first_folder_below_the_storage_root() {
        let roms = "/var/lib/korri/roms";
        let account = "/var/lib/korri/users/a80d";
        let game_dir = |root: &str, under: &str| {
            let content = file(&format!("{root}/{under}"), Some(root));
            Layout::new(Path::new(account), "g", Path::new("/p/run"), Some(content))
                .game_dir()
                .map(|folder| folder.display().to_string())
        };
        let uncharted = format!("{roms}/ps4-uncharted");
        for (root, under, folder) in [
            // Uncharted 1, 2 and 3: one dump in the ps4 source.
            (uncharted.as_str(), "CUSA02343/eboot.bin", "CUSA02343"),
            (
                uncharted.as_str(),
                "CUSA02343/big2-ps4_Shipping.elf",
                "CUSA02343",
            ),
            (
                uncharted.as_str(),
                "CUSA02343/big3-ps4_Shipping.elf",
                "CUSA02343",
            ),
            // The account's storage holds each prepared game in its folder.
            (account, "tokyojungle/EBOOT.ELF", "tokyojungle"),
            (
                account,
                "cubic-heroes/data/disc/PS3_GAME/USRDIR/EBOOT.elf",
                "cubic-heroes",
            ),
            (
                account,
                "thps-flickit/Data/Levels/skware.psx",
                "thps-flickit",
            ),
            (account, "lasrecomp/extracted/exefs/main", "lasrecomp"),
            (
                account,
                "metroid-dread/Metroid Dread_data/exefs/main",
                "metroid-dread",
            ),
        ] {
            assert_eq!(
                game_dir(root, under).unwrap(),
                format!("{root}/{folder}"),
                "{under}"
            );
        }
        // ICO's disc image is directly in its source's root: the root may
        // hold one game or many, so korrid does not guess.
        assert_eq!(
            game_dir(&format!("{roms}/ps2-ico"), "Ico.iso").unwrap_err(),
            "names {game-dir}, but the game file `/var/lib/korri/roms/ps2-ico/Ico.iso` is directly in its storage folder `/var/lib/korri/roms/ps2-ico`, which may hold one game or many; korrid does not guess the game's folder: use {content-dir}, or put the game in its own folder there"
        );
        // A file korrid keeps itself (an artifact, a package, a download)
        // is in no storage folder.
        let kept = Layout::new(
            Path::new(account),
            "g",
            Path::new("/p/run"),
            Some(file("/var/lib/korri/cache/game.nsp", None)),
        );
        assert_eq!(
            kept.game_dir().unwrap_err(),
            "names {game-dir}, but the game file `/var/lib/korri/cache/game.nsp` is not in a storage folder, so it has no game folder"
        );
    }

    /// `{content-dir}`, the game file's folder, may start `cwd` and no other
    /// key: the game's own files never sync and are not Korri's to write.
    /// Without a game file a `cwd` that names it is refused.
    #[test]
    fn only_cwd_may_name_the_game_files_folder() {
        let cwd = |yaml: &str, layout: &Layout| {
            paths(yaml)
                .entries(layout)
                .map(|entries| entries.last().unwrap().path.display().to_string())
        };
        assert_eq!(cwd("{cwd: '{content-dir}'}", &layout()).unwrap(), "/roms");
        assert_eq!(
            cwd("{cwd: '{content-dir}/Data'}", &layout()).unwrap(),
            "/roms/Data"
        );
        paths("{cwd: '{content-dir}/Data'}")
            .validate("g", Path::new("/p/run"))
            .unwrap();
        for key in ["save", "states", "screenshots", "config", "logs", "cache"] {
            let message = paths(&format!("{{{key}: '{{content-dir}}/x'}}"))
                .validate("g", Path::new("/p/run"))
                .unwrap_err();
            assert_eq!(
                message,
                format!("paths.{key} `{{content-dir}}/x` starts with {{content-dir}}, the game's own files, which never sync; only cwd may name it")
            );
        }
        assert!(cwd("{cwd: '{content-dir}/../up'}", &layout())
            .unwrap_err()
            .contains("without `..` after {content-dir}"));
        let no_file = Layout {
            content: None,
            ..layout()
        };
        assert_eq!(
            cwd("{cwd: '{content-dir}'}", &no_file).unwrap_err(),
            "paths.cwd `{content-dir}` names {content-dir}, but this launch has no game file"
        );

        // `{game-dir}` follows the same rules.
        assert_eq!(
            cwd("{cwd: '{game-dir}/Data'}", &layout()).unwrap(),
            "/roms/Data"
        );
        paths("{cwd: '{game-dir}'}")
            .validate("g", Path::new("/p/run"))
            .unwrap();
        for key in ["save", "states", "screenshots", "config", "logs", "cache"] {
            let message = paths(&format!("{{{key}: '{{game-dir}}/x'}}"))
                .validate("g", Path::new("/p/run"))
                .unwrap_err();
            assert_eq!(
                message,
                format!("paths.{key} `{{game-dir}}/x` starts with {{game-dir}}, the game's own files, which never sync; only cwd may name it")
            );
        }
        assert!(cwd("{cwd: '{game-dir}/../up'}", &layout())
            .unwrap_err()
            .contains("without `..` after {game-dir}"));
        assert_eq!(
            cwd("{cwd: '{game-dir}'}", &no_file).unwrap_err(),
            "paths.cwd `{game-dir}` names {game-dir}, but this launch has no game file"
        );
    }

    /// ADR 0015: the sandbox's layer and its work folders are Korri's.
    #[test]
    fn no_path_may_name_the_layer() {
        for yaml in [
            "{save: '{saves}/.layer'}",
            "{states: ['{saves}/.layer/x']}",
            "{logs: '{saves}/.layer-work'}",
        ] {
            let message = paths(yaml).validate("g", Path::new("/p/run")).unwrap_err();
            assert!(
                message.contains("must not be inside {saves}/.layer"),
                "{yaml}: {message}"
            );
        }
        paths("{save: '{saves}/.layers'}")
            .validate("g", Path::new("/p/run"))
            .unwrap();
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
