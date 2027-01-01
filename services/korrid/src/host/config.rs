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

/// Where the compositor publishes Sway's DISPLAY (`xwayland.env` in
/// korri-compositor-readiness.nix). Unset on a device without Korri's
/// compositor: launches then use the device config's environment.
const DISPLAY_FILE_ENV: &str = "KORRID_COMPOSITOR_DISPLAY_FILE";
/// `DISPLAY=:<digits>\n` is far shorter; a longer file is not a publication.
const DISPLAY_FILE_LIMIT: u64 = 64;

/// The compositor's DISPLAY as it is now. Read at each launch, never once at
/// start: a nested compositor ends and starts again while korrid runs (ADR
/// 0124), and Sway may then choose another X display.
pub(crate) fn compositor_display() -> Result<Option<String>, String> {
    let Some(path) = std::env::var_os(DISPLAY_FILE_ENV) else {
        return Ok(None);
    };
    let start = std::env::var_os(START_UNIT_ENV).map(|unit| {
        let systemctl = std::env::var_os("KORRID_SYSTEMCTL").unwrap_or_else(|| "systemctl".into());
        move || start_compositor(Path::new(&systemctl), &unit)
    });
    display_starting_compositor(Path::new(&path), start).map(Some)
}

/// On a nested host (`KORRID_COMPOSITOR_START_UNIT`) the compositor ends
/// when its window closes (ADR 0124), while launches still arrive: from the
/// CLI, or from another device that plays a game this host has. A missing
/// publication there starts the compositor, which opens Korri's window
/// again, and reads it once more. `systemctl start` returns once the
/// compositor is ready (its ExecStartPost publishes DISPLAY).
const START_UNIT_ENV: &str = "KORRID_COMPOSITOR_START_UNIT";

fn display_starting_compositor(
    path: &Path,
    start: Option<impl FnOnce() -> Result<(), String>>,
) -> Result<String, String> {
    let missing = match read_compositor_display(path) {
        Err(error) if !path.exists() => error,
        result => return result,
    };
    let Some(start) = start else {
        return Err(missing);
    };
    start().map_err(|reason| format!("{missing}; starting it failed: {reason}"))?;
    read_compositor_display(path)
}

fn start_compositor(systemctl: &Path, unit: &std::ffi::OsStr) -> Result<(), String> {
    let output = std::process::Command::new(systemctl)
        .args(["start", "--job-mode=fail"])
        .arg(unit)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// The compositor's user writes this file. Parse only DISPLAY; never source
/// it as an environment, never follow a link, never wait on a FIFO.
fn read_compositor_display(path: &Path) -> Result<String, String> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("Korri's compositor is not running: it has published no display".into())
        }
        Err(error) => return Err(format!("cannot read compositor display: {error}")),
    };
    if !file
        .metadata()
        .map_err(|error| format!("cannot read compositor display: {error}"))?
        .is_file()
    {
        return Err("invalid compositor display publication".into());
    }
    let mut value = String::new();
    file.take(DISPLAY_FILE_LIMIT)
        .read_to_string(&mut value)
        .map_err(|error| format!("cannot read compositor display: {error}"))?;
    parse_compositor_display(&value)
}

fn parse_compositor_display(value: &str) -> Result<String, String> {
    let number = value
        .strip_prefix("DISPLAY=:")
        .and_then(|value| value.strip_suffix('\n'))
        .filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
        .ok_or("invalid compositor display publication")?;
    Ok(format!(":{number}"))
}

/// A launch's environment: the device config's, with the compositor's
/// DISPLAY as it is now. It is a runtime fact, not a device-config
/// preference, and applies to games and netplay alike.
pub(crate) fn launch_environment(
    configured: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    Ok(with_display(configured, compositor_display()?))
}

fn with_display(
    configured: &BTreeMap<String, String>,
    display: Option<String>,
) -> BTreeMap<String, String> {
    let mut environment = configured.clone();
    if let Some(display) = display {
        environment.insert("DISPLAY".into(), display);
    }
    environment
}

impl HostConfig {
    pub fn read(path: &Path) -> Result<Self, HostConfigError> {
        let contents = fs::read_to_string(path).map_err(|error| HostConfigError {
            path: path.display().to_string(),
            details: error.to_string(),
        })?;
        let config: Self = toml::from_str(&contents).map_err(|error| HostConfigError {
            path: path.display().to_string(),
            details: error.to_string(),
        })?;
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
        let configured = BTreeMap::from([("DISPLAY".into(), ":0".into())]);
        let environment = with_display(&configured, Some(":7".into()));
        assert_eq!(environment.get("DISPLAY").map(String::as_str), Some(":7"));
        assert_eq!(with_display(&configured, None), configured);
    }

    /// A restarted compositor publishes again; each read sees the file as it
    /// is now. A missing file means the compositor is not running.
    #[test]
    fn the_display_is_read_from_the_publication_as_it_is_now() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("xwayland.env");
        let error = read_compositor_display(&path).unwrap_err();
        assert!(error.contains("not running"), "{error}");
        std::fs::write(&path, "DISPLAY=:0\n").unwrap();
        assert_eq!(read_compositor_display(&path).unwrap(), ":0");
        std::fs::write(&path, "DISPLAY=:1\n").unwrap();
        assert_eq!(read_compositor_display(&path).unwrap(), ":1");
        std::fs::write(&path, format!("DISPLAY=:1\n{}", "#".repeat(100))).unwrap();
        assert!(read_compositor_display(&path).is_err());
    }

    /// Nested host, window closed: the launch starts the compositor and uses
    /// the display it publishes (tabs6 to asama, 2026-12-17: Hades failed
    /// with "it has published no display" while asama's window was closed).
    #[test]
    fn a_closed_nested_compositor_is_started_for_a_launch() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("xwayland.env");
        let started = std::cell::Cell::new(0);
        let display = display_starting_compositor(
            &path,
            Some(|| {
                started.set(started.get() + 1);
                std::fs::write(&path, "DISPLAY=:1\n").map_err(|e| e.to_string())
            }),
        );
        assert_eq!(display.unwrap(), ":1");
        assert_eq!(started.get(), 1);
        // A published display starts nothing.
        let display = display_starting_compositor(
            &path,
            Some(|| -> Result<(), String> { panic!("started a running compositor") }),
        );
        assert_eq!(display.unwrap(), ":1");
    }

    #[test]
    fn a_dedicated_or_failed_start_still_reports_no_display() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("xwayland.env");
        let none: Option<fn() -> Result<(), String>> = None;
        let error = display_starting_compositor(&path, none).unwrap_err();
        assert!(error.contains("not running"), "{error}");
        let error = display_starting_compositor(&path, Some(|| Err("Access denied".to_owned())))
            .unwrap_err();
        assert!(
            error.contains("not running") && error.contains("Access denied"),
            "{error}"
        );
        // An invalid publication is not a missing one: nothing starts.
        std::fs::write(&path, "DISPLAY=:x\n").unwrap();
        let error = display_starting_compositor(
            &path,
            Some(|| -> Result<(), String> { panic!("started on an invalid publication") }),
        )
        .unwrap_err();
        assert!(error.contains("invalid"), "{error}");
    }

    #[test]
    fn a_link_or_a_fifo_is_no_display_publication() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("target");
        std::fs::write(&target, "DISPLAY=:3\n").unwrap();
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(read_compositor_display(&link).is_err());
        let fifo = root.path().join("fifo");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(read_compositor_display(&fifo).is_err());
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
