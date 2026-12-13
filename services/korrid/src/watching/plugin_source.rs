//! The production `Source`: each watching handler runs in request turns
//! (`media::turns`), with the plugin's settings as `settings.plugin`. A
//! request or stream header names the plugin's credentials as
//! `{credential:<name>}`.

use futures::future::BoxFuture;
use serde_json::json;

use super::source::*;
use crate::media::{
    problem::SourceError,
    release::{Resolved, Stream},
    turns::{self, input, offers, PluginSettings, Registry, Turns},
};
use crate::plugin_secrets::Credentials;

const MOVIE_FAMILY: &[&str] = &[MOVIES_LIST];
const SHOW_FAMILY: &[&str] = &[SHOWS_LIST, SEASONS_LIST, EPISODES_LIST];

pub struct PluginSource {
    pub(crate) turns: Turns,
}

/// The plugin that declares a watching source.
fn owner(registry: &crate::plugin::PluginRegistry, source_id: &str) -> Option<String> {
    registry
        .watching_source(source_id)
        .map(|(_, owner)| owner.to_owned())
}

/// A watching handler that throws `credentialUnauthorized` says so.
fn thrown_unauthorized(_: &crate::script::source::SourceSnapshot) -> bool {
    true
}

impl PluginSource {
    pub fn new(registry: Registry, credentials: Credentials, settings: PluginSettings) -> Self {
        Self {
            turns: Turns::new(
                registry,
                credentials,
                settings,
                "watching",
                owner,
                thrown_unauthorized,
            ),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_engine(
        registry: Registry,
        engine: crate::acquisition::DownloadEngine,
    ) -> Self {
        Self {
            turns: Turns::with_engine(registry, engine, "watching", owner, thrown_unauthorized),
        }
    }
}

fn paged(cursor: Option<String>) -> serde_json::Value {
    cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }))
}

impl Source for PluginSource {
    fn sources(&self) -> Vec<Offer> {
        let Some(registry) = self.turns.registry() else {
            return Vec::new();
        };
        registry
            .watching_sources()
            .into_iter()
            .filter_map(|(source, owner)| {
                let plugin = registry.plugin_source(owner).ok()?;
                Some(Offer {
                    id: source.id.clone(),
                    movies: offers(&plugin, MOVIE_FAMILY),
                    shows: offers(&plugin, SHOW_FAMILY),
                })
            })
            .filter(|offer| offer.movies || offer.shows)
            .collect()
    }

    fn movies(
        &self,
        source: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Movies, SourceError>> {
        self.turns.call(
            source,
            MOVIES_LIST,
            input(source, paged(cursor)),
            |page: &Movies| page.movies.iter().try_for_each(Movie::admit),
        )
    }

    fn shows(
        &self,
        source: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Shows, SourceError>> {
        self.turns.call(
            source,
            SHOWS_LIST,
            input(source, paged(cursor)),
            |page: &Shows| page.shows.iter().try_for_each(Show::admit),
        )
    }

    fn seasons(
        &self,
        source: &str,
        show_id: &str,
    ) -> BoxFuture<'static, Result<Vec<Season>, SourceError>> {
        let asked = show_id.to_owned();
        self.turns.call(
            source,
            SEASONS_LIST,
            input(source, json!({ "showId": show_id })),
            move |rows: &Vec<Season>| rows.iter().try_for_each(|row| row.admit(&asked)),
        )
    }

    fn episodes(
        &self,
        source: &str,
        show_id: &str,
    ) -> BoxFuture<'static, Result<Vec<Episode>, SourceError>> {
        let asked = show_id.to_owned();
        self.turns.call(
            source,
            EPISODES_LIST,
            input(source, json!({ "showId": show_id })),
            move |rows: &Vec<Episode>| rows.iter().try_for_each(|row| row.admit(Some(&asked))),
        )
    }

    fn resume(&self, source: &str) -> BoxFuture<'static, Result<Vec<Item>, SourceError>> {
        self.turns.call(
            source,
            RESUME_LIST,
            input(source, json!({})),
            |rows: &Vec<Item>| rows.iter().try_for_each(Item::admit),
        )
    }

    fn resolve_stream(
        &self,
        source: &str,
        release_id: &str,
    ) -> BoxFuture<'static, Result<Resolved, SourceError>> {
        self.turns.call_with(
            source,
            RELEASE_RESOLVE_STREAM,
            input(source, json!({ "releaseId": release_id })),
            |stream: Stream, context| {
                stream.admit()?;
                let headers = turns::credential_headers(stream.headers.as_ref(), context)?;
                Ok(Resolved { stream, headers })
            },
        )
    }

    fn report(&self, source: &str, report: Report) -> BoxFuture<'static, Result<(), SourceError>> {
        // The result is JSON `null`, as listening's (ADR 0113): `()`.
        self.turns
            .call(source, PLAYBACK_REPORT, input(source, report), |_: &()| {
                Ok(())
            })
    }

    fn set_played(
        &self,
        source: &str,
        item_id: &str,
        played: bool,
    ) -> BoxFuture<'static, Result<(), SourceError>> {
        self.turns.call(
            source,
            PLAYED_SET,
            input(source, json!({ "itemId": item_id, "played": played })),
            |_: &()| Ok(()),
        )
    }

    fn search(&self, source: &str, text: &str) -> BoxFuture<'static, Result<Found, SourceError>> {
        self.turns.call(
            source,
            SEARCH,
            input(source, json!({ "text": text })),
            Found::admit,
        )
    }
}

#[cfg(test)]
#[path = "plugin_source_tests.rs"]
mod tests;
