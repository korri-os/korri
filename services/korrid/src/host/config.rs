use crate::GameIdentity;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[derive(Clone, Debug, Deserialize)]
pub struct HostConfig {
    pub label: String,
    #[serde(default)]
    pub games: Vec<HostGame>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct HostGame {
    pub id: String,
    pub title: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub identity: Option<GameIdentity>,
}

#[derive(Clone, Debug, thiserror::Error)]
#[error("host config {path}: {details}")]
pub struct HostConfigError {
    path: String,
    details: String,
}

/// PID 1 snapshots the compositor-owned publication as credential data.
/// Parse only DISPLAY; never source arbitrary compositor-written environment.
pub(crate) fn compositor_display() -> Result<Option<String>, String> {
    let Some(directory) = std::env::var_os("CREDENTIALS_DIRECTORY") else {
        return Ok(None);
    };
    let path = Path::new(&directory).join("KORRI_COMPOSITOR_DISPLAY");
    match fs::read_to_string(&path) {
        Ok(value) => parse_compositor_display(&value).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read compositor display: {error}")),
    }
}

fn parse_compositor_display(value: &str) -> Result<String, String> {
    let number = value
        .strip_prefix("DISPLAY=:")
        .and_then(|value| value.strip_suffix('\n'))
        .filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
        .ok_or("invalid compositor display publication")?;
    Ok(format!(":{number}"))
}

impl HostConfig {
    /// PID 1 supplies Sway's published DISPLAY as credential data. It is a runtime fact, not a
    /// device-config preference, and applies to games and netplay alike.
    pub(super) fn with_compositor_display(mut self, display: Option<String>) -> Self {
        if let Some(display) = display {
            self.environment.insert("DISPLAY".into(), display);
        }
        self
    }

    pub fn read(path: &Path) -> Result<Self, HostConfigError> {
        let contents = fs::read_to_string(path).map_err(|error| HostConfigError {
            path: path.display().to_string(),
            details: error.to_string(),
        })?;
        let config: Self = toml::from_str(&contents).map_err(|error| HostConfigError {
            path: path.display().to_string(),
            details: error.to_string(),
        })?;
        let display = compositor_display().map_err(|details| HostConfigError {
            path: path.display().to_string(),
            details,
        })?;
        let config = config.with_compositor_display(display);
        let mut game_ids = BTreeSet::new();
        if let Some(duplicate) = config
            .games
            .iter()
            .find(|game| !game_ids.insert(game.id.as_str()))
        {
            return Err(HostConfigError {
                path: path.display().to_string(),
                details: format!("duplicate game id {:?}", duplicate.id),
            });
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_publication_is_data_not_an_environment_program() {
        assert_eq!(parse_compositor_display("DISPLAY=:7\n").unwrap(), ":7");
        for value in [
            "DISPLAY=:7\nLD_PRELOAD=/bad\n",
            "DISPLAY=:7\nDISPLAY=:0\n",
            "DISPLAY=localhost:7\n",
            "DISPLAY=:\n",
            "DISPLAY=:7",
            "DISPLAY=:7.0\n",
        ] {
            assert!(parse_compositor_display(value).is_err(), "{value:?}");
        }
    }

    #[test]
    fn compositor_display_replaces_the_configured_launch_display() {
        let config = HostConfig {
            label: "nested".into(),
            games: Vec::new(),
            environment: BTreeMap::from([("DISPLAY".into(), ":0".into())]),
        }
        .with_compositor_display(Some(":7".into()));
        assert_eq!(
            config.environment.get("DISPLAY").map(String::as_str),
            Some(":7")
        );
    }

    #[test]
    fn reads_an_empty_catalog_and_environment() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("host.toml");
        std::fs::write(&path, "label = \"zao\"\n").unwrap();

        let config = HostConfig::read(&path).unwrap();

        assert_eq!(config.label, "zao");
        assert!(config.games.is_empty());
        assert!(config.environment.is_empty());
    }

    #[test]
    fn reads_an_optional_static_game_identity() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("host.toml");
        std::fs::write(
            &path,
            r#"
label = "zao"

[[games]]
id = "neverball"
title = "Neverball"
command = ["neverball"]
identity = { kind = "provider", value = { provider = "@korri:store", ref = "neverball" } }
"#,
        )
        .unwrap();

        let config = HostConfig::read(&path).unwrap();

        assert_eq!(
            config.games[0].identity,
            Some(GameIdentity::Provider(crate::GameProviderIdentity {
                provider: "@korri:store".into(),
                provider_ref: "neverball".into(),
            }))
        );
    }

    #[test]
    fn duplicate_game_ids_are_invalid() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("host.toml");
        std::fs::write(
            &path,
            r#"
label = "zao"

[[games]]
id = "neverball"
title = "First"
command = ["first"]

[[games]]
id = "neverball"
title = "Second"
command = ["second"]
"#,
        )
        .unwrap();

        let error = HostConfig::read(&path).unwrap_err().to_string();

        assert!(error.contains("duplicate game id \"neverball\""));
    }

    #[test]
    fn malformed_config_names_the_file_and_parse_error() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("host.toml");
        std::fs::write(&path, "label = [\n").unwrap();

        let error = HostConfig::read(&path).unwrap_err().to_string();

        assert!(error.contains("host.toml"));
        assert!(error.contains("TOML parse error"));
    }
}
