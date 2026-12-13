//! What a watching source gives (ADR 0123; brief 2026-12-12, section 4,
//! with the owner's words movie and show): movies and shows by page, a
//! show's seasons and episodes, the started items, a release's stream, the
//! report of playback, the watched mark and search. The wire shapes are the
//! handlers' results; `Source` is the seam the session reads through, so
//! tests answer without a plugin.

use crate::media::{
    problem::SourceError,
    release::{seconds, text, web_address, Release, ReleaseFormat, Resolved},
};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};

pub const MOVIES_LIST: &str = "movies.list";
pub const SHOWS_LIST: &str = "shows.list";
pub const SEASONS_LIST: &str = "seasons.list";
pub const EPISODES_LIST: &str = "episodes.list";
pub const RESUME_LIST: &str = "resume.list";
pub const RELEASE_RESOLVE_STREAM: &str = "release.resolve-stream";
pub const PLAYBACK_REPORT: &str = "playback.report";
pub const PLAYED_SET: &str = "played.set";
pub const SEARCH: &str = "search";

/// Where an item stands: ossicle's `Position` without `revision`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Position {
    pub seconds: f64,
    pub played: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Movie {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    pub releases: Vec<Release>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Show {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Season {
    pub id: String,
    pub show_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_number: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Episode {
    pub id: String,
    pub show_id: String,
    pub season_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    pub releases: Vec<Release>,
}

/// `movies.list` result: one page, and the cursor of the next.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Movies {
    pub movies: Vec<Movie>,
    #[serde(default)]
    pub cursor: Option<String>,
}

/// `shows.list` result: one page, and the cursor of the next.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shows {
    pub shows: Vec<Show>,
    #[serde(default)]
    pub cursor: Option<String>,
}

/// A `resume.list` row: a movie, or an episode with its show's title.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Item {
    Movie {
        movie: Movie,
    },
    Episode {
        episode: Episode,
        show_title: String,
    },
}

/// `search` result.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Found {
    pub movies: Vec<Movie>,
    pub shows: Vec<Show>,
}

/// `playback.report` input fields beside `sourceId` and `responses`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(flatten)]
    pub item: ReportedItem,
    pub seconds: f64,
    pub played: bool,
    pub device_name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReportedItem {
    MovieId(String),
    EpisodeId(String),
}

/// The device's watching sources, read through their plugins.
pub trait Source: Send + Sync {
    /// The registered source ids, in plugin id order, with what they offer.
    fn sources(&self) -> Vec<Offer>;
    fn movies(
        &self,
        source: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Movies, SourceError>>;
    fn shows(
        &self,
        source: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Shows, SourceError>>;
    fn seasons(
        &self,
        source: &str,
        show_id: &str,
    ) -> BoxFuture<'static, Result<Vec<Season>, SourceError>>;
    fn episodes(
        &self,
        source: &str,
        show_id: &str,
    ) -> BoxFuture<'static, Result<Vec<Episode>, SourceError>>;
    fn resume(&self, source: &str) -> BoxFuture<'static, Result<Vec<Item>, SourceError>>;
    fn resolve_stream(
        &self,
        source: &str,
        release_id: &str,
    ) -> BoxFuture<'static, Result<Resolved, SourceError>>;
    fn report(&self, source: &str, report: Report) -> BoxFuture<'static, Result<(), SourceError>>;
    fn set_played(
        &self,
        source: &str,
        item_id: &str,
        played: bool,
    ) -> BoxFuture<'static, Result<(), SourceError>>;
    fn search(&self, source: &str, text: &str) -> BoxFuture<'static, Result<Found, SourceError>>;
}

/// One source and the families it offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub id: String,
    pub movies: bool,
    pub shows: bool,
}

/// Watching plays video (ADR 0123): a release with `audio: true` is an
/// invalid output.
fn video_release(release: &Release) -> Result<(), SourceError> {
    release.admit()?;
    if release.audio {
        return Err(SourceError::Failed(
            "watching takes video releases only".into(),
        ));
    }
    Ok(())
}

fn optional_seconds(value: Option<f64>, what: &str) -> Result<(), SourceError> {
    value.map_or(Ok(()), |value| seconds(value, what))
}

fn cover(value: &Option<String>) -> Result<(), SourceError> {
    value
        .as_deref()
        .map_or(Ok(()), |value| web_address(value).map(|_| ()))
}

fn position(value: &Option<Position>) -> Result<(), SourceError> {
    value.as_ref().map_or(Ok(()), |position| {
        seconds(position.seconds, "position.seconds")
    })
}

impl Movie {
    pub fn admit(&self) -> Result<(), SourceError> {
        text(&self.id, "movie id")?;
        text(&self.title, "movie title")?;
        optional_seconds(self.duration_seconds, "durationSeconds")?;
        position(&self.position)?;
        cover(&self.cover_url)?;
        self.releases.iter().try_for_each(video_release)
    }
}

impl Show {
    pub fn admit(&self) -> Result<(), SourceError> {
        text(&self.id, "show id")?;
        text(&self.title, "show title")?;
        cover(&self.cover_url)
    }
}

impl Season {
    pub fn admit(&self, show_id: &str) -> Result<(), SourceError> {
        text(&self.id, "season id")?;
        text(&self.title, "season title")?;
        if self.show_id != show_id {
            return Err(SourceError::Failed("season names another show".into()));
        }
        Ok(())
    }
}

impl Episode {
    /// `show_id` is the show asked for, when the read asked for one.
    pub fn admit(&self, show_id: Option<&str>) -> Result<(), SourceError> {
        text(&self.id, "episode id")?;
        text(&self.title, "episode title")?;
        text(&self.show_id, "showId")?;
        text(&self.season_id, "seasonId")?;
        if show_id.is_some_and(|asked| asked != self.show_id) {
            return Err(SourceError::Failed("episode names another show".into()));
        }
        optional_seconds(self.duration_seconds, "durationSeconds")?;
        position(&self.position)?;
        cover(&self.cover_url)?;
        self.releases.iter().try_for_each(video_release)
    }
}

impl Item {
    pub fn admit(&self) -> Result<(), SourceError> {
        match self {
            Self::Movie { movie } => movie.admit(),
            Self::Episode {
                episode,
                show_title,
            } => {
                text(show_title, "showTitle")?;
                episode.admit(None)
            }
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Movie { movie } => &movie.id,
            Self::Episode { episode, .. } => &episode.id,
        }
    }
}

impl Found {
    pub fn admit(&self) -> Result<(), SourceError> {
        self.movies.iter().try_for_each(Movie::admit)?;
        self.shows.iter().try_for_each(Show::admit)
    }
}

/// The release to play: the first with a known format, else the first
/// (ADR 0106: a device that can choose prefers a known format).
pub fn release(releases: &[Release]) -> Option<&Release> {
    releases
        .iter()
        .find(|release| matches!(release.format, ReleaseFormat::Known(_)))
        .or_else(|| releases.first())
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
