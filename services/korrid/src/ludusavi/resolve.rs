//! The manifest's placeholders on a Korri device.
//!
//! Paths resolve only in the game's Steam install that discovery found
//! ([`super::install`]): `<root>` is the Steam root that holds its
//! appmanifest, `<game>` the appmanifest's `installdir`, and `<base>`
//! `<root>/steamapps/common/<game>`. A Windows game runs under Proton in
//! `<root>/steamapps/compatdata/<app id>/pfx`, whose Windows user is
//! `steamuser` (the layout recorded on aka in
//! `docs/briefs/2026-12-04-settings-map-pilot.md`).
//!
//! A game with no confirmed install resolves nothing, not even a literal
//! path: each location is returned as the manifest writes it, unresolved,
//! with the reason. What korrid does not know, it does not guess: each
//! such placeholder is returned with its reason.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    index::{Found, Rule},
    install::SteamInstall,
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

/// A Steam game: its app id, which matched the manifest's entry, and its
/// install on this device, or why korrid knows none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamGame {
    pub(super) app_id: u32,
    pub(super) install: Result<SteamInstall, String>,
}

impl SteamInstall {
    /// The game's Proton prefix.
    fn prefix(&self, app_id: u32) -> PathBuf {
        self.steam_root
            .join("steamapps/compatdata")
            .join(app_id.to_string())
            .join("pfx")
    }

    /// `C:\users\steamuser` in the prefix.
    fn windows_home(&self, app_id: u32) -> PathBuf {
        self.prefix(app_id).join("drive_c/users/steamuser")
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
    let context = Context {
        steam,
        install: confirmed(steam),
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

/// The game's confirmed install and its app id, or why it has none here.
fn confirmed(steam: Option<&SteamGame>) -> Result<(&SteamInstall, u32), String> {
    let steam = steam.ok_or_else(|| NO_STEAM_IDENTITY.to_owned())?;
    let install = steam.install.as_ref().map_err(Clone::clone)?;
    Ok((install, steam.app_id))
}

const NO_STEAM_IDENTITY: &str =
    "the game has no Steam identity, and korrid knows no other store's folders";

struct Context<'a> {
    steam: Option<&'a SteamGame>,
    /// Without a confirmed install, every location stays unresolved.
    install: Result<(&'a SteamInstall, u32), String>,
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
            let value = match &self.install {
                Err(reason) => Err(reason.clone()),
                Ok(_) => self.placeholder(name, os),
            };
            match value {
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
        if let (Err(reason), true) = (&self.install, unresolved.is_empty()) {
            // A literal path: the whole path is what korrid cannot place.
            unresolved.push(LudusaviUnresolved {
                placeholder: pattern.to_owned(),
                reason: reason.clone(),
            });
        }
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
        let steam = || self.steam.ok_or_else(|| NO_STEAM_IDENTITY.to_owned());
        let install = || self.install.clone();
        let windows = || match os {
            Os::Windows => install(),
            Os::Linux => Err("a Windows folder; this is the native Linux resolution".to_owned()),
        };
        let linux = || match os {
            Os::Linux => steam(),
            Os::Windows => Err("a Linux folder; this is the Proton resolution".to_owned()),
        };
        match name {
            "root" => text(install()?.0.steam_root.clone()),
            "game" => Ok(install()?.0.install_dir.clone()),
            "base" => {
                let (install, _) = install()?;
                text(
                    install
                        .steam_root
                        .join("steamapps/common")
                        .join(&install.install_dir),
                )
            }
            "home" => match os {
                Os::Windows => {
                    let (install, app_id) = install()?;
                    text(install.windows_home(app_id))
                }
                Os::Linux => text(install()?.0.home.clone()?),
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
            "winAppData" | "winLocalAppData" | "winLocalAppDataLow" | "winDocuments" => {
                let (install, app_id) = windows()?;
                let folder = match name {
                    "winAppData" => "AppData/Roaming",
                    "winLocalAppData" => "AppData/Local",
                    "winLocalAppDataLow" => "AppData/LocalLow",
                    _ => "Documents",
                };
                text(install.windows_home(app_id).join(folder))
            }
            "winPublic" | "winProgramData" | "winDir" => {
                let (install, app_id) = windows()?;
                let folder = match name {
                    "winPublic" => "drive_c/users/Public",
                    "winProgramData" => "drive_c/ProgramData",
                    _ => "drive_c/windows",
                };
                text(install.prefix(app_id).join(folder))
            }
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
        let (install, app_id) = match &self.install {
            Ok(install) => *install,
            Err(reason) => return unresolved(key, reason),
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
            file: install.prefix(app_id).join(file).display().to_string(),
            key: rest.replace('/', "\\"),
        }
    }
}
