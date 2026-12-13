//! The session against a player over a socket pair, played by the test,
//! and a configured source: play, switched, ended, the handed-next skip, a
//! restart that stays paused, the report cadence on a manual clock, levels
//! and failures.
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use futures::future::BoxFuture;
use korri_player_treaty::{Command, Event};
use serde_json::json;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::{unix::OwnedReadHalf, unix::OwnedWriteHalf, UnixStream},
    sync::mpsc,
};

use super::*;
use crate::listening::{
    music::{Album, Albums, HistoryRow, Track, TrackEvent},
    source::{Podcast, Stream},
    state::{Kept, Levels},
};
use crate::media::{mixer::RecordingMixer, player::PairedPlayer, report::ManualClock};

const SOURCE: &str = "@dev:ossicle";

/// A source with configured podcasts, episodes and streams. It records
/// every report; `unreachable` makes every stream fail.
#[derive(Clone, Default)]
struct ConfiguredSource {
    albums: Vec<(Album, Vec<Track>)>,
    // Additional enabled single-page sources, which can change while the session runs.
    other_catalogs: Arc<Mutex<BTreeMap<String, Result<Album, SourceError>>>>,
    catalog_reads: Arc<Mutex<Vec<String>>>,
    failed_tracks: Arc<Mutex<Vec<String>>>,
    asked_tracks: Arc<Mutex<Vec<String>>>,
    track_delay: Duration,
    track_gates: BTreeMap<String, Arc<tokio::sync::Semaphore>>,
    active_tracks: Arc<AtomicUsize>,
    peak_tracks: Arc<AtomicUsize>,
    history_down: Arc<AtomicBool>,
    albums_down: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<TrackEvent>>>,
    player_id: Option<String>,
    podcasts: Vec<Podcast>,
    podcasts_disabled: Arc<AtomicBool>,
    episodes: BTreeMap<String, Vec<Episode>>,
    reports: Arc<Mutex<Vec<Report>>>,
    unreachable: Arc<AtomicBool>,
    /// When set, `podcasts.list` fails, as a source that is down.
    down: Arc<AtomicBool>,
    /// How many times `podcasts.list` was asked.
    reads: Arc<AtomicUsize>,
}

