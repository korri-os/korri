//! The session against a player over a socket pair, played by the test, a
//! configured source and a recording screen: play, pause, seek, stop, the
//! report cadence on a manual clock, the next episode at an end, PlayShow's
//! pick, the watched mark, search, Home, and a game that takes the screen.
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use futures::future::BoxFuture;
use korri_player_treaty::{Command, Event};
use korri_surface_treaty::{
    SurfaceContinueWatchingShelf, SurfaceMovieShelf, SurfaceOpenShow, SurfaceWatchingItem,
    SurfaceWatchingSearch,
};
use serde_json::json;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    net::{unix::OwnedReadHalf, unix::OwnedWriteHalf, UnixStream},
    sync::mpsc,
};

use super::*;
use crate::media::{
    mixer::RecordingMixer,
    player::PairedPlayer,
    problem::SourceError,
    release::{Resolved, Stream},
    report::ManualClock,
};
use crate::watching::{
    screen::RecordingScreen,
    source::{Found as SourceFound, Movies, Shows},
};

const SOURCE: &str = "@dev:jellyfin";
const UNIT: &str = "korri-watching-player.service";

fn movie(id: &str, seconds: f64) -> Movie {
    serde_json::from_value(json!({"id": id, "title": format!("Movie {id}"),
        "durationSeconds": 5400.0, "position": {"seconds": seconds, "played": false},
        "coverUrl": format!("http://jellyfin.lan/Items/{id}/Images/Primary"),
        "releases": [{"id": id, "audio": false, "format": "atFetch"}]}))
    .unwrap()
}

fn episode(id: &str, number: u32, seconds: f64, played: bool) -> Episode {
    serde_json::from_value(json!({"id": id, "showId": "s1", "seasonId": "n1",
        "title": format!("Episode {number}"), "seasonNumber": 1, "episodeNumber": number,
        "durationSeconds": 1500.0, "position": {"seconds": seconds, "played": played},
        "releases": [{"id": id, "audio": false, "format": "atFetch"}]}))
    .unwrap()
}

fn show() -> Show {
    serde_json::from_value(json!({"id": "s1", "title": "The Show"})).unwrap()
}

#[derive(Clone, Default)]
struct ConfiguredSource {
    episodes: Arc<Mutex<Vec<Episode>>>,
    reports: Arc<Mutex<Vec<Report>>>,
    marks: Arc<Mutex<Vec<(String, bool)>>>,
    resume_reads: Arc<AtomicUsize>,
    pages: Arc<Mutex<Vec<Option<String>>>>,
    /// Every read fails, as a source that does not answer.
    down: Arc<std::sync::atomic::AtomicBool>,
}

impl ConfiguredSource {
    fn read<T: Send + 'static>(&self, value: T) -> BoxFuture<'static, Result<T, SourceError>> {
        let down = self.down.load(Ordering::SeqCst);
        Box::pin(async move {
            if down {
                Err(SourceError::Unreachable)
            } else {
                Ok(value)
            }
        })
    }
}

