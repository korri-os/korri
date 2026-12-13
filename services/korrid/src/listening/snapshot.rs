//! What listening publishes after each change: the facts a surface model
//! is made from (`surface/listening.rs` words them in the treaty).

use crate::media::problem::Problem;

use super::{
    session::{Actor, Open},
    source::Episode,
    state::Levels,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub music: super::library::MusicView,
    pub now: Option<Now>,
    pub up_next: Vec<Item>,
    /// Episodes started and not played to the end, newest first.
    pub continue_listening: Vec<Item>,
    pub podcasts: Vec<PodcastFacts>,
    pub open_podcast: Option<OpenPodcast>,
    pub levels: Levels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub item: Item,
    pub playing: bool,
    pub problem: Option<Problem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: korri_surface_treaty::SurfaceListeningKind,
    pub episode_id: String,
    pub album_id: Option<String>,
    pub title: String,
    /// The podcast's title; empty when korrid has not read its podcast.
    pub by: String,
    pub position_seconds: f64,
    pub duration_seconds: Option<f64>,
    pub played: bool,
    /// UTC epoch milliseconds.
    pub published_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PodcastFacts {
    pub id: String,
    pub title: String,
    pub episode_count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpenPodcast {
    Loading {
        podcast_id: String,
    },
    Ready {
        podcast: PodcastFacts,
        episodes: Vec<Item>,
    },
    Problem {
        podcast_id: String,
        problem: Problem,
    },
}

pub(super) fn build(actor: &Actor) -> Snapshot {
    let podcast_title = |podcast_id: &str| {
        actor
            .podcasts
            .iter()
            .find(|(_, podcast)| podcast.id == podcast_id)
            .map(|(_, podcast)| podcast.title.clone())
            .unwrap_or_default()
    };
    let item = |episode: &Episode| Item {
        kind: korri_surface_treaty::SurfaceListeningKind::Episode,
        episode_id: episode.id.clone(),
        album_id: None,
        title: episode.title.clone(),
        by: podcast_title(&episode.podcast_id),
        position_seconds: episode.position_seconds(),
        duration_seconds: episode.duration_seconds,
        played: episode.played(),
        published_at: episode.published_millis(),
    };
    let queue = actor.queue();
    let queue_item = |index, id: &str| {
        actor
            .queue_track(index, id)
            .map(|(t, album)| Item {
                kind: korri_surface_treaty::SurfaceListeningKind::Track,
                episode_id: t.id.clone(),
                album_id: album.map(str::to_owned),
                title: t.title.clone(),
                by: t.artist.clone(),
                position_seconds: 0.,
                duration_seconds: t.duration_seconds,
                played: false,
                published_at: None,
            })
            .or_else(|| actor.find(id).map(|(_, e)| item(e)))
    };
    let now = queue
        .now
        .as_deref()
        .and_then(|id| queue_item(0, id))
        .map(|mut item| {
            item.position_seconds = actor.kept.position_seconds;
            item.duration_seconds = actor.duration.or(item.duration_seconds);
            Now {
                item,
                playing: actor.playing,
                problem: actor.problem,
            }
        });
    let up_next = queue
        .up_next
        .iter()
        .enumerate()
        .filter_map(|(i, id)| queue_item(i + 1, id))
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut continue_listening: Vec<Item> = actor
        .episodes
        .values()
        .flatten()
        .filter(|episode| episode.position_seconds() > 0.0 && !episode.played())
        .filter(|episode| seen.insert(episode.id.clone()))
        .map(item)
        .collect();
    continue_listening.sort_by(|a, b| {
        b.published_at
            .partial_cmp(&a.published_at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let facts = |podcast: &super::source::Podcast| PodcastFacts {
        id: podcast.id.clone(),
        title: podcast.title.clone(),
        episode_count: podcast.episode_count,
    };
    let open_podcast = actor.open.as_ref().map(|open| match open {
        Open::Loading(id) => OpenPodcast::Loading {
            podcast_id: id.clone(),
        },
        Open::Problem(id, problem) => OpenPodcast::Problem {
            podcast_id: id.clone(),
            problem: *problem,
        },
        Open::Ready(id) => {
            let found = actor.podcasts.iter().find(|(_, podcast)| podcast.id == *id);
            let episodes = actor
                .episodes
                .iter()
                .find(|((_, podcast), _)| podcast == id)
                .map(|(_, episodes)| episodes.iter().map(item).collect())
                .unwrap_or_default();
            match found {
                Some((_, podcast)) => OpenPodcast::Ready {
                    podcast: facts(podcast),
                    episodes,
                },
                None => OpenPodcast::Problem {
                    podcast_id: id.clone(),
                    problem: Problem::SourceUnreachable,
                },
            }
        }
    });
    Snapshot {
        music: actor.music.catalog.view(),
        now,
        up_next,
        continue_listening,
        podcasts: actor
            .podcasts
            .iter()
            .map(|(_, podcast)| facts(podcast))
            .collect(),
        open_podcast,
        levels: actor.kept.levels,
    }
}