impl Source for ConfiguredSource {
    fn sources(&self) -> Vec<String> {
        if self.podcasts_disabled.load(Ordering::SeqCst) {
            vec![]
        } else {
            vec![SOURCE.into()]
        }
    }
    fn music_sources(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .other_catalogs
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        if !self.albums.is_empty() {
            ids.push("@dev:pyxis".into());
        }
        ids
    }
    fn albums(
        &self,
        source: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Albums, SourceError>> {
        if cursor.is_none() {
            self.catalog_reads.lock().unwrap().push(source.to_owned());
        }
        if source != "@dev:pyxis" {
            let result = self
                .other_catalogs
                .lock()
                .unwrap()
                .get(source)
                .cloned()
                .unwrap_or(Err(SourceError::Unreachable));
            return Box::pin(async move {
                result.map(|album| Albums {
                    albums: vec![album],
                    cursor: None,
                })
            });
        }
        if self.albums_down.load(Ordering::SeqCst) {
            return Box::pin(async { Err(SourceError::Unreachable) });
        }
        let i: usize = cursor.map_or(0, |s| s.parse().unwrap());
        let albums = vec![self.albums[i].0.clone()];
        let cursor = (i + 1 < self.albums.len()).then(|| (i + 1).to_string());
        Box::pin(async move { Ok(Albums { albums, cursor }) })
    }
    fn tracks(
        &self,
        _: &str,
        album: &Album,
    ) -> BoxFuture<'static, Result<Vec<Track>, SourceError>> {
        self.asked_tracks.lock().unwrap().push(album.id.clone());
        if self.failed_tracks.lock().unwrap().contains(&album.id) {
            return Box::pin(async { Err(SourceError::Unreachable) });
        }
        let rows = self
            .albums
            .iter()
            .find(|(a, _)| a == album)
            .unwrap()
            .1
            .clone();
        let (active, peak, delay, gate) = (
            self.active_tracks.clone(),
            self.peak_tracks.clone(),
            self.track_delay,
            self.track_gates.get(&album.id).cloned(),
        );
        Box::pin(async move {
            let reading = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(reading, Ordering::SeqCst);
            if let Some(gate) = gate {
                gate.acquire().await.unwrap().forget();
            }
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(rows)
        })
    }
    fn history(&self, _: &str) -> BoxFuture<'static, Result<Vec<HistoryRow>, SourceError>> {
        if self.history_down.load(Ordering::SeqCst) {
            return Box::pin(async { Err(SourceError::CredentialUnauthorized) });
        }
        let rows = self
            .events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .map(|e| HistoryRow {
                track_id: e.track_id.clone(),
                album_id: e.album_id.clone(),
            })
            .collect();
        Box::pin(async move { Ok(rows) })
    }
    fn report_track(
        &self,
        _: &str,
        event: TrackEvent,
    ) -> BoxFuture<'static, Result<(), SourceError>> {
        self.events.lock().unwrap().push(event);
        Box::pin(async { Ok(()) })
    }
    fn podcasts(&self, _: &str) -> BoxFuture<'static, Result<Vec<Podcast>, SourceError>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let podcasts = if self.down.load(Ordering::SeqCst) {
            Err(SourceError::Unreachable)
        } else {
            Ok(self.podcasts.clone())
        };
        Box::pin(async move { podcasts })
    }
    fn episodes(
        &self,
        _: &str,
        podcast: &str,
    ) -> BoxFuture<'static, Result<Vec<Episode>, SourceError>> {
        let episodes = self
            .episodes
            .get(podcast)
            .cloned()
            .ok_or(SourceError::Unreachable);
        Box::pin(async move { episodes })
    }
    fn resolve_stream(
        &self,
        source: &str,
        release: &str,
    ) -> BoxFuture<'static, Result<super::super::source::Resolved, SourceError>> {
        let result = if self.unreachable.load(Ordering::SeqCst) {
            Err(SourceError::Unreachable)
        } else {
            Ok(super::super::source::Resolved {
                stream: Stream {
                    url: if source == "@dev:pyxis" {
                        format!("https://music.test/{release}")
                    } else {
                        format!("http://ossicle.example.net{release}")
                    },
                    content_type: None,
                    headers: None,
                },
                headers: (source == "@dev:pyxis")
                    .then(|| [("Authorization".to_owned(), "Bearer fixture".to_owned())].into()),
            })
        };
        Box::pin(async move { result })
    }
    fn report(&self, _: &str, report: Report) -> BoxFuture<'static, Result<(), SourceError>> {
        self.reports.lock().unwrap().push(report);
        Box::pin(async { Ok(()) })
    }
}

fn episode(id: &str, day: u32, played: bool, seconds: f64) -> Episode {
    serde_json::from_value(json!({
        "id": id, "podcastId": "p1", "title": format!("Episode {id}"),
        "publishedAt": format!("2026-11-{day:02}T08:00:00Z"), "durationSeconds": 1200.0,
        "position": {"seconds": seconds, "played": played, "revision": 1},
        "releases": [{"id": format!("/audio/{id}"), "audio": true, "format": {"known": "audio/mpeg"}}]
    }))
    .unwrap()
}

fn source() -> ConfiguredSource {
    ConfiguredSource {
        podcasts: vec![Podcast {
            id: "p1".into(),
            title: "Pod".into(),
            cover_url: None,
            episode_count: 5,
        }],
        episodes: BTreeMap::from([(
            "p1".to_owned(),
            // Newest first, as ossicle orders them. e4 is played; e2 is started.
            vec![
                episode("e4", 5, true, 1200.0),
                episode("e3", 4, false, 0.0),
                episode("e2", 3, false, 300.0),
                episode("e1", 2, false, 0.0),
                episode("e0", 1, false, 0.0),
            ],
        )]),
        ..Default::default()
    }
}

/// The test's side of the player: it reads korrid's commands and answers.
struct TestPlayer {
    lines: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
}

