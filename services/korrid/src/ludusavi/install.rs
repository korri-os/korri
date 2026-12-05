//! A game's Steam install on this device, as discovery found it.
//!
//! Discovery publishes a Steam game when it finds its appmanifest in one of
//! the person's two Steam folders (`plugin_discovery::LOCATIONS`): the
//! client runner's `steam/` and the engine runner's `steam-engine/steam/`
//! (ADR 0083). It records only a provider-ref location, not which folder.
//! So korrid confirms an install here only when that location is in the
//! library and the game's appmanifest is in exactly one of the person's
//! two folders, installed (`StateFlags` 4, as the Steam plugin's discovery
//! requires) and naming its folder (`installdir`). Steam installs a game in
//! the same library as its appmanifest: `<Steam root>/steamapps/common/
//! <installdir>`, with its Proton prefix in `steamapps/compatdata/<id>`.
//!
//! The manifest's title and its `installDir` describe the game anywhere;
//! neither names this device's install, so neither is used.
use std::path::{Path, PathBuf};

use crate::config::{ConfigSnapshot, Location};

/// One confirmed install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SteamInstall {
    /// The Steam root whose `steamapps` holds the appmanifest.
    pub steam_root: PathBuf,
    /// HOME for the game, where korrid knows it.
    pub home: Result<PathBuf, String>,
    /// The appmanifest's `installdir`: one folder name.
    pub install_dir: String,
}

/// The install discovery found for the Steam release `identity`
/// (`<plugin>/<app id>`) in the person's folders under `account_root`, or
/// why korrid knows none.
pub(super) fn find(
    library: &ConfigSnapshot,
    account_root: &Path,
    identity: &str,
    plugin: &str,
    app_id: u32,
) -> Result<SteamInstall, String> {
    let reference = app_id.to_string();
    let discovered = library
        .locations
        .get(identity)
        .into_iter()
        .flatten()
        .any(|location| {
            matches!(location, Location::ProviderRef { provider, provider_ref }
                if provider.0 == plugin && provider_ref.0 == reference)
        });
    if !discovered {
        return Err("discovery has not found this game installed on this device".into());
    }
    let mut found = Vec::new();
    for glob in crate::plugin_discovery::LOCATIONS
        .iter()
        .filter(|(key, _)| *key == crate::plugin_discovery::INSTALLED_APPS_KEY)
        .map(|(_, glob)| *glob)
    {
        let Some(root) = glob.strip_suffix("/steamapps/appmanifest_*.acf") else {
            continue;
        };
        let text = crate::discovery::provider::read_app_manifest(account_root, glob, app_id)
            .map_err(|error| {
                format!("korrid cannot read the game's appmanifest in {root}: {error}")
            })?;
        if let Some(text) = text {
            found.push((root, text));
        }
    }
    let (root, text) = match found.as_slice() {
        [one] => one,
        [] => {
            return Err(
                "the game's appmanifest is not in this person's Steam folders".into(),
            )
        }
        _ => {
            return Err("the game is installed in both of this person's Steam folders, and korrid does not know which one it runs from".into())
        }
    };
    let install_dir = install_dir(text, app_id)?;
    let engine = root.starts_with(crate::steam_engine::folder::NAME);
    Ok(SteamInstall {
        steam_root: account_root.join(root),
        home: if engine {
            Ok(crate::steam_engine::folder::EngineFolder::for_account(account_root).home())
        } else {
            Err("korrid does not know which HOME the Steam client gives the game".into())
        },
        install_dir,
    })
}

/// The `installdir` of an installed appmanifest of `app_id`.
fn install_dir(text: &str, app_id: u32) -> Result<String, String> {
    let invalid = |why: &str| format!("the game's appmanifest {why}");
    let tokens = tokens(text).map_err(|error| invalid(&format!("is not valid: {error}")))?;
    let top = object(&mut tokens.iter(), false, 0)
        .map_err(|error| invalid(&format!("is not valid: {error}")))?;
    // A later key replaces an earlier one, as in the plugin's reading.
    let state = match top.iter().rev().find(|(key, _)| key == "AppState") {
        Some((_, Value::Object(state))) => state,
        _ => &top,
    };
    let text = |key: &str| {
        state.iter().rev().find_map(|(k, value)| match value {
            Value::Text(text) if k == key => Some(text.as_str()),
            _ => None,
        })
    };
    if text("appid").is_some_and(|id| id != app_id.to_string()) {
        return Err(invalid("names another app"));
    }
    if text("StateFlags") != Some("4") {
        return Err(invalid("does not say the game is fully installed"));
    }
    match text("installdir") {
        Some(dir) if !dir.is_empty() && dir != "." && dir != ".." && !dir.contains(['/', '\0']) => {
            Ok(dir.to_owned())
        }
        Some(_) => Err(invalid(
            "names an install folder that is not one folder name",
        )),
        None => Err(invalid("names no install folder")),
    }
}

enum Value {
    Text(String),
    Object(Vec<(String, Value)>),
}

enum Token {
    Open,
    Close,
    Text(String),
}

/// The Steam plugin's VDF reading (ADR 0011, legacy `parseVdf`): quoted
/// strings with backslash escapes, braces and `//` comments.
fn tokens(text: &str) -> Result<Vec<Token>, &'static str> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '"' => {
                let mut value = String::new();
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => value.extend(chars.next()),
                        '"' => {
                            closed = true;
                            break;
                        }
                        c => value.push(c),
                    }
                }
                if !closed {
                    return Err("unterminated string");
                }
                tokens.push(Token::Text(value));
            }
            _ => return Err("invalid token"),
        }
    }
    Ok(tokens)
}

fn object<'a>(
    tokens: &mut impl Iterator<Item = &'a Token>,
    nested: bool,
    depth: usize,
) -> Result<Vec<(String, Value)>, &'static str> {
    if depth > 64 {
        return Err("nesting limit");
    }
    let mut result = Vec::new();
    while let Some(token) = tokens.next() {
        let key = match token {
            Token::Close if nested => return Ok(result),
            Token::Close => return Err("unexpected closing brace"),
            Token::Open => return Err("unexpected opening brace"),
            Token::Text(key) => key.clone(),
        };
        let value = match tokens.next() {
            Some(Token::Text(value)) => Value::Text(value.clone()),
            Some(Token::Open) => Value::Object(object(tokens, true, depth + 1)?),
            Some(Token::Close) | None => return Err("missing value"),
        };
        result.push((key, value));
    }
    if nested {
        return Err("missing closing brace");
    }
    Ok(result)
}
