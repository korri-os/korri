//! What a listening source gives (ADR 0113, proposal B): podcasts, a
//! podcast's episodes, a release's stream, and the report of playback. The
//! wire shapes are the four handlers' results; `Source` is the seam the
//! session reads through, so tests answer without a plugin.

use super::music::{Album, Albums, HistoryRow, Track, TrackEvent};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};

pub const PODCASTS_LIST: &str = "podcasts.list";
pub const EPISODES_LIST: &str = "episodes.list";
pub const RELEASE_RESOLVE_STREAM: &str = "release.resolve-stream";
pub const PLAYBACK_REPORT: &str = "playback.report";

/// An id or a title longer than this is an invalid output.
const MAX_TEXT_CHARS: usize = 2048;

/// `podcasts.list` result entry.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Podcast {
    pub id: String,
    pub title: String,
    /// The plugin makes it absolute from its base address. Slice 1 shows no
    /// cover (ADR 0113, build details), so korrid only checks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    pub episode_count: u32,
}

/// `episodes.list` result entry.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Episode {
    pub id: String,
    pub podcast_id: String,
    pub title: String,
    /// RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    pub releases: Vec<Release>,
}

/// Ossicle's `RpcPosition`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Position {
    pub seconds: f64,
    pub played: bool,
    pub revision: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Release {
    pub id: String,
    /// ADR 0093: audio or video. Slice 1 plays audio only, so it is `true`.
    pub audio: bool,
    pub format: ReleaseFormat,
}

/// ADR 0106: `{ "known": "<MIME>" }`, or `"atFetch"` when the format is
/// chosen when the stream resolves.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum ReleaseFormat {
    Known(String),
    AtFetch,
}

/// `release.resolve-stream` result.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stream {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

/// `playback.report` input fields beside `sourceId` and `responses`.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub episode_id: String,
    pub seconds: f64,
    pub played: bool,
    pub device_name: String,
}

/// Why a source gave nothing. A surface says either as "the source did not
/// answer" (ADR 0113 build: failures are `SourceUnreachable`).
#[derive(Clone, Debug, PartialEq)]
pub enum SourceError {
    Unreachable,
    CredentialMissing,
    CredentialUnauthorized,
    /// The plugin threw, or gave an output korrid refuses. The text is for
    /// the log only.
    Failed(String),
}