impl Source for ConfiguredSource {
    fn sources(&self) -> Vec<Offer> {
        vec![Offer {
            id: SOURCE.into(),
            movies: true,
            shows: true,
        }]
    }
    fn movies(
        &self,
        _: &str,
        cursor: Option<String>,
    ) -> BoxFuture<'static, Result<Movies, SourceError>> {
        self.pages.lock().unwrap().push(cursor.clone());
        // Two pages, as `movies.list` is paged by cursor.
        let page = match cursor.as_deref() {
            None => Movies {
                movies: vec![movie("m1", 0.0)],
                cursor: Some("two".into()),
            },
            _ => Movies {
                movies: vec![movie("m2", 0.0)],
                cursor: None,
            },
        };
        self.read(page)
    }
    fn shows(&self, _: &str, _: Option<String>) -> BoxFuture<'static, Result<Shows, SourceError>> {
        self.read(Shows {
            shows: vec![show()],
            cursor: None,
        })
    }
    fn seasons(&self, _: &str, _: &str) -> BoxFuture<'static, Result<Vec<Season>, SourceError>> {
        let season = serde_json::from_value(
            json!({"id": "n1", "showId": "s1", "title": "Season 1", "seasonNumber": 1}),
        )
        .unwrap();
        self.read(vec![season])
    }
    fn episodes(&self, _: &str, _: &str) -> BoxFuture<'static, Result<Vec<Episode>, SourceError>> {
        let episodes = self.episodes.lock().unwrap().clone();
        self.read(episodes)
    }
    fn resume(&self, _: &str) -> BoxFuture<'static, Result<Vec<Item>, SourceError>> {
        self.resume_reads.fetch_add(1, Ordering::SeqCst);
        let row = Item::Movie {
            movie: movie("m9", 600.0),
        };
        self.read(vec![row])
    }
    fn resolve_stream(
        &self,
        _: &str,
        release_id: &str,
    ) -> BoxFuture<'static, Result<Resolved, SourceError>> {
        let url = format!("http://jellyfin.lan/Videos/{release_id}/stream?static=true");
        Box::pin(async move {
            Ok(Resolved {
                stream: Stream {
                    url,
                    content_type: None,
                    headers: None,
                },
                headers: None,
            })
        })
    }
    fn report(&self, _: &str, report: Report) -> BoxFuture<'static, Result<(), SourceError>> {
        self.reports.lock().unwrap().push(report);
        Box::pin(async { Ok(()) })
    }
    fn set_played(
        &self,
        _: &str,
        item_id: &str,
        played: bool,
    ) -> BoxFuture<'static, Result<(), SourceError>> {
        self.marks.lock().unwrap().push((item_id.into(), played));
        Box::pin(async { Ok(()) })
    }
    fn search(&self, _: &str, text: &str) -> BoxFuture<'static, Result<SourceFound, SourceError>> {
        let found = SourceFound {
            movies: vec![movie(&format!("found-{text}"), 0.0)],
            shows: vec![show()],
        };
        self.read(found)
    }
}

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
    screen: RecordingScreen,
    mixer: RecordingMixer,
    clock: ManualClock,
}

fn bench() -> Bench {
    bench_with(ConfiguredSource::default())
}

fn bench_with(source: ConfiguredSource) -> Bench {
    *source.episodes.lock().unwrap() = vec![
        episode("e1", 1, 0.0, true),
        episode("e2", 2, 0.0, false),
        episode("e3", 3, 0.0, false),
    ];
    let (tx, ends) = mpsc::unbounded_channel();
    let stops = Arc::new(AtomicUsize::new(0));
    let (screen, mixer, clock) = (
        RecordingScreen::default(),
        RecordingMixer::default(),
        ManualClock::default(),
    );
    let session = Session::spawn(Deps {
        source: Arc::new(source.clone()),
        player: Arc::new(PairedPlayer {
            ends: tx,
            player_id: "@korri:player/video".into(),
            stops: stops.clone(),
            refuse: Default::default(),
            unit: UNIT,
        }),
        mixer: Arc::new(mixer.clone()),
        clock: Arc::new(clock.clone()),
        device_name: Arc::new(|| "thor".to_owned()),
        screen: Arc::new(screen.clone()),
        listening: Arc::new(screen.clone()),
        pictures: Arc::default(),
        fetch: Arc::new(|_, _| Box::pin(async { Err("no pictures in this test".into()) })),
    });
    Bench {
        session,
        source,
        ends,
        stops,
        screen,
        mixer,
        clock,
    }
}

impl Bench {
    async fn until(&self, what: &str, test: impl FnMut(&SurfaceWatching) -> bool) {
        let mut changes = self.session.changes();
        if tokio::time::timeout(Duration::from_secs(5), changes.wait_for(test))
            .await
            .is_err()
        {
            panic!("watching never showed {what}: {:?}", self.session.model());
        }
    }

