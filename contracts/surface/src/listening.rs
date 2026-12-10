//! Listening (ADR 0106, ADR 0113): what plays on this device, what comes
//! next, the podcasts a source offers, and the two levels. Re-exported from
//! the crate root; split out of `lib.rs` only to keep files small.

use super::*;

/// The device's one listening session. Absent from the model only in hosts
/// without listening (ADR 0113, amended 2026-12-09): while nothing plays and
/// no source offers podcasts it is present, with `now` absent, empty lists
/// and the levels, so the gameplay overlay always has its Sound group.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListening {
    /// The item that plays or is paused. Absent when listening is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<SurfaceListeningNow>,
    /// What plays after `now`, in order.
    pub up_next: Vec<SurfaceListeningItem>,
    /// Episodes started and not played to the end, the latest first.
    pub continue_listening: Vec<SurfaceListeningItem>,
    /// The podcasts the sources offer, in the sources' order.
    pub podcasts: Vec<SurfaceListeningPodcast>,
    /// The podcast an `OpenPodcast` asked for. Absent until one is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_podcast: Option<SurfaceOpenPodcast>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub albums: Option<SurfaceAlbumShelf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recently_played: Option<SurfaceAlbumShelf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_album: Option<SurfaceOpenAlbum>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_artist: Option<SurfaceOpenArtist>,
    pub artists: Vec<String>,
    pub levels: SurfaceListeningLevels,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningNow {
    pub item: SurfaceListeningItem,
    /// Whether sound plays now. False while paused or waiting to start.
    pub playing: bool,
    /// Why the item stopped. A surface words it itself, from the code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<SurfaceListeningProblem>,
}

#[typeshare(serialized_as = "SurfaceListeningKindWire")]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceListeningKind {
    Track,
    Episode,
}

/// One track or episode as listening shows it.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningItem {
    pub kind: SurfaceListeningKind,
    /// Opaque: hand it back unchanged in a request.
    pub item_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_id: Option<String>,
    pub title: String,
    /// The track's artist or the podcast's title.
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<SurfaceMedia>,
    /// Where the item stands, in seconds. Zero when not started.
    pub position_seconds: f64,
    /// Absent when the source does not know it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
}

#[typeshare(serialized_as = "SurfaceListeningProblemWire")]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceListeningProblem {
    /// The source did not answer.
    SourceUnreachable,
    CredentialMissing,
    CredentialUnauthorized,
    /// The item's stream could not be played.
    StreamFailed,
    /// The player stopped or could not start.
    PlayerFailed,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningPodcast {
    /// Opaque: hand it back unchanged in `OpenPodcast`.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<SurfaceMedia>,
    pub episode_count: u32,
}

#[typeshare(serialized_as = "SurfaceOpenPodcastWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceOpenPodcast {
    Loading { podcast_id: String },
    Ready {
        podcast: SurfaceListeningPodcast,
        /// Newest first, as the source orders them.
        episodes: Vec<SurfaceListeningEpisode>,
    },
    Problem { podcast_id: String, problem: SurfaceListeningProblem },
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningEpisode {
    pub item: SurfaceListeningItem,
    pub played: bool,
    /// UTC epoch milliseconds. Absent when the source has no date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<f64>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningLevels {
    pub media: SurfaceListeningLevel,
    pub game: SurfaceListeningLevel,
}

/// A level as a range, as `SurfaceGameplayControlInteraction::Range` is.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningLevel {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

#[typeshare(serialized_as = "SurfaceLevelWire")]
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceLevel {
    Media,
    Game,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningAlbum {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    pub track_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<SurfaceMedia>,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceListeningTrack {
    pub item: SurfaceListeningItem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_number: Option<u32>,
    pub playable: bool,
}

#[typeshare(serialized_as = "SurfaceAlbumShelfWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceAlbumShelf {
    Loading,
    Ready { albums: Vec<SurfaceListeningAlbum> },
    Problem { problem: SurfaceListeningProblem },
}

#[typeshare(serialized_as = "SurfaceOpenAlbumWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceOpenAlbum {
    Loading { album_id: String },
    Ready { album: SurfaceListeningAlbum, tracks: Vec<SurfaceListeningTrack> },
    Problem { album_id: String, problem: SurfaceListeningProblem },
}

#[typeshare(serialized_as = "SurfaceOpenArtistWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SurfaceOpenArtist {
    Loading { artist: String },
    Ready { artist: String, albums: Vec<SurfaceListeningAlbum>, tracks: Vec<SurfaceListeningTrack> },
    Problem { artist: String, problem: SurfaceListeningProblem },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // The JSON that typeshare.toml spells for TypeScript.
    #[test]
    fn wire_shapes_match_the_typescript_mappings() {
        assert_eq!(serde_json::to_value(SurfaceLevel::Media).unwrap(), json!("media"));
        for kind in ["track", "episode"] {
            let wire = json!({"kind":kind,"itemId":"same","title":"One","by":"Two","positionSeconds":0.0});
            let item: SurfaceListeningItem = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(item).unwrap(), wire);
        }
        assert!(serde_json::from_value::<SurfaceListeningItem>(json!({"itemId":"same","title":"One","by":"Two","positionSeconds":0.0})).is_err());
        assert_eq!(
            serde_json::to_value(SurfaceListeningProblem::SourceUnreachable).unwrap(),
            json!("sourceUnreachable")
        );
        assert_eq!(
            serde_json::to_value(SurfaceOpenPodcast::Loading { podcast_id: "p".into() }).unwrap(),
            json!({"state": "loading", "podcastId": "p"})
        );
        assert_eq!(
            serde_json::to_value(SurfaceRequest::SetLevel { level: SurfaceLevel::Game, value: 40.0 }).unwrap(),
            json!({"_tag": "SetLevel", "level": "game", "value": 40.0})
        );
        assert_eq!(
            serde_json::to_value(SurfaceRequest::PlayListening { item_id: "e".into(), album_id: None }).unwrap(),
            json!({"_tag": "PlayListening", "itemId": "e"})
        );
    }
}
