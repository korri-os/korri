//! The device's plugin source list: the official source from trusted host
//! configuration and the sources a person added, each an `https` URL of a
//! source's `catalog.json` (ADR 0107, plugin sources).
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

pub struct Configuration {
    pub curl: PathBuf,
    pub official: Option<SourceUrl>,
}

impl Configuration {
    pub fn from_host(curl: &Path) -> Result<Self, String> {
        Ok(Self {
            curl: tools(curl)?,
            official: crate::source_store::official(Path::new(crate::storage::OFFICIAL_CATALOG))?,
        })
    }
}

/// A helper program the host runs: an executable in the Nix store, kept at
/// the path given so a multicall helper (iptables) keeps its argv[0].
pub fn tools(path: &Path) -> Result<PathBuf, String> {
    let canonical =
        std::fs::canonicalize(path).map_err(|e| format!("helper is unavailable: {e}"))?;
    let relative = canonical
        .strip_prefix("/nix/store")
        .map_err(|_| "helper must be an immutable store executable")?;
    let executable = std::fs::metadata(&canonical)
        .map_err(|e| e.to_string())?
        .permissions()
        .mode()
        & 0o111
        != 0;
    if relative.components().count() < 2 || !canonical.is_file() || !executable {
        return Err("helper must be an immutable store executable".into());
    }
    if !path.starts_with("/nix/store/") {
        return Err("helper must be named by its /nix/store path".into());
    }
    Ok(path.to_path_buf())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceUrl(String);

impl SourceUrl {
    pub fn parse(raw: &str) -> Result<Self, String> {
        crate::https_url::parse(raw).map(|url| Self(url.to_string()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SourceUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
