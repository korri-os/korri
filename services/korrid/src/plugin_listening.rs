//! Listening's and watching's plugin exports (ADR 0113, ADR 0112, ADR 0123):
//! `listening` and `watching` (the sources, declared like `providers`),
//! `players` (`{ <id>: { program, video? } }`, `program` a `<program>/<path
//! key>` reference resolved through the package's files as a runner's is;
//! `video: true` for a player that draws video) and `hosts` (the DNS names an owner-placed
//! plugin may reach, in `plugin.nix`'s shape; refused in every other
//! package arriving through the plugin host until the security pass, ADR 0107 point 6).
use std::collections::BTreeMap;

use serde::Deserialize;

use super::{
    deserialize_optional_non_null, invalid_contribution, is_provider_id, is_provider_segment,
    plugin_record_id, PluginError, PluginRegistry,
};

/// `listening.<id>`: `{ id?, title }`, as `providers.<id>` is.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ListeningContribution {
    #[serde(default, deserialize_with = "deserialize_optional_non_null")]
    id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_non_null")]
    title: Option<String>,
}

/// `players.<id>`: `{ program, video? }` (ADR 0123: a video player says so).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlayerContribution {
    program: String,
    #[serde(default)]
    video: bool,
}

/// One listening or watching source: the id handlers receive as `sourceId`.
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
    /// The player draws video: watching plays through it (ADR 0123).
    pub video: bool,
}

/// What one plugin contributes to listening and watching, in key order.
#[derive(Clone, Debug, Default)]
pub(super) struct PluginListening {
    owner_placed: bool,
    sources: Vec<ListeningSourceRecord>,
    watching: Vec<ListeningSourceRecord>,
    players: Vec<PlayerRecord>,
}

/// `listening` or `watching` sources, admitted alike.
fn sources(
    export: &'static str,
    declared: BTreeMap<String, ListeningContribution>,
) -> Result<Vec<ListeningSourceRecord>, PluginError> {
    let mut sources = Vec::new();
    for (record_id, contribution) in declared {
        if !is_provider_id(&record_id) {
            return Err(invalid_contribution(
                export,
                &record_id,
                "map key is not a source id",
            ));
        }
        if contribution.id.as_ref().is_some_and(|id| *id != record_id) {
            return Err(invalid_contribution(
                export,
                &record_id,
                "record id does not match its map key",
            ));
        }
        let title = contribution
            .title
            .filter(|title| !title.trim().is_empty())
            .ok_or_else(|| {
                invalid_contribution(export, &record_id, "a source needs a non-empty title")
            })?;
        sources.push(ListeningSourceRecord {
            id: record_id,
            title,
        });
    }
    Ok(sources)
}

pub(super) fn normalize(
    plugin_id: &str,
    (listening, watching): (
        BTreeMap<String, ListeningContribution>,
        BTreeMap<String, ListeningContribution>,
    ),
    owner_placed: bool,
    players: BTreeMap<String, PlayerContribution>,
) -> Result<PluginListening, PluginError> {
    let sources_ = sources("listening", listening)?;
    let watching = sources("watching", watching)?;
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
            video: player.video,
        });
    }
    Ok(PluginListening {
        owner_placed,
        sources: sources_,
        watching,
        players: records,
    })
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
        self.sources_of(|plugin| &plugin.listening.sources)
    }

    /// Every enabled plugin's watching sources, as `listening_sources`.
    pub fn watching_sources(&self) -> Vec<(&ListeningSourceRecord, &str)> {
        self.sources_of(|plugin| &plugin.listening.watching)
    }

    pub fn watching_source(&self, id: &str) -> Option<(&ListeningSourceRecord, &str)> {
        self.watching_sources()
            .into_iter()
            .find(|(source, _)| source.id == id)
    }

    /// Whether an enabled plugin declares listening or watching sources.
    pub fn declares_sources(&self, plugin_id: &str) -> bool {
        self.enabled_plugin_ids.iter().any(|id| id == plugin_id)
            && self.plugins.get(plugin_id).is_some_and(|plugin| {
                !plugin.listening.sources.is_empty() || !plugin.listening.watching.is_empty()
            })
    }

    fn sources_of<'a>(
        &'a self,
        declared: impl Fn(&'a super::Plugin) -> &'a Vec<ListeningSourceRecord>,
    ) -> Vec<(&'a ListeningSourceRecord, &'a str)> {
        let mut seen = std::collections::BTreeSet::new();
        self.enabled_plugin_ids
            .iter()
            .filter_map(|id| self.plugins.get(id).map(|plugin| (id, plugin)))
            .flat_map(|(id, plugin)| {
                declared(plugin)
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
    /// audio player, in plugin id and key order (ADR 0112: the first that
    /// can; ADR 0123: a player without `video` is an audio player).
    pub fn listening_player(&self) -> Option<&PlayerRecord> {
        self.player(false)
    }

    /// The player watching plays through: the first video player.
    pub fn watching_player(&self) -> Option<&PlayerRecord> {
        self.player(true)
    }

    fn player(&self, video: bool) -> Option<&PlayerRecord> {
        self.enabled_plugin_ids
            .iter()
            .filter_map(|id| self.plugins.get(id))
            .find_map(|plugin| plugin.listening.players.iter().find(|p| p.video == video))
    }
}

#[cfg(test)]
#[path = "plugin_listening_tests.rs"]
mod tests;
