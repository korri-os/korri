//! A game's Steam install on this device, as discovery found it.
//!
//! Discovery publishes a Steam game when the Steam plugin's
//! `discovery.discover` accepts its appmanifest in one of the person's two
//! Steam folders (`plugin_discovery::LOCATIONS`): the client runner's
//! `steam/` and the engine runner's `steam-engine/steam/` (ADR 0083). It
//! records the game's provider-ref location in the library and, in its
//! private ownership journal, that its scan owns that location. It does not
//! record which folder.
//!
//! So korrid confirms an install only from discovery's own evidence and
//! rules: the location is in the library, the journal says the plugin's
//! discovery owns it (a location a person wrote is not discovery's), and
//! the plugin's discovery, run again over each folder's appmanifest as a
//! scan runs it, accepts it in exactly one folder. That appmanifest names
//! the install folder (`installdir`). Steam installs a game in the same
//! library as its appmanifest: `<Steam root>/steamapps/common/<installdir>`,
//! with its Proton prefix in `steamapps/compatdata/<id>`.
//!
//! The manifest's title and its `installDir` describe the game anywhere;
//! neither names this device's install, so neither is used.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use crate::{
    config::{ConfigSnapshot, Location},
    plugin::PluginRegistry,
};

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

/// What discovery knows about one Steam release.
pub(super) struct Discovered<'a> {
    /// The library as discovery published it.
    pub library: &'a ConfigSnapshot,
    /// Discovery's ownership record of the release's location: the
    /// discovery providers that own it (`discovery::reconcile::location_origins`).
    pub origins: &'a BTreeSet<String>,
    /// The plugins whose discovery rules korrid runs again.
    pub registry: &'a PluginRegistry,
}

pub(super) const NOT_DISCOVERED: &str =
    "discovery has not found this game installed on this device";

/// The install discovery found for the Steam release `identity`
/// (`<plugin>/<app id>`) in the person's folders under `account_root`, or
/// why korrid knows none.
pub(super) fn find(
    discovered: &Discovered<'_>,
    account_root: &Path,
    identity: &str,
    plugin: &str,
    app_id: u32,
) -> Result<SteamInstall, String> {
    let reference = app_id.to_string();
    let located = discovered
        .library
        .locations
        .get(identity)
        .into_iter()
        .flatten()
        .any(|location| {
            matches!(location, Location::ProviderRef { provider, provider_ref }
                if provider.0 == plugin && provider_ref.0 == reference)
        });
    let owner = format!("{plugin}/{}", crate::plugin_discovery::INSTALLED_APPS_KEY);
    if !located || !discovered.origins.contains(&owner) {
        return Err(NOT_DISCOVERED.into());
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
        let text = crate::discovery::provider::discovered_app_manifest(
            discovered.registry,
            plugin,
            account_root,
            glob,
            app_id,
        )
        .map_err(|error| {
            format!(
                "korrid cannot check the game's appmanifest in {root} as discovery does: {error}"
            )
        })?;
        if let Some(text) = text {
            found.push((root, text));
        }
    }
    let (root, text) = match found.as_slice() {
        [one] => one,
        [] => {
            return Err(
                "discovery finds no installed appmanifest of the game in this person's Steam folders"
                    .into(),
            )
        }
        _ => {
            return Err("the game is installed in both of this person's Steam folders, and korrid does not know which one it runs from".into())
        }
    };
    let install_dir = install_dir(text)?;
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

/// The `installdir` of an appmanifest that discovery accepted, read as the
/// plugin reads its fields: a later key replaces an earlier one, whatever
/// its value.
fn install_dir(text: &str) -> Result<String, String> {
    let invalid = |why: &str| format!("the game's appmanifest {why}");
    let tokens = tokens(text).map_err(|error| invalid(&format!("is not valid: {error}")))?;
    let top = object(&mut tokens.iter(), false, 0)
        .map_err(|error| invalid(&format!("is not valid: {error}")))?;
    fn last<'a>(fields: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
        fields
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, value)| value)
    }
    let state = match last(&top, "AppState") {
        Some(Value::Object(state)) => state.as_slice(),
        _ => top.as_slice(),
    };
    match last(state, "installdir") {
        Some(Value::Text(dir))
            if !dir.is_empty() && dir != "." && dir != ".." && !dir.contains(['/', '\0']) =>
        {
            Ok(dir.clone())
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
