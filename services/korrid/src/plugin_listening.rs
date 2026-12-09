//! Listening's plugin exports (ADR 0113, ADR 0112): `listening` (the
//! sources, declared like `providers`), `players` (`{ <id>: { program } }`,
//! `program` a `<program>/<path key>` reference resolved through the
//! package's files as a runner's is) and `hosts` (the DNS names an owner-placed
//! plugin may reach, in `plugin.nix`'s shape; refused in every other
//! package arriving through the plugin host until the security pass, ADR 0107 point 6).
use std::collections::BTreeMap;

use serde::Deserialize;

use super::{
    deserialize_optional_non_null, invalid_contribution, is_provider_id, is_provider_segment,
    plugin_record_id, PluginError, PluginRegistry,
};

/// `plugin-host/src/package.rs` MAX_HOSTS. korrid does not link the plugin
/// host, so the bound is repeated here, as `dev_plugins` repeats its others.
const MAX_HOSTS: usize = 128;

/// `listening.<id>`: `{ id?, title }`, as `providers.<id>` is.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListeningContribution {
    #[serde(default, deserialize_with = "deserialize_optional_non_null")]
    id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_non_null")]
    title: Option<String>,
}

/// `players.<id>`: `{ program }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlayerContribution {
    program: String,
}

/// One listening source: the id handlers receive as `sourceId`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListeningSourceRecord {
    pub id: String,
    pub title: String,
}

/// One declared player. `id` is `<plugin id>/<key>`; `program` is a key of
/// the plugin's own `files`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayerRecord {
    pub id: String,
    pub program: String,
    pub trusted: bool,
}

/// What one plugin contributes to listening, in key order.
#[derive(Clone, Debug, Default)]
pub(super) struct PluginListening {
    owner_placed: bool,
    sources: Vec<ListeningSourceRecord>,
    players: Vec<PlayerRecord>,
}

pub(super) fn normalize(
    plugin_id: &str,
    listening: BTreeMap<String, ListeningContribution>,
    hosts: &[String],
    credential_host: Option<&str>,
    owner_placed: bool,
    players: BTreeMap<String, PlayerContribution>,
) -> Result<PluginListening, PluginError> {
    validate_hosts(hosts).map_err(|reason| invalid_contribution("hosts", plugin_id, reason))?;
    if credential_host.is_some_and(|host| {
        !owner_placed
            || !hosts.iter().any(|h| h == host)
            || !matches!(url::Host::parse(host),Ok(url::Host::Domain(domain)) if domain==host)
    }) {
        return Err(invalid_contribution(
            "credentialHost",
            plugin_id,
            "must name one declared owner-placed host",
        ));
    }
    let mut sources = Vec::new();
    for (record_id, contribution) in listening {
        if !is_provider_id(&record_id) {
            return Err(invalid_contribution(
                "listening",
                &record_id,
                "map key is not a source id",
            ));
        }
        if contribution.id.as_ref().is_some_and(|id| *id != record_id) {
            return Err(invalid_contribution(
                "listening",
                &record_id,
                "record id does not match its map key",
            ));
        }
        let title = contribution
            .title
            .filter(|title| !title.trim().is_empty())
            .ok_or_else(|| {
                invalid_contribution("listening", &record_id, "a source needs a non-empty title")
            })?;
        sources.push(ListeningSourceRecord {
            id: record_id,
            title,
        });
    }
    let mut records = Vec::new();
    for (key, player) in players {
        if key.len() > 64 || !is_provider_segment(&key) {
            return Err(invalid_contribution("player", &key, "invalid player key"));
        }
        if !player.program.contains('/') || !super::dev::is_file_key(&player.program) {
            return Err(invalid_contribution(
                "player",
                &key,
                "program must be a <program>/<path key> reference",
            ));
        }
        records.push(PlayerRecord {
            trusted: owner_placed || plugin_id.starts_with("@korri:"),
            id: plugin_record_id(plugin_id, &key),
            program: player.program,
        });
    }
    Ok(PluginListening {
        owner_placed,
        sources,
        players: records,
    })
}

/// Exact lowercase DNS names of at least two labels: no wildcard, port,
/// scheme, trailing dot or IP literal (an all-numeric final label). The
/// plugin host's rule for `plugin.nix` hosts (`validate_hosts`).
pub(crate) fn validate_hosts(hosts: &[String]) -> Result<(), &'static str> {
    let valid = |host: &str| {
        let labels: Vec<_> = host.split('.').collect();
        host.len() <= 253
            && labels.len() >= 2
            && labels.iter().all(|label| {
                let bytes = label.as_bytes();
                !bytes.is_empty()
                    && bytes.len() <= 63
                    && bytes
                        .iter()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
                    && bytes[0] != b'-'
                    && bytes[bytes.len() - 1] != b'-'
            })
            && !labels[labels.len() - 1].bytes().all(|b| b.is_ascii_digit())
    };
    let distinct: std::collections::BTreeSet<_> = hosts.iter().collect();
    if hosts.len() > MAX_HOSTS || distinct.len() != hosts.len() || !hosts.iter().all(|h| valid(h)) {
        return Err("hosts must contain at most 128 distinct lowercase DNS names of at least two labels, with no wildcard, port, scheme, trailing dot or IP literal");
    }
    Ok(())
}

impl PluginRegistry {
    pub fn owner_placed(&self, id: &str) -> bool {
        self.plugins
            .get(id)
            .is_some_and(|p| p.listening.owner_placed)
    }
    /// Every enabled plugin's listening sources, in plugin id order, each
    /// with its owning plugin id. A source id a second plugin repeats is
    /// left out: the first plugin keeps it.
    pub fn listening_sources(&self) -> Vec<(&ListeningSourceRecord, &str)> {
        let mut seen = std::collections::BTreeSet::new();
        self.enabled_plugin_ids
            .iter()
            .filter_map(|id| self.plugins.get(id).map(|plugin| (id, plugin)))
            .flat_map(|(id, plugin)| {
                plugin
                    .listening
                    .sources
                    .iter()
                    .map(move |source| (source, id.as_str()))
            })
            .filter(|(source, _)| seen.insert(source.id.as_str()))
            .collect()
    }

    pub fn listening_source(&self, id: &str) -> Option<(&ListeningSourceRecord, &str)> {
        self.listening_sources()
            .into_iter()
            .find(|(source, _)| source.id == id)
    }

    /// The player listening plays through: the first enabled plugin's first
    /// player, in plugin id and key order (ADR 0112: the first that can).
    pub fn listening_player(&self) -> Option<&PlayerRecord> {
        self.enabled_plugin_ids
            .iter()
            .filter_map(|id| self.plugins.get(id))
            .find_map(|plugin| plugin.listening.players.first())
    }
}

#[cfg(test)]
#[path = "plugin_listening_tests.rs"]
mod tests;