impl TestPlayer {
    async fn expect(&mut self) -> Command {
        let line = tokio::time::timeout(Duration::from_secs(5), self.lines.next_line())
            .await
            .expect("korrid sent a command")
            .unwrap()
            .expect("the connection is open");
        korri_player_treaty::decode(&line).unwrap()
    }
    async fn say(&mut self, event: Event) {
        self.writer
            .write_all(korri_player_treaty::encode(&event).as_bytes())
            .await
            .unwrap();
    }
}

struct Bench {
    session: Session,
    source: ConfiguredSource,
    ends: mpsc::UnboundedReceiver<UnixStream>,
    stops: Arc<AtomicUsize>,
    refuse: Arc<AtomicBool>,
    mixer: RecordingMixer,
    clock: ManualClock,
    dir: tempfile::TempDir,
}

fn bench_in(dir: tempfile::TempDir, source: ConfiguredSource) -> Bench {
    bench_named(dir, source, "thor")
}

fn bench_named(dir: tempfile::TempDir, source: ConfiguredSource, name: &'static str) -> Bench {
    let (tx, ends) = mpsc::unbounded_channel();
    let (stops, refuse) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let (mixer, clock) = (RecordingMixer::default(), ManualClock::default());
    let session = Session::spawn(Deps {
        source: Arc::new(source.clone()),
        player: Arc::new(PairedPlayer {
            ends: tx,
            player_id: source
                .player_id
                .clone()
                .unwrap_or_else(|| "@dev:player/player".into()),
            stops: stops.clone(),
            refuse: refuse.clone(),
            unit: "korri-listening-player.service",
        }),
        mixer: Arc::new(mixer.clone()),
        clock: Arc::new(clock.clone()),
        device_name: Arc::new(move || name.to_owned()),
        state_dir: dir.path().to_owned(),
    });
    Bench {
        session,
        source,
        ends,
        stops,
        refuse,
        mixer,
        clock,
        dir,
    }
}

fn bench() -> Bench {
    bench_in(tempfile::tempdir().unwrap(), source())
}

impl Bench {
    async fn until(&self, what: &str, test: impl FnMut(&Snapshot) -> bool) -> Snapshot {
        let mut changes = self.session.changes();
        let shown = match tokio::time::timeout(Duration::from_secs(5), changes.wait_for(test)).await
        {
            Ok(Ok(shown)) => shown.clone(),
            _ => panic!(
                "listening never showed {what}: {:?}",
                self.session.snapshot()
            ),
        };
        shown
    }

    /// Wait until the source's episodes are read.
    async fn read(&self) {
        self.until("its episodes", |s| s.continue_listening.len() == 1)
            .await;
    }

    async fn player(&mut self) -> TestPlayer {
        let end = tokio::time::timeout(Duration::from_secs(5), self.ends.recv())
            .await
            .expect("korrid started the player")
            .unwrap();
        let (reader, writer) = end.into_split();
        TestPlayer {
            lines: BufReader::new(reader).lines(),
            writer,
        }
    }

    /// Play `item` and answer as a player until it plays; with the
    /// commands korrid sent between `loaded` and `play`.
    async fn play_seen(&mut self, item: &str) -> (TestPlayer, Vec<Command>) {
        self.read().await;
        self.session.perform(Request::Play {
            item_id: item.into(),
        });
        let mut player = self.player().await;
        assert_eq!(
            player.expect().await,
            Command::LoadCurrent {
                headers: None,
                id: item.into(),
                url: format!("http://ossicle.example.net/audio/{item}")
            }
        );
        player
            .say(Event::Loaded {
                id: item.into(),
                dur: Some(1200.0),
                seekable: true,
            })
            .await;
        let mut between = Vec::new();
        loop {
            match player.expect().await {
                Command::Play => return (player, between),
                other => between.push(other),
            }
        }
    }

    async fn play(&mut self, item: &str) -> TestPlayer {
        let (player, between) = self.play_seen(item).await;
        assert!(between.is_empty(), "{between:?}");
        player
    }

