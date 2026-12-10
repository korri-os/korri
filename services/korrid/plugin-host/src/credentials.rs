//! ADR 0117: a plugin's secrets are systemd credentials, encrypted on this
//! device with `systemd-creds` (its TPM2 or host key). Each is
//! `/etc/credstore.encrypted/<plugin name>.<name>`, where `<plugin name>` is
//! the part of the plugin id after the colon. A service loads one by that
//! name with `LoadCredentialEncrypted=`. korrid, which is not root, asks the
//! plugin host over the admin socket to set, clear, list and decrypt them;
//! it decrypts only to put a value in a request header of that plugin.
use crate::{process, storage};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

/// The encrypted credential store systemd searches for
/// `LoadCredentialEncrypted=` (systemd.exec(5)).
pub const STORE: &str = "/etc/credstore.encrypted";
/// The length korrid's settings row allowed for a plugin secret (ADR 0034).
pub const MAX_VALUE_BYTES: usize = 4096;
const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Credentials {
    pub store: PathBuf,
    pub systemd_creds: PathBuf,
}

/// `<name>` of `{credential:<name>}`: kebab-case, at most 64 bytes.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
}

/// The stored credential's name: `<plugin name>.<name>`.
pub fn stored_name(plugin_id: &str, name: &str) -> Result<String, String> {
    crate::declaration::validate_id(plugin_id)?;
    if !valid_name(name) {
        return Err(
            "a credential name is lowercase letters, digits and dashes, at most 64 bytes".into(),
        );
    }
    let (_, plugin) = plugin_id
        .split_once(':')
        .ok_or("plugin ID must be @namespace:name")?;
    Ok(format!("{plugin}.{name}"))
}

impl Credentials {
    pub fn production(systemd_creds: PathBuf) -> Self {
        Self {
            store: STORE.into(),
            systemd_creds,
        }
    }

    fn path(&self, plugin_id: &str, name: &str) -> Result<(String, PathBuf), String> {
        let stored = stored_name(plugin_id, name)?;
        let path = self.store.join(&stored);
        Ok((stored, path))
    }

    /// Encrypts `value` as the plugin's credential `name`, replacing any
    /// earlier one.
    pub fn set(&self, plugin_id: &str, name: &str, value: &str) -> Result<(), String> {
        let (stored, path) = self.path(plugin_id, name)?;
        if value.is_empty() {
            return Err("the credential cannot be empty".into());
        }
        if value.len() > MAX_VALUE_BYTES {
            return Err(format!("the credential exceeds {MAX_VALUE_BYTES} bytes"));
        }
        storage::directory(&self.store)?;
        fs::set_permissions(&self.store, fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
        // The plain value exists only in a root-only folder, for the one
        // command that encrypts it.
        let work = tempfile::Builder::new()
            .prefix(".credential-")
            .tempdir_in(&self.store)
            .map_err(|e| e.to_string())?;
        fs::set_permissions(work.path(), fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
        let plain = work.path().join("plain");
        let encrypted = work.path().join("encrypted");
        storage::write_atomic_mode(&plain, value.as_bytes(), 0o600)?;
        process::checked(
            &self.systemd_creds,
            [
                format!("--name={stored}"),
                "encrypt".into(),
                plain.display().to_string(),
                encrypted.display().to_string(),
            ],
            TIMEOUT,
        )?;
        fs::set_permissions(&encrypted, fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        fs::rename(&encrypted, &path).map_err(|e| e.to_string())?;
        storage::sync_parent(&path)
    }

    /// Deletes the plugin's credential `name`. A missing one is not an error.
    pub fn clear(&self, plugin_id: &str, name: &str) -> Result<(), String> {
        let (_, path) = self.path(plugin_id, name)?;
        storage::remove(&path)
    }

    /// The names of the plugin's credentials that are set, sorted.
    pub fn names(&self, plugin_id: &str) -> Result<Vec<String>, String> {
        let prefix = stored_name(plugin_id, "x")?;
        let prefix = &prefix[..prefix.len() - 1];
        let entries = match fs::read_dir(&self.store) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            if let Some(name) = entry
                .file_name()
                .to_str()
                .and_then(|file| file.strip_prefix(prefix))
                .filter(|name| valid_name(name))
            {
                names.push(name.to_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    /// The plugin's credential `name`, decrypted. `None` when it is not set.
    pub fn value(&self, plugin_id: &str, name: &str) -> Result<Option<String>, String> {
        let (stored, path) = self.path(plugin_id, name)?;
        if !present(&path)? {
            return Ok(None);
        }
        let value = process::checked(
            &self.systemd_creds,
            [
                format!("--name={stored}"),
                "decrypt".into(),
                path.display().to_string(),
                "-".into(),
            ],
            TIMEOUT,
        )?;
        Ok(Some(value))
    }
}

fn present(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(format!("{} is not a credential file", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// systemd-creds' command line, with a reversible stand-in for the
    /// encryption: the stored file must never hold the plain value.
    fn credentials(root: &Path) -> Credentials {
        let program = root.join("systemd-creds");
        fs::write(
            &program,
            "#!/bin/sh\nset -eu\nname=${1#--name=}\ncase \"$2\" in\n  encrypt) { printf '%s\\n' \"$name\"; base64 -w0 \"$3\"; } > \"$4\" ;;\n  decrypt) [ \"$(head -n 1 \"$3\")\" = \"$name\" ] || { echo 'name mismatch' >&2; exit 1; }; tail -n 1 \"$3\" | base64 -d ;;\nesac\n",
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        Credentials {
            store: root.join("credstore.encrypted"),
            systemd_creds: program,
        }
    }

    #[test]
    fn a_credential_is_stored_encrypted_under_the_plugin_name_and_read_back() {
        let root = tempfile::tempdir().unwrap();
        let credentials = credentials(root.path());
        assert_eq!(
            credentials.value("@korri:tailscale", "authkey").unwrap(),
            None
        );
        credentials
            .set("@korri:tailscale", "authkey", "tskey-auth-secret")
            .unwrap();
        credentials
            .set("@korri:steamgriddb", "api-key", "k")
            .unwrap();
        let stored = root.path().join("credstore.encrypted/tailscale.authkey");
        let bytes = fs::read(&stored).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("tskey-auth-secret"));
        assert_eq!(
            fs::metadata(&stored).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            credentials
                .value("@korri:tailscale", "authkey")
                .unwrap()
                .as_deref(),
            Some("tskey-auth-secret")
        );
        assert_eq!(credentials.names("@korri:tailscale").unwrap(), ["authkey"]);
        credentials.clear("@korri:tailscale", "authkey").unwrap();
        credentials.clear("@korri:tailscale", "authkey").unwrap();
        assert!(credentials.names("@korri:tailscale").unwrap().is_empty());
        assert_eq!(
            credentials.names("@korri:steamgriddb").unwrap(),
            ["api-key"]
        );
        // Only the encrypted files remain: no plain value is left behind.
        let left: Vec<_> = fs::read_dir(root.path().join("credstore.encrypted"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["steamgriddb.api-key"]);
    }

    #[test]
    fn names_follow_the_approved_spelling() {
        assert_eq!(
            stored_name("@korri:tailscale", "authkey").unwrap(),
            "tailscale.authkey"
        );
        for bad in ["", "Auth", "a.b", "a/b", "-a", &"a".repeat(65)] {
            assert!(stored_name("@korri:tailscale", bad).is_err(), "{bad}");
        }
        assert!(stored_name("tailscale", "authkey").is_err());
    }
}
