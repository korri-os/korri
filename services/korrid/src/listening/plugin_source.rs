//! The production `Source`: each listening handler runs in request turns
//! (ADR 0016, `acquisition::turns::run`). Listening turns of an owner-placed
//! plugin may reach private and tailnet addresses (ADR 0113, build details;
//! ADR 0117: no host allow-list). A request or stream header names the
//! plugin's credentials as `{credential:<name>}`.

use super::{music::*, problem::SourceError, source::Resolved};
use crate::plugin_secrets::Credentials;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::Serialize;

use super::source::{
    Episode, Podcast, Report, Source, Stream, EPISODES_LIST, PLAYBACK_REPORT, PODCASTS_LIST,
    RELEASE_RESOLVE_STREAM,
};
use crate::acquisition::{
    turns::{self, PluginHttpResponse, ProviderContext, ProviderError},
    DownloadEngine,
};
use crate::plugin::PluginRegistry;

/// The device's plugin registry, read when a source is asked.
pub type Registry = Arc<dyn Fn() -> Option<PluginRegistry> + Send + Sync>;

pub struct PluginSource {
    registry: Registry,
    engine: DownloadEngine,
    public: DownloadEngine,
    credentials: Credentials,
}

impl PluginSource {
    pub fn new(registry: Registry, credentials: Credentials) -> Self {
        Self {
            registry,
            credentials,
            // ADR 0113: listening turns may post JSON; acquisition may not.
            engine: listening_turns(DownloadEngine::for_private_network()),
            public: listening_turns(DownloadEngine::default()),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_engine(registry: Registry, engine: DownloadEngine) -> Self {
        let engine = listening_turns(engine);
        Self {
            registry,
            engine: engine.clone(),
            public: engine,
            credentials: std::sync::Arc::new(crate::plugin_secrets::MemoryCredentials::default()),
        }
    }

    /// The source's plugin and the engine its turns use. Reading the
    /// registry evaluates plugins: it runs off the async threads.
    fn context(
        registry: &Registry,
        credentials: &Credentials,
        source_id: &str,
        private: DownloadEngine,
        public: DownloadEngine,
    ) -> Result<(ProviderContext, DownloadEngine), SourceError> {
        let registry = registry().ok_or(SourceError::Unreachable)?;
        let (_, owner) = registry
            .listening_source(source_id)
            .ok_or_else(|| SourceError::Failed(format!("no listening source {source_id}")))?;
        let source = registry
            .plugin_source(owner)
            .map_err(|error| SourceError::Failed(error.to_string()))?;
        let owner_placed = registry.owner_placed(owner);
        let context = ProviderContext {
            provider_id: source_id.to_owned(),
            plugin_id: owner.to_owned(),
            source: Arc::new(source),
            credentials: credentials.clone(),
        };
        Ok((context, if owner_placed { private } else { public }))
    }

    fn call<I, T>(
        &self,
        source_id: &str,
        operation: &'static str,
        input: I,
        admit: impl FnOnce(&T) -> Result<(), SourceError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, SourceError>>
    where
        I: Fn(Vec<PluginHttpResponse>) -> serde_json::Result<String> + Send + Sync + 'static,
        T: serde::de::DeserializeOwned + Send + 'static,
    {
        self.call_with(source_id, operation, input, move |value, _| {
            admit(&value)?;
            Ok(value)
        })
    }

    fn call_with<I, T, R>(
        &self,
        source_id: &str,
        operation: &'static str,
        input: I,
        finish: impl FnOnce(T, &ProviderContext) -> Result<R, SourceError> + Send + 'static,
    ) -> BoxFuture<'static, Result<R, SourceError>>
    where
        I: Fn(Vec<PluginHttpResponse>) -> serde_json::Result<String> + Send + Sync + 'static,
        T: serde::de::DeserializeOwned + Send + 'static,
        R: Send + 'static,
    {
        let credentials = self.credentials.clone();
        let (registry, private, public) = (
            self.registry.clone(),
            self.engine.clone(),
            self.public.clone(),
        );
        let source_id = source_id.to_owned();
        Box::pin(async move {
            let (context, engine) = tokio::task::spawn_blocking(move || {
                Self::context(&registry, &credentials, &source_id, private, public)
            })
            .await
            .map_err(|_| SourceError::Unreachable)??;
            let result = turns::run(&engine, &context, operation, input, turns::decode_turn::<T>)
                .await
                .map_err(|error| match error {
                    ProviderError::Unauthorized => SourceError::CredentialUnauthorized,
                    ProviderError::CredentialMissing { .. } => SourceError::CredentialMissing,
                    ProviderError::Failed(ref why)
                        if why == &format!("plugin {operation} failed: credentialUnauthorized")
                            && offers(&context.source, MUSIC) =>
                    {
                        SourceError::CredentialUnauthorized
                    }
                    ProviderError::Unreachable(_) => SourceError::Unreachable,
                    other => SourceError::Failed(format!("{operation}: {other:?}")),
                })?;
            finish(result, &context)
        })
    }
}

/// What listening turns may do that acquisition turns may not (ADR 0113):
/// post JSON, and take a response as large as a handler input.
fn listening_turns(engine: DownloadEngine) -> DownloadEngine {
    engine
        .with_listening_turns()
        .with_text_limit(turns::MAX_INPUT_BYTES as u64)
}

/// Every handler input: the source id, the operation's fields, and the
/// responses so far.
fn input<F: Serialize + Clone + Send + Sync + 'static>(
    source_id: &str,
    fields: F,
) -> impl Fn(Vec<PluginHttpResponse>) -> serde_json::Result<String> + Send + Sync + 'static {
    let source_id = source_id.to_owned();
    move |responses| {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Input<'a, F> {
            source_id: &'a str,
            #[serde(flatten)]
            fields: &'a F,
            responses: Vec<PluginHttpResponse>,
        }
        serde_json::to_string(&Input {
            source_id: &source_id,
            fields: &fields,
            responses,
        })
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
fn offers(source: &crate::script::source::SourceSnapshot, family: &[&str]) -> bool {
    family
        .iter()
        .all(|op| crate::script::has_plugin_operation_snapshot(source, op) == Ok(true))
}
impl PluginSource {
    fn family(&self, family: &[&str]) -> Vec<String> {
        let Some(registry) = (self.registry)() else {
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
                    super::media::text(&row.track_id, "trackId")?;
                    if let Some(id) = &row.album_id {
                        super::media::text(id, "albumId")?;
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
        self.call_with(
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
                // ADR 0117: the player gets the stream's headers with the
                // plugin's credentials in place; the plugin never does.
                let headers = stream
                    .headers
                    .as_ref()
                    .map(|headers| {
                        headers
                            .iter()
                            .map(|(name, value)| {
                                crate::plugin_secrets::substitute(
                                    value,
                                    &ctx.plugin_id,
                                    &*ctx.credentials,
                                )
                                .map(|(value, _)| (name.clone(), value))
                                .map_err(|error| match error {
                                    crate::plugin_secrets::PluginSecretError::Missing(_) => {
                                        SourceError::CredentialMissing
                                    }
                                    crate::plugin_secrets::PluginSecretError::Storage => {
                                        SourceError::Unreachable
                                    }
                                    error => SourceError::Failed(error.to_string()),
                                })
                            })
                            .collect::<Result<std::collections::BTreeMap<_, _>, _>>()
                    })
                    .transpose()?;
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
