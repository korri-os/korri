//! Watching (ADR 0123): the movie or episode that plays on this device's
//! main display, the started items, the movies and shows a source offers,
//! and the movie or show a person opened. Every field and its producer are
//! in `docs/briefs/2026-12-12-watching-contract.md`, section 5, with the
//! owner's words movie and show. Re-exported from the crate root.

use super::*;

/// The device's one watching session. Absent from the model only in hosts
/// without watching. A read is absent until korrid starts it.
#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceWatching {
    /// The item that plays or is paused. Absent when watching is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<SurfaceWatchingNow>,
    /// Started and not finished, the latest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continue_watching: Option<SurfaceContinueWatchingShelf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movies: Option<SurfaceMovieShelf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows: Option<SurfaceShowShelf>,
    /// The movie an `OpenMovie` asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_movie: Option<SurfaceOpenMovie>,
    /// The show an `OpenShow` asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_show: Option<SurfaceOpenShow>,
    /// The results a `SearchWatching` asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SurfaceWatchingSearch>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceWatchingNow {
    pub item: SurfaceWatchingItem,
    /// Whether the picture moves now. False while paused or starting.
    pub playing: bool,
    /// Why the item stopped. A surface words it itself, from the code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<SurfaceListeningProblem>,
}

/// A movie, or an episode with its show's title.
#[typeshare(serialized_as = "SurfaceWatchingItemWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceWatchingItem {
    Movie { movie: SurfaceWatchingMovie },
    Episode { episode: SurfaceWatchingEpisode, show_title: String },
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceWatchingMovie {
    /// Opaque: hand it back unchanged in a request.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    /// Where the movie stands, in seconds. Zero when not started.
    pub position_seconds: f64,
    pub played: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<SurfaceMedia>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceWatchingShow {
    /// Opaque: hand it back unchanged in a request.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<SurfaceMedia>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceWatchingSeason {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_number: Option<u32>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceWatchingEpisode {
    /// Opaque: hand it back unchanged in a request.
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
    /// Where the episode stands, in seconds. Zero when not started.
    pub position_seconds: f64,
    pub played: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<SurfaceMedia>,
}

#[typeshare(serialized_as = "SurfaceContinueWatchingShelfWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceContinueWatchingShelf {
    Loading,
    Ready { items: Vec<SurfaceWatchingItem> },
    Problem { problem: SurfaceListeningProblem },
}

#[typeshare(serialized_as = "SurfaceMovieShelfWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceMovieShelf {
    Loading,
    Ready { movies: Vec<SurfaceWatchingMovie> },
    Problem { problem: SurfaceListeningProblem },
}

#[typeshare(serialized_as = "SurfaceShowShelfWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceShowShelf {
    Loading,
    Ready { shows: Vec<SurfaceWatchingShow> },
    Problem { problem: SurfaceListeningProblem },
}

#[typeshare(serialized_as = "SurfaceOpenMovieWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceOpenMovie {
    Loading { movie_id: String },
    Ready { movie: SurfaceWatchingMovie },
    Problem { movie_id: String, problem: SurfaceListeningProblem },
}

#[typeshare(serialized_as = "SurfaceOpenShowWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceOpenShow {
    Loading { show_id: String },
    Ready {
        show: SurfaceWatchingShow,
        seasons: Vec<SurfaceWatchingSeason>,
        /// Every season's episodes, in the source's order.
        episodes: Vec<SurfaceWatchingEpisode>,
    },
    Problem { show_id: String, problem: SurfaceListeningProblem },
}

#[typeshare(serialized_as = "SurfaceWatchingSearchWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceWatchingSearch {
    Loading { text: String },
    Ready {
        text: String,
        movies: Vec<SurfaceWatchingMovie>,
        shows: Vec<SurfaceWatchingShow>,
    },
    Problem { text: String, problem: SurfaceListeningProblem },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn movie() -> serde_json::Value {
        json!({"id":"m","title":"One","positionSeconds":0.0,"played":false})
    }

    // The JSON that typeshare.toml spells for TypeScript.
    #[test]
    fn wire_shapes_match_the_typescript_mappings() {
        let item = json!({"kind":"movie","movie":movie()});
        let parsed: SurfaceWatchingItem = serde_json::from_value(item.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), item);
        let episode = json!({"kind":"episode","showTitle":"Show","episode":{
            "id":"e","showId":"s","seasonId":"n","title":"Two","seasonNumber":2,
            "episodeNumber":5,"positionSeconds":12.0,"played":false}});
        let parsed: SurfaceWatchingItem = serde_json::from_value(episode.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), episode);
        assert_eq!(
            serde_json::to_value(SurfaceOpenShow::Loading { show_id: "s".into() }).unwrap(),
            json!({"state":"loading","showId":"s"})
        );
        assert_eq!(
            serde_json::to_value(SurfaceMovieShelf::Problem {
                problem: SurfaceListeningProblem::SourceUnreachable
            })
            .unwrap(),
            json!({"state":"problem","problem":"sourceUnreachable"})
        );
        assert_eq!(
            serde_json::to_value(SurfaceContinueWatchingShelf::Loading).unwrap(),
            json!({"state":"loading"})
        );
        assert_eq!(
            serde_json::to_value(SurfaceRequest::PlayShow { show_id: "s".into() }).unwrap(),
            json!({"_tag":"PlayShow","showId":"s"})
        );
        assert_eq!(
            serde_json::to_value(SurfaceRequest::StopWatching).unwrap(),
            json!({"_tag":"StopWatching"})
        );
        assert_eq!(serde_json::to_value(SurfaceWatching::default()).unwrap(), json!({}));
        assert_eq!(
            serde_json::to_value(SurfaceWatchingSearch::Loading { text: "a".into() }).unwrap(),
            json!({"state":"loading","text":"a"})
        );
        assert_eq!(
            serde_json::to_value(SurfaceRequest::SetPlayed { item_id: "m".into(), played: true })
                .unwrap(),
            json!({"_tag":"SetPlayed","itemId":"m","played":true})
        );
        assert_eq!(
            serde_json::to_value(SurfaceRequest::SearchWatching { text: "a".into() }).unwrap(),
            json!({"_tag":"SearchWatching","text":"a"})
        );
    }
}