/// The device's listening sources, read through their plugins.
pub trait Source: Send + Sync {
    /// The registered source ids, in plugin id order.
    fn sources(&self) -> Vec<String>;
    fn music_sources(&self) -> Vec<String>;
    fn albums(
        &self,
        source: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Albums, SourceError>>;
    fn tracks(
        &self,
        source: &str,
        album: &Album,
    ) -> BoxFuture<'static, Result<Vec<Track>, SourceError>>;
    fn history(&self, source: &str) -> BoxFuture<'static, Result<Vec<HistoryRow>, SourceError>>;
    fn report_track(
        &self,
        source: &str,
        event: TrackEvent,
    ) -> BoxFuture<'static, Result<(), SourceError>>;
    fn podcasts(&self, source_id: &str) -> BoxFuture<'static, Result<Vec<Podcast>, SourceError>>;
    fn episodes(
        &self,
        source_id: &str,
        podcast_id: &str,
    ) -> BoxFuture<'static, Result<Vec<Episode>, SourceError>>;
    fn resolve_stream(
        &self,
        source_id: &str,
        release_id: &str,
    ) -> BoxFuture<'static, Result<Resolved, SourceError>>;
    fn report(
        &self,
        source_id: &str,
        report: Report,
    ) -> BoxFuture<'static, Result<(), SourceError>>;
}

/// Admitted stream and its private authorization, derived together from one owner.
#[derive(Debug)]
pub struct Resolved {
    pub stream: Stream,
    pub authorization: Option<reqwest::header::HeaderValue>,
}

pub(super) fn text(value: &str, what: &str) -> Result<(), SourceError> {
    let count = value.chars().count();
    if count == 0 || count > MAX_TEXT_CHARS || value.chars().any(char::is_control) {
        return Err(SourceError::Failed(format!(
            "{what} must be 1 to {MAX_TEXT_CHARS} characters without control characters"
        )));
    }
    Ok(())
}

pub(super) fn seconds(value: f64, what: &str) -> Result<(), SourceError> {
    if !value.is_finite() || value < 0.0 {
        return Err(SourceError::Failed(format!(
            "{what} must be a non-negative number"
        )));
    }
    Ok(())
}

/// An `http(s)` address without credentials, as a provider's are.
pub(crate) fn web_address(value: &str) -> Result<url::Url, SourceError> {
    let url = url::Url::parse(value).map_err(|_| SourceError::Failed("invalid address".into()))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
    {
        return Err(SourceError::Failed(
            "an address must be http(s) without credentials".into(),
        ));
    }
    text(value, "an address")?;
    Ok(url)
}

impl Podcast {
    pub fn admit(&self) -> Result<(), SourceError> {
        text(&self.id, "podcast id")?;
        text(&self.title, "podcast title")?;
        if let Some(cover) = &self.cover_url {
            web_address(cover)?;
        }
        Ok(())
    }
}

impl Episode {
    pub fn admit(&self, podcast_id: &str) -> Result<(), SourceError> {
        text(&self.id, "episode id")?;
        text(&self.title, "episode title")?;
        if self.podcast_id != podcast_id {
            return Err(SourceError::Failed("episode names another podcast".into()));
        }
        if let Some(published) = &self.published_at {
            published_millis(published)
                .ok_or_else(|| SourceError::Failed("publishedAt must be RFC 3339".into()))?;
        }
        if let Some(duration) = self.duration_seconds {
            seconds(duration, "durationSeconds")?;
        }
        if let Some(position) = &self.position {
            seconds(position.seconds, "position.seconds")?;
        }
        self.releases.iter().try_for_each(Release::admit)?;
        Ok(())
    }

    /// UTC epoch milliseconds of `publishedAt`, as the treaty carries it.
    pub fn published_millis(&self) -> Option<f64> {
        self.published_at.as_deref().and_then(published_millis)
    }

    /// The release to play: the first with a known format, else the first
    /// (ADR 0106: a device that can choose prefers a known format).
    pub fn release(&self) -> Option<&Release> {
        self.releases
            .iter()
            .find(|release| matches!(release.format, ReleaseFormat::Known(_)))
            .or_else(|| self.releases.first())
    }

    pub fn played(&self) -> bool {
        self.position
            .as_ref()
            .is_some_and(|position| position.played)
    }

    pub fn position_seconds(&self) -> f64 {
        self.position
            .as_ref()
            .map_or(0.0, |position| position.seconds)
    }

    /// What the queue's rules read of this episode.
    pub fn queue_fact(&self) -> super::queue::Episode {
        super::queue::Episode {
            id: self.id.clone(),
            published_at: self.published_millis(),
            played: self.played(),
        }
    }
}

impl Release {
    pub fn admit(&self) -> Result<(), SourceError> {
        text(&self.id, "release id")?;
        if !self.audio {
            return Err(SourceError::Failed(
                "slice 1 takes audio releases only".into(),
            ));
        }
        if let ReleaseFormat::Known(mime) = &self.format {
            let valid = mime.split_once('/').is_some_and(|(kind, subtype)| {
                !kind.is_empty() && !subtype.is_empty() && !mime.contains(char::is_whitespace)
            });
            if !valid {
                return Err(SourceError::Failed(
                    "format.known must be a MIME type".into(),
                ));
            }
        }
        Ok(())
    }
}

fn published_millis(value: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.timestamp_millis() as f64)
}

impl Stream {
    /// The player fetches the stream itself, so korrid checks it names one
    /// of the plugin's declared hosts, as a provider's download must.
    pub fn admit(&self, hosts: &[String]) -> Result<(), SourceError> {
        let url = web_address(&self.url)?;
        let declared =
            matches!(url.host(), Some(url::Host::Domain(host)) if hosts.iter().any(|h| h == host));
        if !declared {
            return Err(SourceError::Failed("stream from an undeclared host".into()));
        }
        if let Some(content_type) = &self.content_type {
            text(content_type, "contentType")?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
