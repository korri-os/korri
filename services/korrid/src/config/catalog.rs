//! Library and device reference validation. No superseded catalog schema is read.
use std::collections::{BTreeMap, BTreeSet};

use super::{invalid, library::LibraryIdentity, ConfigSchemaError, ConfigSnapshot, Location};

pub(crate) fn valid_local_id(value: &str) -> bool {
    let mut chars = value.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

pub(crate) fn validate_release_key(value: &str) -> Result<(), String> {
    if let Some(digest) = value
        .strip_prefix("sha256:")
        .filter(|v| v.len() == 64)
        .or_else(|| value.strip_prefix("sha1:").filter(|v| v.len() == 40))
    {
        if digest
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Ok(());
        }
    } else if let Some((provider, reference)) = value.split_once('/') {
        super::validate_provider_id("release key", provider).map_err(|e| e.to_string())?;
        serde_json::from_value::<super::SafeRefValue>(reference.into())
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    Err(
        "release keys must be sha256:<64 lowercase hex>, sha1:<40 lowercase hex> or @ns:name/ref"
            .into(),
    )
}

/// Each content identity and the game that holds it, with the program of
/// each release that names it (None: a release with no program).
type Identities<'a> = BTreeMap<&'a str, (&'a str, Vec<Option<&'a str>>)>;

/// A release's content identity is unique in the library. Owner, 2026-12-15
/// (ADR 0100): one game's releases may share a content hash when each names
/// its own program (Super Mario 64: Ghostship and Render96ex).
fn claim_identity<'a>(
    identities: &mut Identities<'a>,
    game_id: &'a str,
    release: &'a super::library::LibraryReleasePayload,
    identity: &'a LibraryIdentity,
) -> Result<(), &'static str> {
    let program = release.program.as_ref().map(|p| p.0.as_str());
    let (game, programs) = identities
        .entry(identity.value())
        .or_insert_with(|| (game_id, Vec::new()));
    let shares = programs.is_empty()
        || (matches!(identity, LibraryIdentity::Hash { .. })
            && *game == game_id
            && program.is_some()
            && programs
                .iter()
                .all(|other| other.is_some() && *other != program));
    if !shares {
        return Err("release identity must be unique in the library, except between releases of one game that each name their own program for one content hash");
    }
    programs.push(program);
    Ok(())
}

pub(super) fn validate(snapshot: &ConfigSnapshot) -> Result<(), ConfigSchemaError> {
    let mut identities = Identities::new();
    for (id, item) in &snapshot.library {
        let path = format!("catalog/library.yaml.library[{id}]");
        if !valid_local_id(id) {
            return Err(invalid(&path, "game ids must be readable local ids"));
        }
        if item.releases.is_empty() {
            return Err(invalid(&path, "game must declare at least one release"));
        }
        if let Some(external_ids) = &item.external_ids {
            super::library::validate_external_ids(external_ids)
                .map_err(|message| invalid(&path, message))?;
        }
        let mut ids = BTreeSet::new();
        for release in &item.releases {
            if !valid_local_id(&release.id.0) || !ids.insert(&release.id.0) {
                return Err(invalid(
                    &path,
                    "release ids must be unique readable local ids",
                ));
            }
            super::library::validate_release_program(id, release)
                .map_err(|message| invalid(&path, &message))?;
            if let Some(identity) = &release.identity {
                validate_release_key(identity.value())
                    .map_err(|message| invalid(&path, &message))?;
                claim_identity(&mut identities, id, release, identity)
                    .map_err(|message| invalid(&path, message))?;
                match identity {
                    LibraryIdentity::Hash { value }
                        if !value.starts_with("sha256:") && !value.starts_with("sha1:") =>
                    {
                        return Err(invalid(&path, "hash identity must be SHA-256 or SHA-1"))
                    }
                    LibraryIdentity::Provider { value } => {
                        if !value.starts_with('@') {
                            return Err(invalid(&path, "provider identity must be @ns:name/ref"));
                        }
                        if snapshot.locations.get(value).is_some_and(|locations| {
                            locations
                                .iter()
                                .any(|location| !matches!(location, Location::ProviderRef { .. }))
                        }) {
                            return Err(invalid(
                                &path,
                                "provider identity requires provider locations",
                            ));
                        }
                    }
                    LibraryIdentity::Chd { value } if !value.starts_with("sha1:") => {
                        return Err(invalid(&path, "CHD identity must be SHA-1"))
                    }
                    LibraryIdentity::Parts { value, parts } => {
                        if !value.starts_with("sha256:") || parts.is_empty() {
                            return Err(invalid(
                                &path,
                                "parts identity needs SHA-256 and non-empty parts",
                            ));
                        }
                        for part in parts {
                            validate_release_key(part)
                                .map_err(|message| invalid(&path, &message))?;
                        }
                        use sha2::{Digest, Sha256};
                        if *value
                            != format!(
                                "sha256:{}",
                                hex::encode(Sha256::digest(parts.join("\n").as_bytes()))
                            )
                        {
                            return Err(invalid(
                                &path,
                                "parts identity must hash the ordered part values",
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for (id, source) in &snapshot.sources {
        if !valid_local_id(id) {
            return Err(invalid(
                "device.yaml.sources",
                "source ids must be readable local ids",
            ));
        }
        if !snapshot.storage.contains_key(&source.storage.0) {
            return Err(invalid(
                &format!("device.yaml.sources[{id}]"),
                "source storage must exist",
            ));
        }
    }
    for (id, link) in &snapshot.provider_links {
        super::validate_provider_id(
            &format!("device.yaml.provider-links[{id}]"),
            &link.provider.0,
        )?;
        if !snapshot.library.contains_key(&link.playable.0) {
            return Err(invalid(
                &format!("device.yaml.provider-links[{id}]"),
                "provider link game must exist",
            ));
        }
        if link.refs.is_empty() {
            return Err(invalid(
                &format!("device.yaml.provider-links[{id}]"),
                "provider link refs must be non-empty",
            ));
        }
    }
    for (key, locations) in &snapshot.locations {
        let path = format!("device.yaml.locations[{key}]");
        validate_release_key(key).map_err(|message| invalid(&path, &message))?;
        for location in locations {
            if let Location::ProviderRef {
                provider,
                provider_ref,
            } = location
            {
                if key != &format!("{}/{}", provider.0, provider_ref.0) {
                    return Err(invalid(
                        &path,
                        "provider location must match its release key",
                    ));
                }
            }
            let discovery = match location {
                Location::File { discovery, .. } | Location::FileSet { discovery, .. } => {
                    discovery.as_ref()
                }
                _ => None,
            };
            if let Some(discovery) = discovery {
                for time in
                    std::iter::once(&discovery.first_seen_at).chain(discovery.missing_since.iter())
                {
                    // time is already in the dependency graph and accepts RFC 3339 only.
                    chrono::DateTime::parse_from_rfc3339(&time.0)
                        .map_err(|_| invalid(&path, "discovery times must be RFC 3339"))?;
                }
            }
        }
    }
    Ok(())
}

/// Content identity values and provider references used as device location keys.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseKey(pub String);
impl<'de> serde::Deserialize<'de> for ReleaseKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = <String as serde::Deserialize>::deserialize(deserializer)?;
        validate_release_key(&value).map_err(serde::de::Error::custom)?;
        Ok(Self(value))
    }
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
