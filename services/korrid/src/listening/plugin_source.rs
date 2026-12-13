//! The production `Source`: each listening handler runs in request turns
//! (`media::turns`). A request or stream header names the plugin's
//! credentials as `{credential:<name>}`.

use super::{music::*, source::Resolved};
use crate::media::turns::PluginSettings;
use crate::media::{
    problem::SourceError,
    turns::{self, input, offers, Turns},
};
use crate::plugin_secrets::Credentials;

use futures::future::BoxFuture;
use serde::Serialize;

use super::source::{
    Episode, Podcast, Report, Source, Stream, EPISODES_LIST, PLAYBACK_REPORT, PODCASTS_LIST,
    RELEASE_RESOLVE_STREAM,
};
pub use crate::media::turns::Registry;

pub struct PluginSource {
    pub(crate) turns: Turns,
}

/// The plugin that declares a listening source.
fn owner(registry: &crate::plugin::PluginRegistry, source_id: &str) -> Option<String> {
    registry
        .listening_source(source_id)
        .map(|(_, owner)| owner.to_owned())
}

/// A music handler throws `credentialUnauthorized` (ADR 0114).
fn thrown_unauthorized(source: &crate::script::source::SourceSnapshot) -> bool {
    offers(source, MUSIC)
}

impl PluginSource {
    pub fn new(registry: Registry, credentials: Credentials, settings: PluginSettings) -> Self {
        Self {
            turns: Turns::new(
                registry,
                credentials,
                settings,
                "listening",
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
            turns: Turns::with_engine(registry, engine, "listening", owner, thrown_unauthorized),
        }
    }

    fn call<I, T>(
        &self,
        source_id: &str,
        operation: &'static str,
        input: I,
        admit: impl FnOnce(&T) -> Result<(), SourceError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, SourceError>>
    where
        I: Fn(Vec<crate::acquisition::turns::PluginHttpResponse>) -> serde_json::Result<String>
            + Send
            + Sync
            + 'static,
        T: serde::de::DeserializeOwned + Send + 'static,
    {
        self.turns.call(source_id, operation, input, admit)
    }
}

#[derive(Clone, Serialize)]
struct NoFields {}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EpisodesFields {
    podcast_id: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StreamFields {
    release_id: String,
}

const PODCAST: &[&str] = &[PODCASTS_LIST, EPISODES_LIST];
const MUSIC: &[&str] = &["albums.list", "tracks.list", "history.list"];
impl PluginSource {
    fn family(&self, family: &[&str]) -> Vec<String> {
        let Some(registry) = self.turns.registry() else {
            return Vec::new();
        };
        registry
            .listening_sources()
            .into_iter()
            .filter(|(_, owner)| {
                registry
                    .plugin_source(owner)
                    .is_ok_and(|s| offers(&s, family))
            })
            .map(|(s, _)| s.id.clone())
            .collect()
    }
}

impl Source for PluginSource {
    fn sources(&self) -> Vec<String> {
        self.family(PODCAST)
    }
    fn music_sources(&self) -> Vec<String> {
        self.family(MUSIC)
    }
    fn albums(
        &self,
        id: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Albums, SourceError>> {
        let fields = cursor.map_or_else(
            || serde_json::json!({}),
            |cursor| serde_json::json!({"cursor":cursor}),
        );
        self.call(id, "albums.list", input(id, fields), |page: &Albums| {
            page.albums.iter().try_for_each(Album::admit)
        })
    }
    fn tracks(
        &self,
        id: &str,
        album: &Album,
    ) -> BoxFuture<'static, Result<Vec<Track>, SourceError>> {
        let fields =
            serde_json::json!({"albumId":album.id,"artist":album.artist,"title":album.title});
        let parent = album.id.clone();
        let count = album.track_count;
        self.call(
            id,
            "tracks.list",
            input(id, fields),
            move |rows: &Vec<Track>| {
                if rows.len() != count as usize {
                    return Err(SourceError::Failed(
                        "track list no longer matches album".into(),
                    ));
                }
                rows.iter().try_for_each(|t| t.admit(&parent))
            },
        )
    }
    fn history(&self, id: &str) -> BoxFuture<'static, Result<Vec<HistoryRow>, SourceError>> {
        self.call(
            id,
            "history.list",
            input(id, NoFields {}),
            |rows: &Vec<HistoryRow>| {
                rows.iter().try_for_each(|row| {
                    crate::media::release::text(&row.track_id, "trackId")?;
                    if let Some(id) = &row.album_id {
                        crate::media::release::text(id, "albumId")?;
                    }
                    Ok(())
                })
            },
        )
    }
    fn report_track(
        &self,
        id: &str,
        event: TrackEvent,
    ) -> BoxFuture<'static, Result<(), SourceError>> {
        self.call(id, PLAYBACK_REPORT, input(id, event), |_: &()| Ok(()))
    }
    fn podcasts(&self, source_id: &str) -> BoxFuture<'static, Result<Vec<Podcast>, SourceError>> {
        self.call(
            source_id,
            PODCASTS_LIST,
            input(source_id, NoFields {}),
            |podcasts: &Vec<Podcast>| podcasts.iter().try_for_each(Podcast::admit),
        )
    }

    fn episodes(
        &self,
        source_id: &str,
        podcast_id: &str,
    ) -> BoxFuture<'static, Result<Vec<Episode>, SourceError>> {
        let asked = podcast_id.to_owned();
        self.call(
            source_id,
            EPISODES_LIST,
            input(
                source_id,
                EpisodesFields {
                    podcast_id: podcast_id.to_owned(),
                },
            ),
            move |episodes: &Vec<Episode>| {
                episodes
                    .iter()
                    .try_for_each(|episode| episode.admit(&asked))
            },
        )
    }

    fn resolve_stream(
        &self,
        source_id: &str,
        release_id: &str,
    ) -> BoxFuture<'static, Result<Resolved, SourceError>> {
        self.turns.call_with(
            source_id,
            RELEASE_RESOLVE_STREAM,
            input(
                source_id,
                StreamFields {
                    release_id: release_id.to_owned(),
                },
            ),
            |stream: Stream, ctx| {
                stream.admit()?;
                let headers = turns::credential_headers(stream.headers.as_ref(), ctx)?;
                Ok(Resolved { stream, headers })
            },
        )
    }

    fn report(
        &self,
        source_id: &str,
        report: Report,
    ) -> BoxFuture<'static, Result<(), SourceError>> {
        // The result is JSON `null` (ADR 0113, build details): `()`.
        self.call(
            source_id,
            PLAYBACK_REPORT,
            input(source_id, report),
            |_: &()| Ok(()),
        )
    }
}

#[cfg(test)]
#[path = "plugin_source_tests.rs"]
mod tests;
