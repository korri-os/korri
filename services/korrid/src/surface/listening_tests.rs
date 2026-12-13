use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};

use korri_surface_treaty::{
    SurfaceLevel, SurfaceListeningProblem, SurfaceOpenPodcast, SurfaceRequest,
};
use tokio::sync::watch;

use super::*;
use crate::listening::{
    session::{Level, Request},
    snapshot::{Item, Now, OpenPodcast, PodcastFacts, Snapshot},
    state::Levels,
};
use crate::media::problem::Problem;

/// A session stand-in with a settable snapshot that records requests.
struct RecordingAccess {
    snapshot: watch::Sender<Snapshot>,
    requests: Mutex<Vec<Request>>,
    games: AtomicUsize,
    refreshes: AtomicUsize,
}

impl ListeningAccess for RecordingAccess {
    fn snapshot(&self) -> Snapshot {
        self.snapshot.borrow().clone()
    }
    fn changes(&self) -> watch::Receiver<Snapshot> {
        self.snapshot.subscribe()
    }
    fn perform(&self, request: Request) {
        self.requests.lock().unwrap().push(request);
    }
    fn game_changed(&self) {
        self.games.fetch_add(1, Ordering::SeqCst);
    }
    fn refresh(&self) {
        self.refreshes.fetch_add(1, Ordering::SeqCst);
    }
}

fn item(id: &str, position: f64) -> Item {
    Item {
        kind: korri_surface_treaty::SurfaceListeningKind::Episode,
        episode_id: id.into(),
        album_id: None,
        title: format!("Episode {id}"),
        by: "Pod".into(),
        position_seconds: position,
        duration_seconds: Some(1200.0),
        played: false,
        published_at: Some(1_796_119_200_000.0),
    }
}

fn podcast() -> PodcastFacts {
    PodcastFacts {
        id: "p1".into(),
        title: "Pod".into(),
        episode_count: 3,
    }
}

#[test]
fn listening_is_present_with_its_levels_while_nothing_plays_and_no_source_offers() {
    // ADR 0113, amended 2026-12-09: the overlay's Sound group needs no source.
    let empty = model_of(&Snapshot::default());
    assert!(empty.now.is_none() && empty.podcasts.is_empty() && empty.up_next.is_empty());
    assert!(empty.continue_listening.is_empty() && empty.open_podcast.is_none());
    assert_eq!(
        (empty.levels.media.value, empty.levels.game.value),
        (50.0, 100.0)
    );
    let offered = Snapshot {
        podcasts: vec![podcast()],
        ..Snapshot::default()
    };
    let model = model_of(&offered);
    assert!(model.now.is_none());
    assert_eq!(model.podcasts[0].episode_count, 3);
    assert_eq!(
        (
            model.levels.media.value,
            model.levels.media.max,
            model.levels.media.step
        ),
        (50.0, 100.0, 5.0)
    );
    assert_eq!(model.levels.game.value, 100.0);
}

#[test]
fn the_snapshot_reads_in_the_treatys_words() {
    let snapshot = Snapshot {
        music: Default::default(),
        now: Some(Now {
            item: item("e1", 42.0),
            playing: false,
            problem: Some(Problem::StreamFailed),
        }),
        up_next: vec![item("e2", 0.0)],
        continue_listening: vec![item("e5", 61.0)],
        podcasts: vec![podcast()],
        open_podcast: Some(OpenPodcast::Ready {
            podcast: podcast(),
            episodes: vec![Item {
                played: true,
                ..item("e0", 0.0)
            }],
        }),
        levels: Levels {
            media: 30.0,
            game: 80.0,
        },
    };
    let model = model_of(&snapshot);
    let now = model.now.unwrap();
    assert_eq!(
        (
            now.item.item_id.as_str(),
            now.item.position_seconds,
            now.playing
        ),
        ("e1", 42.0, false)
    );
    assert_eq!(now.problem, Some(SurfaceListeningProblem::StreamFailed));
    assert!(now.item.cover.is_none(), "covers wait for a later slice");
    assert_eq!(model.up_next[0].item_id, "e2");
    assert_eq!(model.continue_listening[0].position_seconds, 61.0);
    let Some(SurfaceOpenPodcast::Ready {
        podcast: opened,
        episodes,
    }) = model.open_podcast
    else {
        panic!("ready");
    };
    assert_eq!(opened.id, "p1");
    assert!(episodes[0].played);
    assert_eq!(episodes[0].published_at, Some(1_796_119_200_000.0));
    assert_eq!(model.levels.media.value, 30.0);
    let loading = Snapshot {
        podcasts: vec![podcast()],
        open_podcast: Some(OpenPodcast::Loading {
            podcast_id: "p1".into(),
        }),
        ..Snapshot::default()
    };
    assert_eq!(
        model_of(&loading).open_podcast,
        Some(SurfaceOpenPodcast::Loading {
            podcast_id: "p1".into()
        })
    );
}

