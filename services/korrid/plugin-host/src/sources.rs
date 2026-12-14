//! Plugin sources (ADR 0107, amendment of 2026-12-11): a plugin source is a
//! URL that serves static files only. Its `catalog.json` names, for each
//! plugin, the archive of its folder's source and the builds of its
//! programs; every URL inside it is relative to it, so the same folder works
//! from a web site, a `file://` path on a USB stick or a peer device.
//!
//! ```text
//! <source>/catalog.json        {cache_url, publicKey, records: [record]}
//! <source>/<name>-<hash>.tar    one per plugin: the folder's source files
//! <source>/nix-cache-info, *.narinfo, *.nar.zst
//!                               the Nix programs' signed binary cache
//!                               (`cache_url` is `.`), flat so that a release
//!                               page serves it too
//! ```
//!
//! A record is `{plugin_id, title, description, release_version,
//! archive_url, archive_sha256, programs}`; `programs` is `{<program>:
//! {<system>: {"nix": {"store_path"}} | {"appimage": {"url", "sha256"}}}}`.
//! There is no signature: the security pass adds signing (ADR 0107 point 6).
//! `korri-publish repository` writes a source; the plugin host installs from
//! one (`host/sources.rs`).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use url::Url;

/// The index file at a source's root.
pub const INDEX: &str = "catalog.json";
/// The largest index a device reads.
pub const MAX_INDEX_BYTES: u64 = 4 * 1024 * 1024;
/// The largest plugin source archive a device reads: source is text.
pub const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Index {
    /// The static Nix binary cache of the source's Nix programs, relative to
    /// the index. Absent when no record has a Nix program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_url: Option<String>,
    /// The key that signs the cache's narinfos (`name:base64`).
    #[serde(rename = "publicKey", default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    pub records: Vec<Record>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub plugin_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub release_version: String,
    pub archive_url: String,
    pub archive_sha256: String,
    /// Program name -> Nix system -> the build for that system.
    #[serde(default)]
    pub programs: BTreeMap<String, BTreeMap<String, Build>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Build {
    Nix(NixBuild),
    Appimage(AppImageBuild),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NixBuild {
    pub store_path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AppImageBuild {
    pub url: String,
    pub sha256: String,
}

impl Index {
    /// Parses and checks an index as a device reads it.
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let index: Index =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid {INDEX}: {e}"))?;
        index.validate()?;
        Ok(index)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = std::collections::BTreeSet::new();
        let mut nix = false;
        for record in &self.records {
            record.validate()?;
            if !ids.insert(record.plugin_id.as_str()) {
                return Err(format!("{INDEX} names {} twice", record.plugin_id));
            }
            nix |= record
                .programs
                .values()
                .flat_map(BTreeMap::values)
                .any(|build| matches!(build, Build::Nix(_)));
        }
        if nix && (self.cache_url.is_none() || self.public_key.is_none()) {
            return Err(format!(
                "{INDEX} has Nix programs but no cache_url and publicKey"
            ));
        }
        if let Some(key) = &self.public_key {
            validate_public_key(key)?;
        }
        if let Some(cache) = &self.cache_url {
            validate_reference(cache, "cache_url")?;
        }
        Ok(())
    }

    pub fn record(&self, id: &str) -> Option<&Record> {
        self.records.iter().find(|record| record.plugin_id == id)
    }
}

impl Record {
    fn validate(&self) -> Result<(), String> {
        crate::declaration::validate_id(&self.plugin_id)?;
        let id = &self.plugin_id;
        if self.release_version.is_empty()
            || self.release_version.len() > 128
            || self.release_version.chars().any(char::is_control)
        {
            return Err(format!(
                "{id}: release_version must be 1 to 128 printable characters"
            ));
        }
        validate_reference(&self.archive_url, "archive_url")?;
        validate_sha256(&self.archive_sha256).map_err(|e| format!("{id}: archive_sha256 {e}"))?;
        for (program, builds) in &self.programs {
            if !is_segment(program) {
                return Err(format!(
                    "{id}: program name {program} is not a lowercase name"
                ));
            }
            for (system, build) in builds {
                if !matches!(system.as_str(), "x86_64-linux" | "aarch64-linux") {
                    return Err(format!("{id}: program {program}: unknown system {system}"));
                }
                match build {
                    Build::Nix(nix) => validate_store_path(&nix.store_path)
                        .map_err(|e| format!("{id}: program {program}: {e}"))?,
                    Build::Appimage(appimage) => {
                        validate_reference(&appimage.url, "appimage url")
                            .map_err(|e| format!("{id}: program {program}: {e}"))?;
                        validate_sha256(&appimage.sha256)
                            .map_err(|e| format!("{id}: program {program}: sha256 {e}"))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The plugin's name: the part of its id after the colon.
    pub fn name(&self) -> &str {
        self.plugin_id.split_once(':').map_or("", |(_, name)| name)
    }

    /// The namespace: the part of its id before the colon.
    pub fn namespace(&self) -> &str {
        self.plugin_id
            .split_once(':')
            .map_or("", |(namespace, _)| namespace)
    }
}

/// A plugin and program name: what korrid accepts as a path key.
pub fn is_segment(value: &str) -> bool {
    value.len() <= 64
        && value
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// Lowercase hex SHA-256, as `catalog.json` has always spelled it.
pub fn validate_sha256(value: &str) -> Result<(), String> {
    if value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(())
    } else {
        Err("must be 64 lowercase hex digits".into())
    }
}

fn validate_store_path(value: &str) -> Result<(), String> {
    let Some(base) = value.strip_prefix("/nix/store/") else {
        return Err(format!("{value} is not a /nix/store path"));
    };
    let valid = base.len() > 33
        && base.as_bytes()[32] == b'-'
        && base[..32].bytes().all(|b| b.is_ascii_alphanumeric())
        && base[33..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-._?=".contains(&b));
    if valid {
        Ok(())
    } else {
        Err(format!("{value} is not a plain /nix/store path"))
    }
}

fn validate_public_key(value: &str) -> Result<(), String> {
    let valid = value.split_once(':').is_some_and(|(name, key)| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            && !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
    });
    if valid {
        Ok(())
    } else {
        Err("publicKey must be a Nix public key, name:base64".into())
    }
}

/// A URL inside an index: relative to it, or absolute.
fn validate_reference(value: &str, field: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err(format!("{field} must be 1 to 4096 printable bytes"));
    }
    Ok(())
}

/// The URL schemes a source may use: a web site, plain HTTP on a local
/// network, or a file path (a USB stick, a mounted share).
pub fn parse_source(raw: &str) -> Result<Url, String> {
    if raw.len() > 4096 || raw.chars().any(char::is_control) {
        return Err("source URL exceeds 4096 bytes or contains control characters".into());
    }
    let url = Url::parse(raw).map_err(|e| format!("invalid source URL {raw}: {e}"))?;
    check_scheme(&url)?;
    Ok(url)
}

fn check_scheme(url: &Url) -> Result<(), String> {
    match url.scheme() {
        "https" | "http" if url.host_str().is_some_and(|host| !host.is_empty()) => {}
        "file" if url.host_str().is_none_or(str::is_empty) => {}
        _ => {
            return Err(format!(
                "{url}: a source is an https://, http:// or file:// URL"
            ))
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(format!("{url}: a source URL carries no credentials"));
    }
    if url.fragment().is_some() {
        return Err(format!("{url}: a source URL has no fragment"));
    }
    Ok(())
}

/// A URL the index names, resolved against the index's own URL. It keeps
/// the source's scheme rules: a `file://` index may not send a device to
/// the network or the reverse, and only `http`, `https` and `file` exist.
pub fn resolve(index: &Url, reference: &str) -> Result<Url, String> {
    let url = index
        .join(reference)
        .map_err(|e| format!("{reference}: {e}"))?;
    check_scheme(&url)?;
    if (url.scheme() == "file") != (index.scheme() == "file") {
        return Err(format!(
            "{url}: a {} source names a {} URL",
            index.scheme(),
            url.scheme()
        ));
    }
    Ok(url)
}

/// This device's Nix system: the key of a record's builds it installs.
pub fn current_platform() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        "x86_64-linux"
    }
    #[cfg(target_arch = "aarch64")]
    {
        "aarch64-linux"
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    compile_error!("plugin host supports the x86_64-linux and aarch64-linux targets only");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> serde_json::Value {
        serde_json::json!({
            "plugin_id": "@test:demo",
            "title": "Demo",
            "release_version": "build-1",
            "archive_url": "demo.tar",
            "archive_sha256": "a".repeat(64),
            "programs": {"demo": {"x86_64-linux": {"nix": {"store_path": "/nix/store/00000000000000000000000000000000-demo"}}}}
        })
    }

    #[test]
    fn an_index_with_nix_programs_names_its_cache_and_key() {
        let index = serde_json::json!({"records": [record()]});
        assert!(Index::from_json(index.to_string().as_bytes())
            .unwrap_err()
            .contains("cache_url"));
        let index = serde_json::json!({"cache_url": "cache", "publicKey": "test-1:AAAA", "records": [record()]});
        let index = Index::from_json(index.to_string().as_bytes()).unwrap();
        assert_eq!(index.record("@test:demo").unwrap().name(), "demo");
        assert_eq!(index.record("@test:demo").unwrap().namespace(), "@test");
    }

    #[test]
    fn a_record_is_refused_for_an_unknown_field_a_bad_hash_or_a_bad_store_path() {
        for (field, value) in [
            ("archive_sha256", serde_json::json!("A".repeat(64))),
            ("signature", serde_json::json!("x")),
            ("plugin_id", serde_json::json!("demo")),
            (
                "programs",
                serde_json::json!({"demo": {"x86_64-linux": {"nix": {"store_path": "/tmp/x"}}}}),
            ),
            (
                "programs",
                serde_json::json!({"demo": {"riscv64-linux": {"nix": {"store_path": "/nix/store/00000000000000000000000000000000-demo"}}}}),
            ),
        ] {
            let mut bad = record();
            bad[field] = value;
            let index =
                serde_json::json!({"cache_url": "cache", "publicKey": "k:AA", "records": [bad]});
            assert!(
                Index::from_json(index.to_string().as_bytes()).is_err(),
                "{field}"
            );
        }
        let index = serde_json::json!({"cache_url": "c", "publicKey": "k:AA", "records": [record(), record()]});
        assert!(Index::from_json(index.to_string().as_bytes()).is_err());
    }

    #[test]
    fn references_resolve_against_the_index_and_keep_its_kind_of_scheme() {
        let web = parse_source("https://example.org/korri/catalog.json").unwrap();
        assert_eq!(
            resolve(&web, "plugins/a.tar").unwrap().as_str(),
            "https://example.org/korri/plugins/a.tar"
        );
        assert_eq!(
            resolve(&web, "cache").unwrap().as_str(),
            "https://example.org/korri/cache"
        );
        let local = parse_source("http://192.168.1.5:8000/catalog.json").unwrap();
        assert_eq!(
            resolve(&local, "https://mirror.example/a.tar")
                .unwrap()
                .as_str(),
            "https://mirror.example/a.tar"
        );
        assert!(resolve(&local, "file:///etc/shadow").is_err());
        let stick = parse_source("file:///run/media/stick/korri/catalog.json").unwrap();
        assert_eq!(
            resolve(&stick, "plugins/a.tar").unwrap().as_str(),
            "file:///run/media/stick/korri/plugins/a.tar"
        );
        assert!(resolve(&stick, "https://example.org/a.tar").is_err());
        for bad in [
            "ftp://x/catalog.json",
            "https://u:p@x/catalog.json",
            "file://host/x",
            "https://x/a#b",
        ] {
            assert!(parse_source(bad).is_err(), "{bad}");
        }
    }
}
