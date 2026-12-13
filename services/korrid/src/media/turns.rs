//! A source's handlers run in request turns (ADR 0016,
//! `acquisition::turns::run`), for listening and watching alike. Turns of an
//! owner-placed plugin may reach private and tailnet addresses (ADR 0113,
//! build details; ADR 0117: no host allow-list). A request or stream header
//! names the plugin's credentials as `{credential:<name>}`.

use std::{collections::BTreeMap, sync::Arc};

use futures::future::BoxFuture;
use serde::Serialize;

use super::problem::SourceError;
use crate::acquisition::{
    turns::{self, PluginHttpResponse, ProviderContext, ProviderError},
    DownloadEngine,
};
use crate::plugin::PluginRegistry;
use crate::plugin_secrets::Credentials;
use crate::script::source::SourceSnapshot;

/// The device's plugin registry, read when a source is asked.
pub type Registry = Arc<dyn Fn() -> Option<PluginRegistry> + Send + Sync>;

/// The plugin that owns a source id, or none when no enabled plugin
/// declares it for this session.
pub type Owner = fn(&PluginRegistry, &str) -> Option<String>;

/// A plugin's own settings at the device place (ADR 0123): every handler
/// input carries them as `settings.plugin`.
pub type PluginSettings = Arc<dyn Fn(&str) -> serde_json::Value + Send + Sync>;

/// Whether a handler's thrown `credentialUnauthorized` reads as a refused
/// credential for this plugin (ADR 0114: the music family throws it).
pub type ThrownUnauthorized = fn(&SourceSnapshot) -> bool;

/// One session's way into its sources' handlers.
pub struct Turns {
    registry: Registry,
    engine: DownloadEngine,
    public: DownloadEngine,
    pub(crate) credentials: Credentials,
    pub(crate) settings: PluginSettings,
    owner: Owner,
    /// The session's word, for the log: `listening` or `watching`.
    session: &'static str,
    thrown_unauthorized: ThrownUnauthorized,
}

impl Turns {
    pub fn new(
        registry: Registry,
        credentials: Credentials,
        settings: PluginSettings,
        session: &'static str,
        owner: Owner,
        thrown_unauthorized: ThrownUnauthorized,
    ) -> Self {
        Self {
            registry,
            credentials,
            settings,
            // ADR 0113: these turns may post JSON; acquisition's may not.
            engine: media_turns(DownloadEngine::for_private_network()),
            public: media_turns(DownloadEngine::default()),
            owner,
            session,
            thrown_unauthorized,
        }
    }

    /// Turns on one engine for public and private plugins, without
    /// credentials (tests).
    #[cfg(test)]
    pub(crate) fn with_engine(
        registry: Registry,
        engine: DownloadEngine,
        session: &'static str,
        owner: Owner,
        thrown_unauthorized: ThrownUnauthorized,
    ) -> Self {
        let engine = media_turns(engine);
        Self {
            registry,
            engine: engine.clone(),
            public: engine,
            credentials: Arc::new(crate::plugin_secrets::MemoryCredentials::default()),
            settings: Arc::new(|_| serde_json::json!({})),
            owner,
            session,
            thrown_unauthorized,
        }
    }

    pub fn registry(&self) -> Option<PluginRegistry> {
        (self.registry)()
    }

    /// The source's plugin and the engine its turns use (tests).
    #[cfg(test)]
    pub(crate) fn context(
        &self,
        source_id: &str,
        private: DownloadEngine,
        public: DownloadEngine,
    ) -> Result<(ProviderContext, DownloadEngine), SourceError> {
        context(
            &self.registry,
            &self.credentials,
            self.owner,
            self.session,
            source_id,
            private,
            public,
        )
    }