#[tokio::test]
async fn the_nine_requests_reach_the_session_and_a_change_republishes() {
    let access = Arc::new(RecordingAccess {
        snapshot: watch::channel(Snapshot::default()).0,
        requests: Mutex::new(Vec::new()),
        games: AtomicUsize::new(0),
        refreshes: Default::default(),
    });
    let notified = Arc::new(AtomicUsize::new(0));
    let count = notified.clone();
    let listening = Listening::new(
        Some(access.clone() as Arc<dyn ListeningAccess>),
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }),
    );
    let (games, game_changes) = watch::channel(());
    listening.start(Some(Arc::new(move || game_changes.clone())));
    let requests = [
        SurfaceRequest::PlayListening {
            album_id: None,
            item_id: "e1".into(),
        },
        SurfaceRequest::PauseListening,
        SurfaceRequest::ResumeListening,
        SurfaceRequest::SeekListening { seconds: 30.0 },
        SurfaceRequest::NextListening,
        SurfaceRequest::JumpListening {
            item_id: "e3".into(),
        },
        SurfaceRequest::RemoveFromUpNext {
            item_id: "e2".into(),
        },
        SurfaceRequest::OpenPodcast {
            podcast_id: "p1".into(),
        },
        SurfaceRequest::SetLevel {
            level: SurfaceLevel::Game,
            value: 40.0,
        },
    ];
    for request in requests.clone() {
        listening.try_perform(request).unwrap();
    }
    assert_eq!(
        listening.try_perform(SurfaceRequest::Retry),
        Err(SurfaceRequest::Retry)
    );
    assert_eq!(
        *access.requests.lock().unwrap(),
        [
            Request::Play {
                item_id: "e1".into()
            },
            Request::Pause,
            Request::Resume,
            Request::Seek { seconds: 30.0 },
            Request::Next,
            Request::Jump {
                item_id: "e3".into()
            },
            Request::Remove {
                item_id: "e2".into()
            },
            Request::OpenPodcast {
                podcast_id: "p1".into()
            },
            Request::SetLevel {
                level: Level::Game,
                value: 40.0
            },
        ]
    );
    access.snapshot.send_replace(Snapshot {
        podcasts: vec![podcast()],
        ..Snapshot::default()
    });
    games.send_replace(());
    for _ in 0..200 {
        if notified.load(Ordering::SeqCst) > 0 && access.games.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(
        notified.load(Ordering::SeqCst) > 0,
        "a change republishes the model"
    );
    assert_eq!(
        access.games.load(Ordering::SeqCst),
        1,
        "a game change reaches the session"
    );
    assert!(listening.model().is_some());
    // A host without listening publishes none and takes no request.
    let none = Listening::new(None, Arc::new(|| {}));
    none.try_perform(SurfaceRequest::PauseListening).unwrap();
    assert!(none.model().is_none());
}

#[tokio::test]
async fn retry_and_reload_reach_listening_while_the_gameplay_overlay_is_open() {
    use crate::surface::{
        tests::{idle_outcomes, in_memory_korrid},
        SurfaceHub,
    };
    use serde_json::json;
    use std::time::Duration;
    let mut outcomes = idle_outcomes(1);
    let frozen = json!({"launchId":"L1","gameId":"g00000","title":"Game 00000","phase":"frozen","initialHandoff":"observed"});
    outcomes.insert(
        "app.session.status".into(),
        json!({"_tag":"Ok","payload":{"active":frozen,"overlay":frozen}}),
    );
    outcomes.insert(
        "app.session.controls".into(),
        json!({"_tag":"Ok","payload":{"launchId":"L1","title":"Game 00000","groups":[]}}),
    );
    let access = Arc::new(RecordingAccess {
        snapshot: watch::channel(Snapshot::default()).0,
        requests: Default::default(),
        games: Default::default(),
        refreshes: Default::default(),
    });
    let dir = tempfile::tempdir().unwrap();
    let intent = crate::overlay_intent::OverlayIntent::default();
    let hub = SurfaceHub::new(
        in_memory_korrid(Arc::new(Mutex::new(outcomes))).with_listening(access.clone()),
        dir.path().join("private"),
        intent.subscribe(),
        Arc::default(),
    );
    hub.model("velvet").unwrap();
    *intent.lock().unwrap() = Some("L1".into());
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if matches!(
                hub.model("velvet").unwrap().presentation,
                korri_surface_treaty::SurfacePresentation::GameplayOverlay(_)
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    for (count, req) in [(1, SurfaceRequest::Retry), (2, SurfaceRequest::Reload)] {
        assert!(hub.root().overlay().is_some());
        hub.request("velvet", req).unwrap();
        assert_eq!(access.refreshes.load(Ordering::SeqCst), count);
    }
}