    async fn reports(&self, count: usize) -> Vec<Report> {
        for _ in 0..500 {
            let reports = self.source.reports.lock().unwrap().clone();
            if reports.len() >= count {
                return reports;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "expected {count} reports: {:?}",
            self.source.reports.lock().unwrap()
        );
    }

    fn kept(&self) -> Kept {
        Kept::read(self.dir.path())
    }
}

/// The levels set on the player's stream, in order.
fn player_levels(mixer: &RecordingMixer) -> Vec<f64> {
    mixer
        .set
        .lock()
        .unwrap()
        .iter()
        .filter(|(unit, _)| unit == "korri-listening-player.service")
        .map(|(_, level)| *level)
        .collect()
}

fn ids(items: &[crate::listening::snapshot::Item]) -> Vec<&str> {
    items.iter().map(|item| item.episode_id.as_str()).collect()
}

#[tokio::test]
async fn play_replaces_the_queue_sets_the_media_level_first_and_hands_the_next() {
    let mut bench = bench();
    let mut player = bench.play("e1").await;
    // The level went on the player's stream before Play.
    assert_eq!(player_levels(&bench.mixer), [50.0]);
    let shown = bench
        .until("e1 playing", |s| {
            s.now.as_ref().is_some_and(|now| now.playing)
        })
        .await;
    let now = shown.now.unwrap();
    assert_eq!(
        (now.item.episode_id.as_str(), now.item.by.as_str()),
        ("e1", "Pod")
    );
    // Later unplayed episodes, forward in time; e4 is played, e0 older.
    assert_eq!(ids(&shown.up_next), ["e2", "e3"]);
    player.say(Event::Started { id: "e1".into() }).await;
    assert_eq!(
        player.expect().await,
        Command::LoadNext {
            headers: None,
            id: "e2".into(),
            url: "http://ossicle.example.net/audio/e2".into()
        }
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    let kept = bench.kept();
    // What was handed is the player's, not the record's (ADR 0113 D).
    assert_eq!(kept.queue.handed_next, None);
    assert_eq!(kept.release_id.as_deref(), Some("/audio/e1"));
    // `Kept::read` always says paused; the record itself says playing.
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(bench.dir.path().join("listening.json")).unwrap())
            .unwrap();
    assert_eq!(record["paused"], false);
}

#[tokio::test]
async fn switched_moves_on_reports_the_end_and_the_newest_ends_listening() {
    let mut bench = bench();
    let (mut player, between) = bench.play_seen("e2").await;
    // A started episode resumes where it stood: seek after load, then play.
    assert_eq!(between, [Command::Seek { pos: 300.0 }]);
    player.say(Event::Started { id: "e2".into() }).await;
    assert!(matches!(player.expect().await, Command::LoadNext { id, .. } if id == "e3"));
    player
        .say(Event::Switched {
            from: "e2".into(),
            id: "e3".into(),
            gapless: true,
        })
        .await;
    let reports = bench.reports(1).await;
    assert_eq!(
        (reports[0].episode_id.as_str(), reports[0].played),
        ("e2", true)
    );
    assert_eq!(reports[0].device_name, "thor");
    let shown = bench
        .until("e3 as now", |s| {
            s.now.as_ref().is_some_and(|n| n.item.episode_id == "e3")
        })
        .await;
    assert!(shown.up_next.is_empty());
    // e2 is played now, so it leaves Continue listening.
    assert!(shown.continue_listening.is_empty());
    player.say(Event::Ended { id: "e3".into() }).await;
    assert_eq!(player.expect().await, Command::Quit);
    bench.until("listening empty", |s| s.now.is_none()).await;
    assert_eq!(
        bench.stops.load(Ordering::SeqCst),
        1,
        "the unit stops when listening clears"
    );
    let reports = bench.reports(2).await;
    assert_eq!(
        (reports[1].episode_id.as_str(), reports[1].played),
        ("e3", true)
    );
    assert!(bench.kept().queue.is_empty());
    assert!(bench.kept().source_id.is_none());
}

#[tokio::test]
async fn ended_without_a_handed_next_loads_the_next_as_current() {
    let mut bench = bench();
    let mut player = bench.play("e1").await;
    player.say(Event::Ended { id: "e1".into() }).await;
    assert!(matches!(player.expect().await, Command::LoadCurrent { id, .. } if id == "e2"));
    player
        .say(Event::Loaded {
            id: "e2".into(),
            dur: None,
            seekable: true,
        })
        .await;
    assert_eq!(player.expect().await, Command::Seek { pos: 300.0 });
    // The same player keeps its level: no second lookup.
    assert_eq!(player.expect().await, Command::Play);
    assert_eq!(player_levels(&bench.mixer).len(), 1);
}

#[tokio::test]
async fn a_handed_next_removed_from_up_next_is_skipped_on_switch() {
    let mut bench = bench();
    let mut player = bench.play("e1").await;
    player.say(Event::Started { id: "e1".into() }).await;
    assert!(matches!(player.expect().await, Command::LoadNext { id, .. } if id == "e2"));
    bench.session.perform(Request::Remove {
        item_id: "e2".into(),
    });
    bench
        .until("e2 removed", |s| ids(&s.up_next) == ["e3"])
        .await;
    player
        .say(Event::Switched {
            from: "e1".into(),
            id: "e2".into(),
            gapless: true,
        })
        .await;
    assert!(matches!(player.expect().await, Command::LoadCurrent { id, .. } if id == "e3"));
    bench
        .until("e3 as now", |s| {
            s.now.as_ref().is_some_and(|n| n.item.episode_id == "e3")
        })
        .await;
}

#[tokio::test]
async fn jump_and_next_drop_what_comes_before() {
    let mut bench = bench();
    let mut player = bench.play("e0").await;
    bench
        .until("up next", |s| ids(&s.up_next) == ["e1", "e2", "e3"])
        .await;
    bench.session.perform(Request::Jump {
        item_id: "e2".into(),
    });
    assert!(matches!(player.expect().await, Command::LoadCurrent { id, .. } if id == "e2"));
    bench
        .until("e3 after e2", |s| ids(&s.up_next) == ["e3"])
        .await;
    bench.session.perform(Request::Next);
    assert!(matches!(player.expect().await, Command::LoadCurrent { id, .. } if id == "e3"));
    bench.session.perform(Request::Next);
    assert_eq!(player.expect().await, Command::Quit);
    bench.until("listening empty", |s| s.now.is_none()).await;
}

#[tokio::test]
async fn a_restart_keeps_the_item_and_position_paused_and_resume_plays_from_there() {
    let dir = tempfile::tempdir().unwrap();
    Kept {
        source_id: Some(SOURCE.into()),
        queue: Queue {
            now: Some("e1".into()),
            up_next: vec!["e3".into()],
            handed_next: Some("e3".into()),
        },
        release_id: Some("/audio/e1".into()),
        position_seconds: 612.0,
        paused: false,
        levels: Levels {
            media: 30.0,
            game: 80.0,
        },
    }
    .write(dir.path())
    .unwrap();
    let mut bench = bench_in(dir, source());
    let shown = bench.until("the kept item", |s| s.now.is_some()).await;
    let now = shown.now.unwrap();
    assert!(!now.playing, "never plays by itself");
    assert_eq!(
        (now.item.episode_id.as_str(), now.item.position_seconds),
        ("e1", 612.0)
    );
    assert_eq!(ids(&shown.up_next), ["e3"]);
    assert_eq!(
        shown.levels,
        Levels {
            media: 30.0,
            game: 80.0
        }
    );
    assert!(bench.ends.try_recv().is_err(), "no player starts by itself");
    bench.session.perform(Request::Resume);
    let mut player = bench.player().await;
    assert!(matches!(player.expect().await, Command::LoadCurrent { id, .. } if id == "e1"));
    player
        .say(Event::Loaded {
            id: "e1".into(),
            dur: Some(1200.0),
            seekable: true,
        })
        .await;
    assert_eq!(player.expect().await, Command::Seek { pos: 612.0 });
    assert_eq!(player.expect().await, Command::Play);
    assert_eq!(player_levels(&bench.mixer), [30.0]);
}

#[tokio::test]
async fn reports_go_on_pause_on_seek_and_every_30_seconds_of_play() {
    let mut bench = bench();
    let mut player = bench.play("e1").await;
    player
        .say(Event::Position {
            id: "e1".into(),
            pos: 42.0,
            dur: Some(1200.0),
        })
        .await;
    bench
        .until("position 42", |s| {
            s.now
                .as_ref()
                .is_some_and(|n| n.item.position_seconds == 42.0)
        })
        .await;
    bench.clock.advance(Duration::from_secs(29));
    bench.session.tick();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(bench.source.reports.lock().unwrap().is_empty());
    bench.clock.advance(Duration::from_secs(1));
    bench.session.tick();
    let reports = bench.reports(1).await;
    assert_eq!((reports[0].seconds, reports[0].played), (42.0, false));
    bench.clock.advance(Duration::from_secs(10));
    bench.session.perform(Request::Seek { seconds: 100.0 });
    assert_eq!(player.expect().await, Command::Seek { pos: 100.0 });
    assert_eq!(bench.reports(2).await[1].seconds, 100.0);
    bench.session.perform(Request::Pause);
    assert_eq!(player.expect().await, Command::Pause);
    let reports = bench.reports(3).await;
    assert_eq!((reports[2].seconds, reports[2].played), (100.0, false));
    // Paused: no periodic report.
    bench.clock.advance(Duration::from_secs(60));
    bench.session.tick();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(bench.source.reports.lock().unwrap().len(), 3);
    assert!(bench.kept().paused);
    assert_eq!(bench.kept().position_seconds, 100.0);
}

#[tokio::test]
async fn levels_persist_and_reach_the_mixer() {
    let mut bench = bench();
    let _player = bench.play("e1").await;
    bench.session.perform(Request::SetLevel {
        level: Level::Media,
        value: 70.0,
    });
    bench.session.perform(Request::SetLevel {
        level: Level::Game,
        value: 140.0,
    });
    bench
        .until("levels", |s| {
            s.levels
                == Levels {
                    media: 70.0,
                    game: 100.0,
                }
        })
        .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let set = bench.mixer.set.lock().unwrap().clone();
    assert!(
        set.contains(&("korri-listening-player.service".to_owned(), 70.0)),
        "{set:?}"
    );
    assert!(set.contains(&("game".to_owned(), 100.0)), "{set:?}");
    assert_eq!(
        bench.kept().levels,
        Levels {
            media: 70.0,
            game: 100.0
        }
    );
}

#[tokio::test]
async fn failures_show_as_problems_and_leave_listening_paused() {
    let mut bench = bench();
    bench.source.unreachable.store(true, Ordering::SeqCst);
    bench.read().await;
    bench.session.perform(Request::Play {
        item_id: "e1".into(),
    });
    let shown = bench
        .until("a problem", |s| {
            s.now.as_ref().is_some_and(|n| n.problem.is_some())
        })
        .await;
    assert_eq!(shown.now.unwrap().problem, Some(Problem::SourceUnreachable));
    bench.source.unreachable.store(false, Ordering::SeqCst);
    bench.refuse.store(true, Ordering::SeqCst);
    bench.session.perform(Request::Resume);
    bench
        .until("player failed", |s| {
            s.now
                .as_ref()
                .is_some_and(|n| n.problem == Some(Problem::PlayerFailed))
        })
        .await;
    bench.refuse.store(false, Ordering::SeqCst);
    bench.session.perform(Request::Resume);
    let mut player = bench.player().await;
    assert!(matches!(player.expect().await, Command::LoadCurrent { .. }));
    player
        .say(Event::Error {
            id: Some("e1".into()),
            kind: "http".into(),
            message: "404".into(),
        })
        .await;
    let shown = bench
        .until("stream failed", |s| {
            s.now
                .as_ref()
                .is_some_and(|n| n.problem == Some(Problem::StreamFailed))
        })
        .await;
    assert!(!shown.now.unwrap().playing);
    // The player went away: korrid starts it again on the next need.
    drop(player);
    bench.session.perform(Request::Resume);
    let mut player = bench.player().await;
    assert!(matches!(player.expect().await, Command::LoadCurrent { id, .. } if id == "e1"));
}

#[tokio::test]
async fn an_opened_podcast_loads_then_shows_its_episodes() {
    let bench = bench();
    bench.until("podcasts", |s| !s.podcasts.is_empty()).await;
    bench.session.perform(Request::OpenPodcast {
        podcast_id: "p1".into(),
    });
    let shown = bench
        .until("p1 ready", |s| {
            matches!(
                s.open_podcast,
                Some(crate::listening::snapshot::OpenPodcast::Ready { .. })
            )
        })
        .await;
    let Some(crate::listening::snapshot::OpenPodcast::Ready { podcast, episodes }) =
        shown.open_podcast
    else {
        unreachable!()
    };
    assert_eq!((podcast.id.as_str(), podcast.episode_count), ("p1", 5));
    assert_eq!(ids(&episodes), ["e4", "e3", "e2", "e1", "e0"]);
    bench.session.perform(Request::OpenPodcast {
        podcast_id: "missing".into(),
    });
    bench
        .until("a problem", |s| {
            matches!(
                s.open_podcast,
                Some(crate::listening::snapshot::OpenPodcast::Problem { .. })
            )
        })
        .await;
}

#[tokio::test]
async fn a_late_switched_after_a_jump_changes_nothing() {
    let mut bench = bench();
    let mut player = bench.play("e0").await;
    player.say(Event::Started { id: "e0".into() }).await;
    assert!(matches!(player.expect().await, Command::LoadNext { id, .. } if id == "e1"));
    bench.session.perform(Request::Jump {
        item_id: "e3".into(),
    });
    assert!(matches!(player.expect().await, Command::LoadCurrent { id, .. } if id == "e3"));
    // The player switched to the handed e1 before it read the jump.
    player
        .say(Event::Switched {
            from: "e0".into(),
            id: "e1".into(),
            gapless: true,
        })
        .await;
    player
        .say(Event::Loaded {
            id: "e3".into(),
            dur: None,
            seekable: true,
        })
        .await;
    assert_eq!(
        player.expect().await,
        Command::Play,
        "e3 plays; nothing loads again"
    );
    let shown = bench
        .until("e3 playing", |s| s.now.as_ref().is_some_and(|n| n.playing))
        .await;
    assert_eq!(shown.now.unwrap().item.episode_id, "e3");
    assert!(shown.up_next.is_empty());
}

#[tokio::test]
async fn a_source_down_at_start_is_read_again_on_a_tick_and_on_open() {
    let dir = tempfile::tempdir().unwrap();
    Kept {
        source_id: Some(SOURCE.into()),
        queue: Queue {
            now: Some("e1".into()),
            up_next: Vec::new(),
            handed_next: None,
        },
        release_id: Some("/audio/e1".into()),
        position_seconds: 5.0,
        paused: true,
        levels: Levels::default(),
    }
    .write(dir.path())
    .unwrap();
    let source = source();
    source.down.store(true, Ordering::SeqCst);
    let bench = bench_in(dir, source);
    // Opened while down: it loads, and the crawl says the source has none.
    bench.session.perform(Request::OpenPodcast {
        podcast_id: "p1".into(),
    });
    bench
        .until("a problem", |s| {
            matches!(
                s.open_podcast,
                Some(crate::listening::snapshot::OpenPodcast::Problem { .. })
            )
        })
        .await;
    assert!(
        bench.session.snapshot().now.is_none(),
        "the kept item waits for its episode"
    );
    bench.source.down.store(false, Ordering::SeqCst);
    // Within 30 s of the last read, a tick does not read again.
    bench.clock.advance(Duration::from_secs(10));
    bench.session.tick();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(bench.session.snapshot().podcasts.is_empty());
    bench.clock.advance(Duration::from_secs(20));
    bench.session.tick();
    let shown = bench.until("the kept item", |s| s.now.is_some()).await;
    assert_eq!(shown.now.unwrap().item.episode_id, "e1");
    // Opening again finds it now.
    bench.session.perform(Request::OpenPodcast {
        podcast_id: "p1".into(),
    });
    bench
        .until("p1 ready", |s| {
            matches!(
                s.open_podcast,
                Some(crate::listening::snapshot::OpenPodcast::Ready { .. })
            )
        })
        .await;
}

#[tokio::test]
async fn an_open_podcast_while_down_reads_the_sources_again() {
    let source = source();
    source.down.store(true, Ordering::SeqCst);
    let bench = bench_in(tempfile::tempdir().unwrap(), source);
    bench
        .until("the first read", |s| s.podcasts.is_empty())
        .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    bench.source.down.store(false, Ordering::SeqCst);
    bench.session.perform(Request::OpenPodcast {
        podcast_id: "p1".into(),
    });
    bench
        .until("p1 ready", |s| {
            matches!(
                s.open_podcast,
                Some(crate::listening::snapshot::OpenPodcast::Ready { .. })
            )
        })
        .await;
}

#[tokio::test]
async fn the_game_level_goes_on_at_start_for_a_game_that_runs_already() {
    let bench = bench();
    for _ in 0..200 {
        if bench
            .mixer
            .set
            .lock()
            .unwrap()
            .iter()
            .any(|(unit, level)| unit == "game" && *level == 100.0)
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!(
        "no game level at start: {:?}",
        bench.mixer.set.lock().unwrap()
    );
}

fn kept_now(dir: &std::path::Path, now: &str) {
    Kept {
        source_id: Some(SOURCE.into()),
        queue: Queue {
            now: Some(now.into()),
            up_next: Vec::new(),
            handed_next: None,
        },
        release_id: Some(format!("/audio/{now}")),
        position_seconds: 5.0,
        paused: true,
        levels: Levels::default(),
    }
    .write(dir)
    .unwrap();
}

/// Tick past the re-read period twice; the number of `podcasts.list` asks.
async fn reads_after_two_periods(bench: &Bench) -> usize {
    for _ in 0..2 {
        bench.clock.advance(Duration::from_secs(31));
        bench.session.tick();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bench.source.reads.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_source_with_no_podcasts_is_not_read_again_and_again() {
    let empty = ConfiguredSource {
        podcasts: Vec::new(),
        ..source()
    };
    let bench = bench_in(tempfile::tempdir().unwrap(), empty);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(reads_after_two_periods(&bench).await, 1);
}

#[tokio::test]
async fn a_kept_episode_that_left_its_feed_clears_listening_once_read() {
    let dir = tempfile::tempdir().unwrap();
    kept_now(dir.path(), "gone");
    let mut bench = bench_in(dir, source());
    bench.read().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(bench.kept().queue.is_empty(), "the kept item is let go");
    assert!(bench.kept().source_id.is_none());
    assert!(bench.ends.try_recv().is_err(), "no player starts");
    assert_eq!(reads_after_two_periods(&bench).await, 1);
}

#[tokio::test]
async fn a_failed_read_keeps_the_kept_item_and_reads_again() {
    let dir = tempfile::tempdir().unwrap();
    kept_now(dir.path(), "e1");
    let source = source();
    source.down.store(true, Ordering::SeqCst);
    let bench = bench_in(dir, source);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(bench.kept().queue.now.as_deref(), Some("e1"));
    assert_eq!(reads_after_two_periods(&bench).await, 3);
}

#[tokio::test]
async fn retry_after_a_podcast_problem_shows_the_podcast() {
    let source = source();
    source.down.store(true, Ordering::SeqCst);
    let bench = bench_in(tempfile::tempdir().unwrap(), source);
    bench.session.perform(Request::OpenPodcast {
        podcast_id: "p1".into(),
    });
    bench
        .until("a problem", |s| {
            matches!(
                s.open_podcast,
                Some(crate::listening::snapshot::OpenPodcast::Problem { .. })
            )
        })
        .await;
    bench.source.down.store(false, Ordering::SeqCst);
    bench.session.refresh();
    bench
        .until("p1 ready", |s| {
            matches!(
                s.open_podcast,
                Some(crate::listening::snapshot::OpenPodcast::Ready { .. })
            )
        })
        .await;
}

#[tokio::test]
async fn a_device_without_a_name_reports_nothing() {
    let mut bench = bench_named(tempfile::tempdir().unwrap(), source(), "");
    let mut player = bench.play("e1").await;
    bench.session.perform(Request::Pause);
    assert_eq!(player.expect().await, Command::Pause);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(bench.source.reads.load(Ordering::SeqCst) >= 1);
    assert!(bench.source.reports.lock().unwrap().is_empty());
}

#[path = "music_session_tests.rs"]
mod music_tests;