    /// Run `operation` of `source_id`'s plugin and admit its result.
    pub fn call<I, T>(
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

    /// Run `operation` and finish its result with the plugin's context.
    pub(crate) fn call_with<I, T, R>(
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
        let (credentials, settings) = (self.credentials.clone(), self.settings.clone());
        let (registry, private, public) = (
            self.registry.clone(),
            self.engine.clone(),
            self.public.clone(),
        );
        let (owner, session, thrown) = (self.owner, self.session, self.thrown_unauthorized);
        let source_id = source_id.to_owned();
        Box::pin(async move {
            let (context, engine, settings) = tokio::task::spawn_blocking(move || {
                let (context, engine) = context(
                    &registry,
                    &credentials,
                    owner,
                    session,
                    &source_id,
                    private,
                    public,
                )?;
                let plugin = settings(&context.plugin_id);
                Ok::<_, SourceError>((context, engine, plugin))
            })
            .await
            .map_err(|_| SourceError::Unreachable)??;
            let input = with_settings(input, settings);
            let result = turns::run(&engine, &context, operation, input, turns::decode_turn::<T>)
                .await
                .map_err(|error| match error {
                    ProviderError::Unauthorized => SourceError::CredentialUnauthorized,
                    ProviderError::CredentialMissing { .. } => SourceError::CredentialMissing,
                    ProviderError::Failed(ref why)
                        if why == &format!("plugin {operation} failed: credentialUnauthorized")
                            && thrown(&context.source) =>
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

/// The source's plugin and the engine its turns use. Reading the registry
/// evaluates plugins: it runs off the async threads.
fn context(
    registry: &Registry,
    credentials: &Credentials,
    owner: Owner,
    session: &str,
    source_id: &str,
    private: DownloadEngine,
    public: DownloadEngine,
) -> Result<(ProviderContext, DownloadEngine), SourceError> {
    let registry = registry().ok_or(SourceError::Unreachable)?;
    let plugin = owner(&registry, source_id)
        .ok_or_else(|| SourceError::Failed(format!("no {session} source {source_id}")))?;
    let source = registry
        .plugin_source(&plugin)
        .map_err(|error| SourceError::Failed(error.to_string()))?;
    let owner_placed = registry.owner_placed(&plugin);
    let context = ProviderContext {
        provider_id: source_id.to_owned(),
        plugin_id: plugin,
        source: Arc::new(source),
        credentials: credentials.clone(),
    };
    Ok((context, if owner_placed { private } else { public }))
}

/// What a session's turns may do that acquisition turns may not (ADR 0113):
/// post JSON, and take a response as large as a handler input.
fn media_turns(engine: DownloadEngine) -> DownloadEngine {
    engine
        .with_listening_turns()
        .with_text_limit(turns::MAX_INPUT_BYTES as u64)
}

/// Every handler input: the source id, the operation's fields, and the
/// responses so far.
pub fn input<F: Serialize + Clone + Send + Sync + 'static>(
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

/// Every input also carries the plugin's own settings as `settings.plugin`.
fn with_settings<I>(
    input: I,
    plugin: serde_json::Value,
) -> impl Fn(Vec<PluginHttpResponse>) -> serde_json::Result<String> + Send + Sync + 'static
where
    I: Fn(Vec<PluginHttpResponse>) -> serde_json::Result<String> + Send + Sync + 'static,
{
    move |responses| {
        let mut value: serde_json::Value = serde_json::from_str(&input(responses)?)?;
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "settings".into(),
                serde_json::json!({ "plugin": plugin.clone() }),
            );
        }
        serde_json::to_string(&value)
    }
}

/// ADR 0117: the player gets the stream's headers with the plugin's
/// credentials in place; the plugin never does.
pub(crate) fn credential_headers(
    headers: Option<&BTreeMap<String, String>>,
    context: &ProviderContext,
) -> Result<Option<BTreeMap<String, String>>, SourceError> {
    use crate::plugin_secrets::PluginSecretError;
    headers
        .map(|headers| {
            headers
                .iter()
                .map(|(name, value)| {
                    crate::plugin_secrets::substitute(
                        value,
                        &context.plugin_id,
                        &*context.credentials,
                    )
                    .map(|(value, _)| (name.clone(), value))
                    .map_err(|error| match error {
                        PluginSecretError::Missing(_) => SourceError::CredentialMissing,
                        PluginSecretError::Storage => SourceError::Unreachable,
                        error => SourceError::Failed(error.to_string()),
                    })
                })
                .collect::<Result<BTreeMap<_, _>, _>>()
        })
        .transpose()
}

/// Whether a plugin has every handler of a family.
pub fn offers(source: &SourceSnapshot, family: &[&str]) -> bool {
    family
        .iter()
        .all(|op| crate::script::has_plugin_operation_snapshot(source, op) == Ok(true))
}
