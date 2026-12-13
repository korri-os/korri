//! Strict results of the music handler family (ADR 0114).
use super::source::audio_release;
use crate::media::{
    problem::SourceError,
    release::{seconds, text, web_address, Release},
};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Album {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    pub cover_url: Option<String>,
    pub track_count: u32,
}
#[typeshare]
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Albums {
    pub albums: Vec<Album>,
    pub cursor: Option<String>,
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub album_id: String,
    pub title: String,
    pub artist: String,
    pub track_number: Option<u32>,
    pub duration_seconds: Option<f64>,
    pub cover_url: Option<String>,
    pub releases: Vec<Release>,
}
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryRow {
    pub track_id: String,
    pub album_id: Option<String>,
}
#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackEvent {
    pub id: String,
    pub track_id: String,
    pub device_id: String,
    pub listened_at: String,
    pub completed: bool,
    #[typeshare(serialized_as = "ListeningQueueContextWire")]
    pub context: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_id: Option<String>,
}
fn admit_row(id: &str, title: &str, artist: &str, cover: Option<&str>) -> Result<(), SourceError> {
    text(id, "id")?;
    text(title, "title")?;
    text(artist, "artist")?;
    if let Some(cover) = cover {
        web_address(cover)?;
    }
    Ok(())
}
impl Album {
    pub fn admit(&self) -> Result<(), SourceError> {
        admit_row(
            &self.id,
            &self.title,
            &self.artist,
            self.cover_url.as_deref(),
        )
    }
}
impl Track {
    pub fn admit(&self, parent: &str) -> Result<(), SourceError> {
        if self.album_id != parent {
            return Err(SourceError::Failed("track names another album".into()));
        }
        admit_row(
            &self.id,
            &self.title,
            &self.artist,
            self.cover_url.as_deref(),
        )?;
        if let Some(d) = self.duration_seconds {
            seconds(d, "durationSeconds")?;
        }
        if self.releases.len() > 1 || self.releases.iter().any(|r| r.id != self.id) {
            return Err(SourceError::Failed(
                "a library track offers only its own stream".into(),
            ));
        }
        self.releases.iter().try_for_each(audio_release)
    }
}