    async fn read(&self) {
        self.until("its shelves", |m| {
            matches!(&m.movies, Some(SurfaceMovieShelf::Ready { movies }) if movies.len() == 2)
                && matches!(
                    &m.continue_watching,
                    Some(SurfaceContinueWatchingShelf::Ready { .. })
                )
        })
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

    /// Answer as a player until `item` plays.
    async fn plays(&self, player: &mut TestPlayer, item: &str) {
        assert_eq!(
            player.expect().await,
            Command::LoadCurrent {
                id: item.into(),
                url: format!("http://jellyfin.lan/Videos/{item}/stream?static=true"),
                headers: None,
            }
        );
        player
            .say(Event::Loaded {
                id: item.into(),
                dur: Some(1500.0),
                seekable: true,
            })
            .await;
        loop {
            match player.expect().await {
                Command::Play => break,
                Command::Seek { .. } => {}
                other => panic!("{other:?}"),
            }
        }
        self.until("it playing", |m| m.now.as_ref().is_some_and(|n| n.playing))
            .await;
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
}

fn report(item: ReportedItem, seconds: f64, played: bool) -> Report {
    Report {
        item,
        seconds,
        played,
        device_name: "thor".into(),
    }
}

#[tokio::test]
async fn a_movie_plays_pauses_seeks_reports_and_stops_on_the_main_display() {
    let mut bench = bench();
    bench.read().await;
    assert_eq!(
        *bench.source.pages.lock().unwrap(),
        [None, Some("two".into())]
    );
    bench.session.perform(Request::Play {
        item_id: "m9".into(),
    });
    let mut player = bench.player().await;
    assert_eq!(
        player.expect().await,
        Command::LoadCurrent {
            id: "m9".into(),
            url: "http://jellyfin.lan/Videos/m9/stream?static=true".into(),
            headers: None,
        }
    );
    player
        .say(Event::Loaded {
            id: "m9".into(),
            dur: Some(5400.0),
            seekable: true,
        })
        .await;
    // The started movie resumes where the source says it stands.
    assert_eq!(player.expect().await, Command::Seek { pos: 600.0 });
    assert_eq!(player.expect().await, Command::Play);
    bench
        .until("it playing", |m| m.now.as_ref().is_some_and(|n| n.playing))
        .await;
    assert_eq!(bench.screen.asked()[..2], ["pause listening", "show"]);
    assert!(bench.screen.awake.load(Ordering::SeqCst));
    // The media level went on the player's stream before it played.
    assert_eq!(*bench.mixer.set.lock().unwrap(), [(UNIT.to_owned(), 40.0)]);

    player
        .say(Event::Position {
            id: "m9".into(),
            pos: 700.0,
            dur: None,
        })
        .await;
    bench
        .until("the position", |m| {
            matches!(&m.now, Some(now) if matches!(&now.item,
                SurfaceWatchingItem::Movie { movie } if movie.position_seconds == 700.0))
        })
        .await;
    bench.clock.advance(Duration::from_secs(30));
    bench.session.tick();
    let movie_id = || ReportedItem::MovieId("m9".into());
    assert_eq!(bench.reports(1).await, [report(movie_id(), 700.0, false)]);

    bench.session.perform(Request::Pause);
    assert_eq!(player.expect().await, Command::Pause);
    bench.session.perform(Request::Seek { seconds: 900.0 });
    assert_eq!(player.expect().await, Command::Seek { pos: 900.0 });
    assert!(!bench.screen.awake.load(Ordering::SeqCst), "paused");
    let reads = bench.source.resume_reads.load(Ordering::SeqCst);
    bench.session.perform(Request::Stop);
    assert_eq!(player.expect().await, Command::Quit);
    bench
        .until("nothing on the screen", |m| m.now.is_none())
        .await;
    assert_eq!(
        bench.reports(4).await[1..],
        [
            report(movie_id(), 700.0, false),
            report(movie_id(), 900.0, false),
            report(movie_id(), 900.0, false),
        ]
    );
    assert_eq!(bench.stops.load(Ordering::SeqCst), 1);
    assert!(bench.screen.asked().contains(&"hide"));
    for _ in 0..100 {
        if bench.source.resume_reads.load(Ordering::SeqCst) > reads {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("Continue watching was not read again after the stop");
}

#[tokio::test]
async fn play_show_picks_the_episode_and_the_next_one_plays_at_its_end() {
    let mut bench = bench();
    bench.read().await;
    bench.session.perform(Request::PlayShow {
        show_id: "s1".into(),
    });
    let mut player = bench.player().await;
    // e1 is played: the first unplayed after it.
    bench.plays(&mut player, "e2").await;
    player.say(Event::Ended { id: "e2".into() }).await;
    bench.plays(&mut player, "e3").await;
    let reports = bench.reports(1).await;
    assert_eq!(
        reports[0],
        report(ReportedItem::EpisodeId("e2".into()), 1500.0, true)
    );
    let model = bench.session.model();
    let Some(SurfaceWatchingItem::Episode {
        show_title,
        episode,
    }) = model.now.map(|now| now.item)
    else {
        panic!("an episode plays");
    };
    assert_eq!(
        (show_title.as_str(), episode.id.as_str()),
        ("The Show", "e3")
    );
    // The last episode ends: watching ends.
    player.say(Event::Ended { id: "e3".into() }).await;
    assert_eq!(player.expect().await, Command::Quit);
    bench
        .until("nothing on the screen", |m| m.now.is_none())
        .await;
}

#[test]
fn play_show_takes_the_started_episode_else_after_the_last_played_else_the_first() {
    let ids = |episodes: &[Episode]| reads::pick(episodes).map(|e| e.id.clone());
    let started = [
        episode("a", 1, 0.0, true),
        episode("b", 2, 0.0, false),
        episode("c", 3, 300.0, false),
    ];
    assert_eq!(ids(&started).as_deref(), Some("c"));
    let gap = [
        episode("a", 1, 0.0, false),
        episode("b", 2, 0.0, true),
        episode("c", 3, 0.0, false),
    ];
    assert_eq!(ids(&gap).as_deref(), Some("c"));
    let all = [episode("a", 1, 0.0, true), episode("b", 2, 0.0, true)];
    assert_eq!(ids(&all).as_deref(), Some("a"));
    assert_eq!(ids(&[]), None);
}

#[tokio::test]
async fn a_game_that_holds_the_screen_refuses_watching_and_a_starting_game_stops_it() {
    let mut bench = bench();
    bench.read().await;
    bench.screen.game.store(true, Ordering::SeqCst);
    bench.session.perform(Request::Play {
        item_id: "m1".into(),
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(bench.ends.try_recv().is_err(), "no player started");
    assert!(bench.session.model().now.is_none());

    bench.screen.game.store(false, Ordering::SeqCst);
    bench.session.perform(Request::Play {
        item_id: "m1".into(),
    });
    let mut player = bench.player().await;
    bench.plays(&mut player, "m1").await;
    let session = bench.session.clone();
    tokio::task::spawn_blocking(move || session.game_starting(Duration::from_secs(5)))
        .await
        .unwrap();
    assert_eq!(player.expect().await, Command::Quit, "stopped first");
    bench
        .until("nothing on the screen", |m| m.now.is_none())
        .await;
    assert_eq!(
        bench.reports(1).await,
        [report(ReportedItem::MovieId("m1".into()), 0.0, false)]
    );
}

#[tokio::test]
async fn home_pauses_and_gives_the_shell_the_screen_only_on_one_display() {
    let mut bench = bench();
    bench.read().await;
    assert!(!bench.session.leave().await, "nothing plays");
    bench.session.perform(Request::Play {
        item_id: "m1".into(),
    });
    let mut player = bench.player().await;
    bench.plays(&mut player, "m1").await;
    bench.screen.companion.store(true, Ordering::SeqCst);
    assert!(
        !bench.session.leave().await,
        "the companion display keeps the shell"
    );
    bench.screen.companion.store(false, Ordering::SeqCst);
    assert!(bench.session.leave().await);
    assert_eq!(player.expect().await, Command::Pause);
    assert_eq!(bench.screen.asked().last(), Some(&"shell"));
    // Resume gives the movie the screen again.
    bench.session.perform(Request::Resume);
    assert_eq!(player.expect().await, Command::Play);
    assert_eq!(bench.screen.asked().last(), Some(&"show"));
}

#[tokio::test]
async fn shows_open_with_their_episodes_and_marks_and_search_reach_the_source() {
    let bench = bench();
    bench.read().await;
    bench.session.perform(Request::OpenShow {
        show_id: "s1".into(),
    });
    bench
        .until("the show", |m| {
            matches!(&m.open_show, Some(SurfaceOpenShow::Ready { episodes, seasons, .. })
                if episodes.len() == 3 && seasons.len() == 1)
        })
        .await;
    let reads = bench.source.resume_reads.load(Ordering::SeqCst);
    bench.session.perform(Request::SetPlayed {
        item_id: "e2".into(),
        played: true,
    });
    for _ in 0..100 {
        if bench.source.resume_reads.load(Ordering::SeqCst) > reads {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*bench.source.marks.lock().unwrap(), [("e2".into(), true)]);
    assert!(bench.source.resume_reads.load(Ordering::SeqCst) > reads);

    bench.session.perform(Request::Search {
        text: "dune".into(),
    });
    bench
        .until("the results", |m| {
            matches!(&m.search, Some(SurfaceWatchingSearch::Ready { text, movies, shows })
                if text == "dune" && movies[0].id == "found-dune" && shows.len() == 1)
        })
        .await;
    bench.session.perform(Request::OpenMovie {
        movie_id: "found-dune".into(),
    });
    bench.until("the movie", |m| m.open_movie.is_some()).await;
    assert!(matches!(
        bench.session.model().open_movie,
        Some(korri_surface_treaty::SurfaceOpenMovie::Ready { .. })
    ));
}

#[tokio::test]
async fn retry_reads_again_every_watching_read_that_ended_in_a_problem() {
    let source = ConfiguredSource::default();
    source.down.store(true, Ordering::SeqCst);
    let bench = bench_with(source);
    bench.session.perform(Request::OpenMovie {
        movie_id: "m1".into(),
    });
    bench.session.perform(Request::OpenShow {
        show_id: "s1".into(),
    });
    let unreachable = korri_surface_treaty::SurfaceListeningProblem::SourceUnreachable;
    bench
        .until("the shelves in problem", |m| {
            matches!(m.movies, Some(SurfaceMovieShelf::Problem { .. }))
        })
        .await;
    bench.session.perform(Request::Search {
        text: "dune".into(),
    });
    bench
        .until("every read in problem", |m| {
            matches!(m.continue_watching, Some(SurfaceContinueWatchingShelf::Problem { problem }) if problem == unreachable)
                && matches!(m.movies, Some(SurfaceMovieShelf::Problem { .. }))
                && matches!(m.shows, Some(korri_surface_treaty::SurfaceShowShelf::Problem { .. }))
                && matches!(m.open_movie, Some(korri_surface_treaty::SurfaceOpenMovie::Problem { .. }))
                && matches!(m.open_show, Some(SurfaceOpenShow::Problem { .. }))
                && matches!(m.search, Some(SurfaceWatchingSearch::Problem { .. }))
        })
        .await;
    // The source answers again; Velvet's Try again sends the generic Retry.
    bench.source.down.store(false, Ordering::SeqCst);
    bench.session.refresh();
    bench
        .until("every read ready", |m| {
            matches!(&m.continue_watching, Some(SurfaceContinueWatchingShelf::Ready { items }) if items.len() == 1)
                && matches!(&m.movies, Some(SurfaceMovieShelf::Ready { movies }) if movies.len() == 2)
                && matches!(&m.shows, Some(korri_surface_treaty::SurfaceShowShelf::Ready { shows }) if shows.len() == 1)
                && matches!(&m.open_movie, Some(korri_surface_treaty::SurfaceOpenMovie::Ready { movie }) if movie.id == "m1")
                && matches!(&m.open_show, Some(SurfaceOpenShow::Ready { episodes, .. }) if episodes.len() == 3)
                && matches!(&m.search, Some(SurfaceWatchingSearch::Ready { text, .. }) if text == "dune")
        })
        .await;
}
