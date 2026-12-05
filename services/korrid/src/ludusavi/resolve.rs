//! The manifest's placeholders on a Korri device.
//!
//! The layout is the person's Steam engine folder (ADR 0083,
//! `steam_engine::folder`): `<account root>/steam-engine/steam` is the Steam
//! root and `<account root>/steam-engine/home` is HOME for the game. A
//! Windows game runs under Proton in
//! `<Steam root>/steamapps/compatdata/<app id>/pfx`, whose Windows user is
//! `steamuser` (the layout recorded on aka in
//! `docs/briefs/2026-12-04-settings-map-pilot.md`).
//!
//! What korrid does not know, it does not guess: each such placeholder is
//! returned with its reason.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    index::{Found, Rule},
    LudusaviEntry, LudusaviLocation, LudusaviLocationKind, LudusaviResolution, LudusaviUnresolved,
};

/// An OS in the manifest's own words. `windows` here means the game under
/// Proton.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Os {
    Windows,
    Linux,
}

impl Os {
    fn word(self) -> &'static str {
        match self {
            Os::Windows => "windows",
            Os::Linux => "linux",
        }
    }
}

/// A Steam game in one person's Steam engine folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamGame {
    steam_root: PathBuf,
    home: PathBuf,
    app_id: u32,
}

impl SteamGame {
    pub fn in_account(account_root: &Path, app_id: u32) -> Self {
        let folder = crate::steam_engine::folder::EngineFolder::for_account(account_root);
        Self {
            steam_root: folder.root().join("steam"),
            home: folder.home(),
            app_id,
        }
    }

    /// The game's Proton prefix.
    fn prefix(&self) -> PathBuf {
        self.steam_root
            .join("steamapps/compatdata")
            .join(self.app_id.to_string())
            .join("pfx")
    }

    /// `C:\users\steamuser` in the prefix.
    fn windows_home(&self) -> PathBuf {
        self.prefix().join("drive_c/users/steamuser")
    }
}

/// The store whose `when` constraints apply to this game.
const STEAM: &str = "steam";

pub(super) fn entry(found: Found, steam: Option<&SteamGame>) -> LudusaviEntry {
    let Found {
        title,
        entry,
        matched_by,
    } = found;
    let game_folder = match entry.install_dir.len() {
        0 => Ok(title.clone()),
        1 => Ok(entry.install_dir.keys().next().cloned().unwrap_or_default()),
        _ => Err(()),
    };
    let context = Context {
        steam,
        game_folder: game_folder.as_deref().ok(),
    };
    let mut locations: Vec<LudusaviLocation> = entry
        .files
        .into_iter()
        .map(|(path, rule)| {
            let rule = rule.unwrap_or_default();
            let when = rule.when.clone().unwrap_or_default();
            let resolved = oses(&when)
                .into_iter()
                .map(|os| context.file(&path, os, applies(&when, os, steam)))
                .collect();
            location(LudusaviLocationKind::File, path, rule, when, resolved)
        })
        .collect();
    locations.extend(entry.registry.into_iter().map(|(key, rule)| {
        let rule = rule.unwrap_or_default();
        let when = rule.when.clone().unwrap_or_default();
        let resolved = vec![context.registry(&key, applies(&when, Os::Windows, steam))];
        location(LudusaviLocationKind::Registry, key, rule, when, resolved)
    }));
    LudusaviEntry {
        title,
        matched_by,
        cloud: entry.cloud,
        locations,
    }
}

fn location(
    kind: LudusaviLocationKind,
    entry: String,
    rule: Rule,
    when: Vec<super::LudusaviConstraint>,
    resolved: Vec<LudusaviResolution>,
) -> LudusaviLocation {
    LudusaviLocation {
        kind,
        entry,
        tags: rule.tags.unwrap_or_default(),
        when,
        resolved,
    }
}

/// The OSes a file location is resolved for: those its `when` names, or
/// both when it names none. A location only for macOS has none here.
fn oses(when: &[super::LudusaviConstraint]) -> Vec<Os> {
    if when.iter().any(|c| c.os.is_none()) || when.is_empty() {
        return vec![Os::Windows, Os::Linux];
    }
    [Os::Windows, Os::Linux]
        .into_iter()
        .filter(|os| when.iter().any(|c| c.os.as_deref() == Some(os.word())))
        .collect()
}

/// A location applies when it has no constraint, or one constraint names
/// no other OS and no other store than this game's. A game with no Steam
/// identity has no known store, so a store constraint never applies to it.
fn applies(when: &[super::LudusaviConstraint], os: Os, steam: Option<&SteamGame>) -> bool {
    let store = steam.map(|_| STEAM);
    when.is_empty()
        || when.iter().any(|c| {
            c.os.as_deref().is_none_or(|o| o == os.word())
                && c.store.as_deref().is_none_or(|s| Some(s) == store)
        })
}

struct Context<'a> {
    steam: Option<&'a SteamGame>,
    game_folder: Option<&'a str>,
}

type Value = Result<String, String>;

