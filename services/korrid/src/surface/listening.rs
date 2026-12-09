//! Listening in the surface model (ADR 0113, proposal C): `SurfaceModel.
//! listening` from the session's snapshot, and the nine listening requests
//! handed to the session. The session is read through `ListeningAccess`,
//! as installs are read through `InstallsAccess`; a host without listening
//! publishes no `listening`.

use std::sync::Arc;

use korri_surface_treaty::{
    SurfaceLevel, SurfaceListening, SurfaceListeningEpisode, SurfaceListeningItem,
    SurfaceListeningLevel, SurfaceListeningLevels, SurfaceListeningNow, SurfaceListeningPodcast,
    SurfaceListeningProblem, SurfaceOpenPodcast, SurfaceRequest,
};
use tokio::sync::watch;

use super::{korrid::Changes, Notify};
use crate::listening::{
    session::{Level, Problem, Request, Session},
    snapshot::{self, Snapshot},
};

/// A level's range: 0 to 100 in steps of 5.
const LEVEL_STEP: f64 = 5.0;

/// The device's listening session, read in process (lib.rs).
pub(crate) trait ListeningAccess: Send + Sync {
    fn snapshot(&self) -> Snapshot;
    fn changes(&self) -> watch::Receiver<Snapshot>;
    fn perform(&self, request: Request);
    /// A game started or ended (the game level goes on its streams).
    fn game_changed(&self);
    /// A person asked to try again.
    fn refresh(&self);
}

impl ListeningAccess for Session {
    fn snapshot(&self) -> Snapshot {
        Session::snapshot(self)
    }
    fn changes(&self) -> watch::Receiver<Snapshot> {
        Session::changes(self)
    }
    fn perform(&self, request: Request) {
        Session::perform(self, request)
    }
    fn game_changed(&self) {
        Session::game_changed(self)
    }
    fn refresh(&self) {
        Session::refresh(self)
    }
}

pub struct Listening {
    access: Option<Arc<dyn ListeningAccess>>,
    notify: Notify,
}

/// Whether `request` is one of listening's nine.
pub fn owns(request: &SurfaceRequest) -> bool {
    matches!(
        request,
        SurfaceRequest::PlayListening { .. }
            | SurfaceRequest::PauseListening
            | SurfaceRequest::ResumeListening
            | SurfaceRequest::SeekListening { .. }
            | SurfaceRequest::NextListening
            | SurfaceRequest::JumpListening { .. }
            | SurfaceRequest::RemoveFromUpNext { .. }
            | SurfaceRequest::OpenPodcast { .. }
            | SurfaceRequest::SetLevel { .. }
    )
}

impl Listening {
    pub(crate) fn new(access: Option<Arc<dyn ListeningAccess>>, notify: Notify) -> Arc<Self> {
        Arc::new(Self { access, notify })
    }

    /// Republish the model whenever the session changes, and tell it when
    /// a game starts or ends.
    pub(crate) fn start(self: &Arc<Self>, session_changes: Option<Changes>) {
        let Some(access) = self.access.clone() else {
            return;
        };
        let mut changes = access.changes();
        let notify = self.notify.clone();
        tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                notify();
            }
        });
        if let Some(session_changes) = session_changes {
            let mut games = session_changes();
            tokio::spawn(async move {
                while games.changed().await.is_ok() {
                    access.game_changed();
                }
            });
        }
    }

    /// `SurfaceModel.listening`.
    pub fn model(&self) -> Option<SurfaceListening> {
        Some(model_of(&self.access.as_ref()?.snapshot()))
    }

    /// Retry and Reload: read the sources again where they failed.
    pub fn refresh(&self) {
        if let Some(access) = &self.access {
            access.refresh();
        }
    }

    /// Perform one of listening's requests; any other is not listening's.
    pub fn perform(&self, request: SurfaceRequest) {
        let Some(access) = &self.access else {
            return;
        };
        let request = match request {
            SurfaceRequest::PlayListening { item_id } => Request::Play { item_id },
            SurfaceRequest::PauseListening => Request::Pause,
            SurfaceRequest::ResumeListening => Request::Resume,
            SurfaceRequest::SeekListening { seconds } => Request::Seek { seconds },
            SurfaceRequest::NextListening => Request::Next,
            SurfaceRequest::JumpListening { item_id } => Request::Jump { item_id },
            SurfaceRequest::RemoveFromUpNext { item_id } => Request::Remove { item_id },
            SurfaceRequest::OpenPodcast { podcast_id } => Request::OpenPodcast { podcast_id },
            SurfaceRequest::SetLevel { level, value } => Request::SetLevel {
                level: match level {
                    SurfaceLevel::Media => Level::Media,
                    SurfaceLevel::Game => Level::Game,
                },
                value,
            },
            _ => return,
        };
        access.perform(request);
    }
}

/// The snapshot in the treaty's words, also while nothing plays and no
/// source offers podcasts: the levels are the device's (ADR 0113, amended
/// 2026-12-09). Covers stay absent in slice 1.
pub fn model_of(snapshot: &Snapshot) -> SurfaceListening {
    let level = |value: f64| SurfaceListeningLevel {
        value,
        min: 0.0,
        max: 100.0,
        step: LEVEL_STEP,
    };
    SurfaceListening {
        now: snapshot.now.as_ref().map(|now| SurfaceListeningNow {
            item: item(&now.item),
            playing: now.playing,
            problem: now.problem.map(problem),
        }),
        up_next: snapshot.up_next.iter().map(item).collect(),
        continue_listening: snapshot.continue_listening.iter().map(item).collect(),
        podcasts: snapshot.podcasts.iter().map(podcast).collect(),
        open_podcast: snapshot.open_podcast.as_ref().map(|open| match open {
            snapshot::OpenPodcast::Loading { podcast_id } => SurfaceOpenPodcast::Loading {
                podcast_id: podcast_id.clone(),
            },
            snapshot::OpenPodcast::Ready {
                podcast: facts,
                episodes,
            } => SurfaceOpenPodcast::Ready {
                podcast: podcast(facts),
                episodes: episodes
                    .iter()
                    .map(|episode| SurfaceListeningEpisode {
                        item: item(episode),
                        played: episode.played,
                        published_at: episode.published_at,
                    })
                    .collect(),
            },
            snapshot::OpenPodcast::Problem {
                podcast_id,
                problem: why,
            } => SurfaceOpenPodcast::Problem {
                podcast_id: podcast_id.clone(),
                problem: problem(*why),
            },
        }),
        levels: SurfaceListeningLevels {
            media: level(snapshot.levels.media),
            game: level(snapshot.levels.game),
        },
    }
}

fn item(item: &snapshot::Item) -> SurfaceListeningItem {
    SurfaceListeningItem {
        item_id: item.episode_id.clone(),
        title: item.title.clone(),
        by: item.by.clone(),
        cover: None,
        position_seconds: item.position_seconds,
        duration_seconds: item.duration_seconds,
    }
}

fn podcast(facts: &snapshot::PodcastFacts) -> SurfaceListeningPodcast {
    SurfaceListeningPodcast {
        id: facts.id.clone(),
        title: facts.title.clone(),
        cover: None,
        episode_count: facts.episode_count,
    }
}

fn problem(problem: Problem) -> SurfaceListeningProblem {
    match problem {
        Problem::SourceUnreachable => SurfaceListeningProblem::SourceUnreachable,
        Problem::StreamFailed => SurfaceListeningProblem::StreamFailed,
        Problem::PlayerFailed => SurfaceListeningProblem::PlayerFailed,
    }
}

#[cfg(test)]
#[path = "listening_tests.rs"]
mod tests;
