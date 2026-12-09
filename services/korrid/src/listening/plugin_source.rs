//! The production `Source`: each listening handler runs in request turns
//! (ADR 0016, `acquisition::turns::run`) with the owning plugin's declared
//! hosts. Listening turns of a `@dev` plugin may reach private and tailnet
//! addresses, through those DNS names only (ADR 0113, build details).

use std::sync::Arc;

use futures::future::BoxFuture;
use serde::Serialize;

use super::source::{
    Episode, Podcast, Report, Source, SourceError, Stream, EPISODES_LIST, PLAYBACK_REPORT,
    PODCASTS_LIST, RELEASE_RESOLVE_STREAM,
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
}

impl PluginSource {
    pub fn new(registry: Registry) -> Self {
        Self {
            registry,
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
        }
    }

    /// The source's plugin, its hosts and the engine its turns use. Reading
    /// the registry evaluates plugins: it runs off the async threads.
    fn context(
        registry: &Registry,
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
        let dev = owner
            .split_once(':')
            .is_some_and(|(namespace, _)| namespace == crate::dev_plugins::NAMESPACE);
        let context = ProviderContext {
            provider_id: source_id.to_owned(),
            source: Arc::new(source),
            hosts: Arc::new(registry.plugin_hosts(owner).to_vec()),
            credential: None,
        };
        Ok((context, if dev { private } else { public }))
    }

    fn call<I, T>(
        &self,
        source_id: &str,
        operation: &'static str,
        input: I,
        admit: impl FnOnce(&T, &[String]) -> Result<(), SourceError> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, SourceError>>
    where
        I: Fn(Vec<PluginHttpResponse>) -> serde_json::Result<String> + Send + Sync + 'static,
        T: serde::de::DeserializeOwned + Send + 'static,
    {
        let (registry, private, public) = (
            self.registry.clone(),
            self.engine.clone(),
            self.public.clone(),
        );
        let source_id = source_id.to_owned();
        Box::pin(async move {
            let (context, engine) = tokio::task::spawn_blocking(move || {
                Self::context(&registry, &source_id, private, public)
            })
            .await
            .map_err(|_| SourceError::Unreachable)??;
            let result = turns::run(&engine, &context, operation, input, turns::decode_turn::<T>)
                .await
                .map_err(|error| match error {
                    ProviderError::Unreachable(_) => SourceError::Unreachable,
                    other => SourceError::Failed(format!("{operation}: {other:?}")),
                })?;
            admit(&result, &context.hosts)?;
            Ok(result)
        })
    }
}

/// What listening turns may do that acquisition turns may not (ADR 0113):
/// post JSON, and take a response as large as a handler input.
fn listening_turns(engine: DownloadEngine) -> DownloadEngine {
    engine
        .with_json_bodies()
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

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportFields {
    episode_id: String,
    seconds: f64,
    played: bool,
    device_name: String,
}

impl Source for PluginSource {
    fn sources(&self) -> Vec<String> {
        (self.registry)()
            .map(|registry| {
                registry
                    .listening_sources()
                    .into_iter()
                    .map(|(source, _)| source.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn podcasts(&self, source_id: &str) -> BoxFuture<'static, Result<Vec<Podcast>, SourceError>> {
        self.call(
            source_id,
            PODCASTS_LIST,
            input(source_id, NoFields {}),
            |podcasts: &Vec<Podcast>, _| podcasts.iter().try_for_each(Podcast::admit),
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
            move |episodes: &Vec<Episode>, _| {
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
    ) -> BoxFuture<'static, Result<Stream, SourceError>> {
        self.call(
            source_id,
            RELEASE_RESOLVE_STREAM,
            input(
                source_id,
                StreamFields {
                    release_id: release_id.to_owned(),
                },
            ),
            |stream: &Stream, hosts| stream.admit(hosts),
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
            input(
                source_id,
                ReportFields {
                    episode_id: report.episode_id,
                    seconds: report.seconds,
                    played: report.played,
                    device_name: report.device_name,
                },
            ),
            |_: &(), _| Ok(()),
        )
    }
}

#[cfg(test)]
#[path = "plugin_source_tests.rs"]
mod tests;
