//! What a listening source gives (ADR 0113, proposal B): podcasts, a
//! podcast's episodes, a release's stream, and the report of playback. The
//! wire shapes are the four handlers' results; `Source` is the seam the
//! session reads through, so tests answer without a plugin.

use super::media::{seconds, text, web_address, Release, ReleaseFormat};
use super::music::{Album, Albums, HistoryRow, Track, TrackEvent};
use super::problem::SourceError;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

pub const PODCASTS_LIST: &str = "podcasts.list";
pub const EPISODES_LIST: &str = "episodes.list";
pub const RELEASE_RESOLVE_STREAM: &str = "release.resolve-stream";
pub const PLAYBACK_REPORT: &str = "playback.report";

/// `podcasts.list` result entry.
#[typeshare]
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
#[typeshare]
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
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Position {
    pub seconds: f64,
    pub played: bool,
    #[typeshare(serialized_as = "f64")]
    pub revision: u64,
}

/// `release.resolve-stream` result.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stream {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Headers the player sends with its request for the stream; a value may
    /// name the plugin's credentials as `{credential:<name>}` (ADR 0117).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[typeshare(serialized_as = "Option<HashMap<String, String>>")]
    pub headers: Option<std::collections::BTreeMap<String, String>>,
}

/// `playback.report` input fields beside `sourceId` and `responses`.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub episode_id: String,
    pub seconds: f64,
    pub played: bool,
    pub device_name: String,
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

/// Admitted stream and its headers with the owner's credentials in place.
#[derive(Debug)]
pub struct Resolved {
    pub stream: Stream,
    pub headers: Option<std::collections::BTreeMap<String, String>>,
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

fn published_millis(value: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.timestamp_millis() as f64)
}

impl Stream {
    /// The player fetches the stream itself: a web address, and headers a
    /// request can carry.
    pub fn admit(&self) -> Result<(), SourceError> {
        web_address(&self.url)?;
        for (name, value) in self.headers.iter().flatten() {
            if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err()
                || reqwest::header::HeaderValue::from_str(value).is_err()
            {
                return Err(SourceError::Failed("invalid stream header".into()));
            }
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