impl Context<'_> {
    fn file(&self, pattern: &str, os: Os, applies: bool) -> LudusaviResolution {
        let mut path = String::new();
        let mut unresolved = Vec::new();
        let mut rest = pattern;
        while let Some(open) = rest.find('<') {
            let Some(length) = rest[open..].find('>') else {
                break;
            };
            let name = &rest[open + 1..open + length];
            path.push_str(&rest[..open]);
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
                // Not a placeholder: a literal `<` in a glob or a name.
                path.push('<');
                rest = &rest[open + 1..];
                continue;
            }
            match self.placeholder(name, os) {
                Ok(value) => path.push_str(&value),
                Err(reason) => {
                    path.push_str(&rest[open..=open + length]);
                    unresolved.push(LudusaviUnresolved {
                        placeholder: format!("<{name}>"),
                        reason,
                    });
                }
            }
            rest = &rest[open + length + 1..];
        }
        path.push_str(rest);
        if unresolved.is_empty() {
            LudusaviResolution::Path { os, applies, path }
        } else {
            unresolved.dedup();
            LudusaviResolution::Unresolved {
                os,
                applies,
                path,
                placeholders: unresolved,
            }
        }
    }

    fn placeholder(&self, name: &str, os: Os) -> Value {
        let text = |path: PathBuf| Ok(path.display().to_string());
        let steam = || {
            self.steam.ok_or_else(|| {
                "the game has no Steam identity, and korrid knows no other store's folders"
                    .to_owned()
            })
        };
        let windows = || match os {
            Os::Windows => steam(),
            Os::Linux => Err("a Windows folder; this is the native Linux resolution".to_owned()),
        };
        let linux = || match os {
            Os::Linux => steam(),
            Os::Windows => Err("a Linux folder; this is the Proton resolution".to_owned()),
        };
        let game = || {
            self.game_folder.map(str::to_owned).ok_or_else(|| {
                "the manifest names several installDir folders for the game".to_owned()
            })
        };
        match name {
            "root" => text(steam()?.steam_root.clone()),
            "game" => {
                steam()?;
                game()
            }
            "base" => text(steam()?.steam_root.join("steamapps/common").join(game()?)),
            "home" => match os {
                Os::Windows => text(steam()?.windows_home()),
                Os::Linux => text(steam()?.home.clone()),
            },
            "storeGameId" => Ok(steam()?.app_id.to_string()),
            "storeUserId" => {
                steam()?;
                Err("korrid does not know the person's Steam account id: it never reads the Steam engine's sign-in stores".into())
            }
            "osUserName" => match os {
                Os::Windows => {
                    steam()?;
                    Ok("steamuser".into())
                }
                Os::Linux => Err("korrid does not know the user name the game runs as".into()),
            },
            "winAppData" => text(windows()?.windows_home().join("AppData/Roaming")),
            "winLocalAppData" => text(windows()?.windows_home().join("AppData/Local")),
            "winLocalAppDataLow" => text(windows()?.windows_home().join("AppData/LocalLow")),
            "winDocuments" => text(windows()?.windows_home().join("Documents")),
            "winPublic" => text(windows()?.prefix().join("drive_c/users/Public")),
            "winProgramData" => text(windows()?.prefix().join("drive_c/ProgramData")),
            "winDir" => text(windows()?.prefix().join("drive_c/windows")),
            "xdgData" | "xdgConfig" => {
                linux()?;
                Err("korrid does not know whether the game's environment sets XDG_DATA_HOME or XDG_CONFIG_HOME".into())
            }
            _ => Err("the manifest's README does not define this placeholder".into()),
        }
    }

    /// A key under `HKEY_CURRENT_USER` lives in the prefix's `user.reg`, one
    /// under `HKEY_LOCAL_MACHINE` in its `system.reg`, each as a section
    /// named by the rest of the key.
    fn registry(&self, key: &str, applies: bool) -> LudusaviResolution {
        let unresolved = |placeholder: &str, reason: &str| LudusaviResolution::Unresolved {
            os: Os::Windows,
            applies,
            path: key.to_owned(),
            placeholders: vec![LudusaviUnresolved {
                placeholder: placeholder.into(),
                reason: reason.into(),
            }],
        };
        let Some(steam) = self.steam else {
            return unresolved(
                key,
                "the game has no Steam identity, so korrid knows no Proton prefix for it",
            );
        };
        let (hive, rest) = key.split_once('/').unwrap_or((key, ""));
        let file = match hive.to_ascii_uppercase().as_str() {
            "HKEY_CURRENT_USER" => "user.reg",
            "HKEY_LOCAL_MACHINE" => "system.reg",
            _ => {
                return unresolved(
                    hive,
                    "korrid reads only HKEY_CURRENT_USER and HKEY_LOCAL_MACHINE",
                )
            }
        };
        LudusaviResolution::Registry {
            os: Os::Windows,
            applies,
            file: steam.prefix().join(file).display().to_string(),
            key: rest.replace('/', "\\"),
        }
    }
}
