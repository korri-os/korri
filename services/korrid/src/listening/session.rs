//! The device's one listening session (ADR 0106, ADR 0112, ADR 0113): what
//! plays, Up next and the position, held by one task that owns the queue,
//! the player's connection and the Kept record. Requests, player events,
//! source answers and clock ticks reach it as messages, in order; after
//! each it publishes a `Snapshot` and keeps the record on disk.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};

use korri_player_treaty::{Command, Event};
use tokio::sync::{mpsc, watch};

use super::{
    mixer::{Lookup, Mixer},
    player::{Connection, Heard, PlayerHost},
    problem::{Problem, SourceError},
    queue::{self, Queue},
    report::{Cadence, Clock},
    snapshot::{self, Snapshot},
    source::{Episode, Podcast, Report, Source},
    state::Kept,
};

fn headers(value: Option<reqwest::header::HeaderValue>) -> Option<BTreeMap<String, String>> {
    value.map(|v| {
        BTreeMap::from([(
            "Authorization".into(),
            v.to_str().expect("admitted ASCII bearer").to_owned(),
        )])
    })
}

#[path = "session_music.rs"]
mod music;
pub use music::MusicRequest;
/// What a surface asks of listening (the nine `SurfaceRequest`s).
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Play { item_id: String },
    Music(MusicRequest),
    Pause,
    Resume,
    Seek { seconds: f64 },
    Next,
    Jump { item_id: String },
    Remove { item_id: String },
    OpenPodcast { podcast_id: String },
    SetLevel { level: Level, value: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Media,
    Game,
}

/// What the session needs from the device.
pub struct Deps {
    pub source: Arc<dyn Source>,
    pub player: Arc<dyn PlayerHost>,
    pub mixer: Arc<dyn Mixer>,
    pub clock: Arc<dyn Clock>,
    /// korrid's device name, for `playback.report` (ADR 0113).
    pub device_name: Arc<dyn Fn() -> String + Send + Sync>,
    /// korrid's state directory, where the Kept record lives.
    pub state_dir: PathBuf,
}

enum Msg {
    Request(Request),
    Music(u64, music::Update),
    Tick,
    GameChanged,
    RegistryChanged,
    PodcastSources(Vec<String>),
    Crawl,
    /// Read the sources again if something they gave is missing.
    Refresh,
    /// A crawl asked every source.
    Crawled,
    Podcasts {
        source_id: String,
        result: Result<Vec<Podcast>, SourceError>,
    },
    Episodes {
        source_id: String,
        podcast_id: String,
        result: Result<Vec<Episode>, SourceError>,
    },
    Player {
        generation: u64,
        heard: Heard,
    },
    Leveled {
        generation: u64,
    },
}

/// The handle every caller holds. Cloning it shares the one session.
#[derive(Clone)]
pub struct Session {
    tx: mpsc::UnboundedSender<Msg>,
    snapshot: watch::Receiver<Snapshot>,
}

impl Session {
    /// Read the Kept record (always paused) and start the session's task.
    /// The sources' podcasts and episodes are read at once.
    pub fn spawn(deps: Deps) -> Session {
        let (tx, rx) = mpsc::unbounded_channel();
        let kept = Kept::read(&deps.state_dir);
        let actor = Actor::new(deps, tx.clone(), kept);
        let snapshot = actor.out.subscribe();
        tokio::spawn(actor.run(rx));
        let _ = tx.send(Msg::Crawl);
        // A game may run already, as after a korrid restart.
        let _ = tx.send(Msg::GameChanged);
        Session { tx, snapshot }
    }

    pub fn perform(&self, request: Request) {
        let _ = self.tx.send(Msg::Request(request));
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.borrow().clone()
    }

    pub fn changes(&self) -> watch::Receiver<Snapshot> {
        self.snapshot.clone()
    }

    /// The clock moved: a periodic report may be due.
    pub fn tick(&self) {
        let _ = self.tx.send(Msg::Tick);
    }

    /// A game started or ended: the game level goes on its streams.
    pub fn game_changed(&self) {
        let _ = self.tx.send(Msg::GameChanged);
    }

    pub(super) fn registry_changed(&self) {
        let _ = self.tx.send(Msg::RegistryChanged);
    }

    /// A person asked to try again: read the sources again when their
    /// podcasts, the kept item or an opened podcast are missing.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }
}

/// The player while its connection lasts.
struct Live {
    trusted: bool,
    generation: u64,
    connection: Connection,
    /// The item the player holds as current, once it said `loaded`.
    loaded: Option<String>,
    /// The media level is on its stream.
    leveled: bool,
}

/// Which podcast an `OpenPodcast` asked for, and what korrid has of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Open {
    Loading(String),
    Ready(String),
    Problem(String, Problem),
}

pub(super) struct Actor {
    pub(super) music: music::Music,
    podcast_reads: std::collections::BTreeSet<String>,
    deps: Deps,
    tx: mpsc::UnboundedSender<Msg>,
    out: watch::Sender<Snapshot>,
    pub(super) kept: Kept,
    /// Each source's podcasts, in the sources' order.
    pub(super) podcasts: Vec<(String, Podcast)>,
    /// (source id, podcast id) -> its episodes, as the source orders them.
    pub(super) episodes: BTreeMap<(String, String), Vec<Episode>>,
    pub(super) open: Option<Open>,
    pub(super) playing: bool,
    pub(super) problem: Option<Problem>,
    pub(super) duration: Option<f64>,
    player: Option<Live>,
    generation: u64,
    /// Play as soon as the current item is loaded and leveled.
    want_play: bool,
    seek_on_load: Option<f64>,
    cadence: Cadence,
    /// A crawl runs; another waits for it.
    crawling: bool,
    registry_change_pending: bool,
    /// A source failed in the last crawl.
    crawl_failed: bool,
    last_crawl: Option<Duration>,
    /// The empty device name was logged once.
    unnamed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// While the sources' facts are missing, the tick reads them again this often.
const RECRAWL: Duration = Duration::from_secs(30);

impl Actor {
    fn new(deps: Deps, tx: mpsc::UnboundedSender<Msg>, kept: Kept) -> Self {
        let actor = Self {
            music: Default::default(),
            podcast_reads: Default::default(),
            deps,
            tx,
            out: watch::channel(Snapshot::default()).0,
            kept,
            podcasts: Vec::new(),
            episodes: BTreeMap::new(),
            open: None,
            playing: false,
            problem: None,
            duration: None,
            player: None,
            generation: 0,
            want_play: false,
            seek_on_load: None,
            cadence: Cadence::default(),
            crawling: false,
            registry_change_pending: false,
            crawl_failed: false,
            last_crawl: None,
            unnamed: Default::default(),
        };
        actor.out.send_replace(snapshot::build(&actor));
        actor
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        while let Some(message) = rx.recv().await {
            self.handle(message).await;
            let snapshot = snapshot::build(&self);
            self.out.send_if_modified(|current| {
                let changed = *current != snapshot;
                *current = snapshot;
                changed
            });
        }
    }

    async fn handle(&mut self, message: Msg) {
        match message {
            Msg::Request(request) => self.request(request).await,
            Msg::Music(epoch, answer) => self.music_answer(epoch, answer).await,
            Msg::Tick => self.tick(),
            Msg::GameChanged => self.apply_game_level(),
            Msg::Crawl => self.crawl(),
            Msg::RegistryChanged => {
                self.music_crawl(music::Refresh::Failed);
                if self.crawling {
                    self.registry_change_pending = true;
                } else {
                    self.podcast_crawl(true);
                }
            }
            Msg::PodcastSources(ids) => {
                self.podcasts.retain(|(id, _)| ids.contains(id));
                self.episodes.retain(|(id, _), _| ids.contains(id));
                self.podcast_reads.retain(|id| ids.contains(id));
            }
            Msg::Refresh => {
                self.refresh_music();
                self.podcast_crawl(false);
            }
            Msg::Crawled => self.crawled().await,
            Msg::Podcasts { source_id, result } => self.podcasts_read(source_id, result),
            Msg::Episodes {
                source_id,
                podcast_id,
                result,
            } => self.episodes_read(source_id, podcast_id, result),
            Msg::Player { generation, heard } => {
                if self.player.as_ref().map(|live| live.generation) == Some(generation) {
                    match heard {
                        Heard::Event(event) => self.event(event).await,
                        Heard::Closed => self.closed(),
                    }
                }
            }
            Msg::Leveled { generation } => self.leveled(generation).await,
        }
    }

    // ------------------------------------------------------------ requests

    async fn request(&mut self, request: Request) {
        match request {
            Request::Play { item_id } => {
                self.music.pending = None;
                self.play(item_id).await
            }
            Request::Music(request) => self.music_request(request).await,
            Request::Pause => self.pause().await,
            Request::Resume => self.resume().await,
            Request::Seek { seconds } => self.seek(seconds).await,
            Request::Next => {
                let Some(next) = self.kept.queue.up_next.first().cloned() else {
                    if !self.kept.queue.is_empty() {
                        self.leave_current();
                        self.clear().await;
                    }
                    return;
                };
                self.jump(next).await;
            }
            Request::Jump { item_id } => self.jump(item_id).await,
            Request::Remove { item_id } => {
                if self.kept.queue.remove(&item_id) {
                    let mut n = 0;
                    self.music.planned.retain(|t| {
                        n += 1;
                        n == 1 || t.id != item_id
                    });
                    self.persist();
                }
            }
            Request::OpenPodcast { podcast_id } => self.open_podcast(podcast_id),
            Request::SetLevel { level, value } => self.set_level(level, value),
        }
    }

    /// Replace the queue: this episode, then its podcast's later unplayed
    /// episodes, forward in time (ADR 0106).
    async fn play(&mut self, item: String) {
        let Some((source_id, podcast_id)) = self.home_of(&item) else {
            eprintln!("korrid listening: no episode {item} is known");
            return;
        };
        let facts: Vec<queue::Episode> = self.episodes[&(source_id.clone(), podcast_id)]
            .iter()
            .map(Episode::queue_fact)
            .collect();
        let Some(queue) = queue::play(&facts, &item) else {
            return;
        };
        self.leave_current();
        self.music.planned.clear();
        self.kept.source_id = Some(source_id);
        self.kept.release_id = None;
        self.kept.queue = queue;
        self.start_item(item, None).await;
    }

    async fn pause(&mut self) {
        if !self.playing && !self.want_play {
            return;
        }
        self.want_play = false;
        self.playing = false;
        self.send(Command::Pause).await;
        self.kept.paused = true;
        self.report_current(false);
        self.persist();
    }

    async fn resume(&mut self) {
        let Some(now) = self.kept.queue.now.clone() else {
            return;
        };
        if self.playing {
            return;
        }
        let ready = self.problem.is_none()
            && self
                .player
                .as_ref()
                .is_some_and(|live| live.loaded.as_deref() == Some(now.as_str()));
        if ready {
            self.want_play = true;
            self.play_when_ready().await;
        } else {
            // After a restart, a failure or a lost player: load it again
            // where it stood.
            let position = self.kept.position_seconds;
            self.start_item(now, Some(position)).await;
        }
    }

    async fn seek(&mut self, seconds: f64) {
        let Some(now) = self.kept.queue.now.clone() else {
            return;
        };
        if !seconds.is_finite() {
            return;
        }
        let mut position = seconds.max(0.0);
        if let Some(duration) = self.duration {
            position = position.min(duration);
        }
        self.set_position(&now, position);
        let loaded = self
            .player
            .as_ref()
            .is_some_and(|live| live.loaded.as_deref() == Some(now.as_str()));
        if loaded {
            self.send(Command::Seek { pos: position }).await;
        } else if self.player.is_some() {
            self.seek_on_load = Some(position);
        }
        self.report_current(false);
        self.persist();
    }

    async fn jump(&mut self, item: String) {
        if !self.kept.queue.up_next.contains(&item) {
            return;
        }
        self.leave_current();
        let count = self
            .kept
            .queue
            .up_next
            .iter()
            .position(|id| id == &item)
            .unwrap()
            + 1;
        for _ in 0..count {
            self.music.planned.pop_front();
        }
        self.kept.queue.jump(&item);
        self.start_item(item, None).await;
    }

    fn open_podcast(&mut self, podcast_id: String) {
        let Some(source_id) = self
            .podcasts
            .iter()
            .find(|(_, podcast)| podcast.id == podcast_id)
            .map(|(source, _)| source.clone())
        else {
            // Not read (yet): read the sources again; `crawled` says when
            // they do not have it.
            self.open = Some(Open::Loading(podcast_id));
            self.crawl();
            return;
        };
        let cached = self
            .episodes
            .contains_key(&(source_id.clone(), podcast_id.clone()));
        self.open = Some(if cached {
            Open::Ready(podcast_id.clone())
        } else {
            Open::Loading(podcast_id.clone())
        });
        self.read_episodes(vec![(source_id, podcast_id)]);
    }

    fn set_level(&mut self, level: Level, value: f64) {
        if !value.is_finite() {
            return;
        }
        let value = value.clamp(0.0, 100.0);
        match level {
            Level::Media => {
                self.kept.levels.media = value;
                if self.player.as_ref().is_some_and(|live| live.leveled) {
                    let (mixer, unit) = (self.deps.mixer.clone(), self.deps.player.unit());
                    tokio::spawn(
                        async move { mixer.set_unit(unit, value, Lookup::Remembered).await },
                    );
                }
            }
            Level::Game => {
                self.kept.levels.game = value;
                let mixer = self.deps.mixer.clone();
                tokio::spawn(async move { mixer.set_game(value, Lookup::Remembered).await });
            }
        }
        self.persist();
    }

    /// A game's streams appear some time after the game starts, so the game
    /// level goes on them a few times.
    fn apply_game_level(&self) {
        let (mixer, level) = (self.deps.mixer.clone(), self.kept.levels.game);
        tokio::spawn(async move {
            for delay in [0, 2, 3, 5] {
                tokio::time::sleep(Duration::from_secs(delay)).await;
                mixer.set_game(level, Lookup::Anew).await;
            }
        });
    }

    // ------------------------------------------------------------ playing

    /// Make `item` the current item of the player: resolve its release's
    /// stream, start the player if none runs, and load it. It plays once it
    /// is loaded and the media level is on its stream.
    async fn start_item(&mut self, item: String, position: Option<f64>) {
        let episode = self
            .find(&item)
            .map(|(source, episode)| (source.to_owned(), episode.clone()));
        let track = self.queue_track(0, &item).map(|(t, _)| t.clone());
        let (source_id, release_id) = match &episode {
            _ if track.is_some() => (
                self.kept.source_id.clone(),
                track
                    .as_ref()
                    .and_then(|t| t.releases.first())
                    .map(|r| r.id.clone()),
            ),
            Some((source, episode)) => (
                Some(source.clone()),
                episode.release().map(|r| r.id.clone()),
            ),
            // Only the kept item may play without its episode read yet.
            None if position.is_some() && self.kept.queue.now.as_deref() == Some(item.as_str()) => {
                (self.kept.source_id.clone(), self.kept.release_id.clone())
            }
            None => (self.kept.source_id.clone(), None),
        };
        let position = position.unwrap_or_else(|| {
            episode
                .as_ref()
                .filter(|(_, episode)| !episode.played())
                .map_or(0.0, |(_, episode)| episode.position_seconds())
        });
        self.kept.source_id = source_id.clone();
        self.kept.release_id = release_id.clone();
        self.kept.position_seconds = position;
        self.kept.paused = true;
        self.duration = track
            .and_then(|t| t.duration_seconds)
            .or_else(|| episode.as_ref().and_then(|(_, e)| e.duration_seconds));
        self.problem = None;
        self.playing = false;
        self.want_play = true;
        self.persist();
        let (Some(source_id), Some(release_id)) = (source_id, release_id) else {
            self.fail(Problem::StreamFailed);
            return;
        };
        let stream = match self
            .deps
            .source
            .resolve_stream(&source_id, &release_id)
            .await
        {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("korrid listening: {release_id} did not resolve: {error:?}");
                self.send(Command::Pause).await;
                self.fail(error.into());
                return;
            }
        };
        self.seek_on_load = (position > 0.0).then_some(position);
        let load = Command::LoadCurrent {
            id: item,
            url: stream.stream.url,
            headers: headers(stream.authorization),
        };
        // A connection that ended before korrid heard of it: start the
        // player again, once.
        for _ in 0..2 {
            if !self.ensure_player().await {
                return;
            }
            if matches!(
                &load,
                Command::LoadCurrent {
                    headers: Some(_),
                    ..
                }
            ) && !self.player.as_ref().is_some_and(|p| p.trusted)
            {
                self.send(Command::Pause).await;
                self.fail(Problem::PlayerFailed);
                return;
            }
            if let Some(live) = self.player.as_mut() {
                live.loaded = None;
            }
            if self.send(load.clone()).await {
                return;
            }
            self.player = None;
        }
        self.fail(Problem::PlayerFailed);
    }

    async fn ensure_player(&mut self) -> bool {
        if self.player.is_some() {
            return true;
        }
        match self.deps.player.start().await {
            Ok(started) => {
                let trusted = started.trusted;
                self.generation += 1;
                let generation = self.generation;
                let tx = self.tx.clone();
                let connection = Connection::open(started.stream, move |heard| {
                    let _ = tx.send(Msg::Player { generation, heard });
                });
                self.player = Some(Live {
                    trusted,
                    generation,
                    connection,
                    loaded: None,
                    leveled: false,
                });
                true
            }
            Err(failure) => {
                eprintln!("korrid listening: the player did not start: {}", failure.0);
                self.fail(Problem::PlayerFailed);
                false
            }
        }
    }

    async fn event(&mut self, event: Event) {
        let now = self.kept.queue.now.clone();
        match event {
            Event::Loaded { id, dur, .. } if Some(&id) == now.as_ref() => {
                self.duration = dur.or(self.duration);
                if let Some(live) = self.player.as_mut() {
                    live.loaded = Some(id);
                }
                if let Some(pos) = self.seek_on_load.take() {
                    self.send(Command::Seek { pos }).await;
                }
                let leveled = self.player.as_ref().is_some_and(|live| live.leveled);
                if leveled {
                    self.play_when_ready().await;
                } else if let Some(live) = &self.player {
                    // A new player's node: the media level goes on it
                    // before the first sound (ADR 0112).
                    let (mixer, unit) = (self.deps.mixer.clone(), self.deps.player.unit());
                    let (level, generation, tx) =
                        (self.kept.levels.media, live.generation, self.tx.clone());
                    tokio::spawn(async move {
                        if !mixer.set_unit(unit, level, Lookup::Anew).await {
                            eprintln!("korrid listening: the player's stream did not appear; it plays without its level");
                        }
                        let _ = tx.send(Msg::Leveled { generation });
                    });
                }
            }
            Event::Started { id } if Some(&id) == now.as_ref() => {
                self.first_heard(&id);
                self.hand_next().await
            }
            Event::Position { id, pos, dur } if Some(&id) == now.as_ref() => {
                self.duration = dur.or(self.duration);
                self.set_position(&id, pos);
            }
            // Only the handed next can take over: a late switch after a
            // Jump or a Play (which take back nothing handed) is stale.
            Event::Switched { from, id, .. }
                if Some(&id) == self.kept.queue.handed_next.as_ref()
                    && Some(&from) == now.as_ref() =>
            {
                self.switched(from, id).await
            }
            Event::Ended { id } if Some(&id) == now.as_ref() => {
                self.finish_heard(true);
                self.report(
                    &id,
                    self.duration.unwrap_or(self.kept.position_seconds),
                    true,
                );
                self.advance().await;
            }
            Event::Error { id, .. } => {
                eprintln!("korrid listening: player reported an error");
                if id.is_some() && id == self.kept.queue.handed_next {
                    // The next item failed; the current plays on, and the
                    // next is loaded again as current when this one ends.
                    self.kept.queue.handed_next = None;
                } else if id.is_none() || id == now {
                    let problem = if id.is_some() {
                        Problem::StreamFailed
                    } else {
                        Problem::PlayerFailed
                    };
                    self.fail(problem);
                }
            }
            _ => {}
        }
    }

    async fn leveled(&mut self, generation: u64) {
        let Some(live) = self
            .player
            .as_mut()
            .filter(|live| live.generation == generation)
        else {
            return;
        };
        live.leveled = true;
        self.play_when_ready().await;
    }

    /// Play when the session wants it and the player holds the current item.
    async fn play_when_ready(&mut self) {
        let now = self.kept.queue.now.clone();
        let ready = self.want_play
            && self
                .player
                .as_ref()
                .is_some_and(|live| live.leveled && live.loaded.is_some() && live.loaded == now);
        if !ready {
            return;
        }
        self.want_play = false;
        if self.send(Command::Play).await {
            self.playing = true;
            self.kept.paused = false;
            self.cadence.started(self.deps.clock.now());
            self.persist();
        }
    }

    /// Hand the player its next item, once: it cannot be taken back.
    async fn hand_next(&mut self) {
        if self.kept.queue.handed_next.is_some() {
            return;
        }
        let Some(next) = self.kept.queue.next_to_hand().map(str::to_owned) else {
            return;
        };
        let track = self.queue_track(1, &next).and_then(|(t, _)| {
            Some((self.kept.source_id.clone()?, t.releases.first()?.id.clone()))
        });
        let Some((source_id, release_id)) = track.or_else(|| {
            self.find(&next).and_then(|(source, episode)| {
                episode
                    .release()
                    .map(|release| (source.to_owned(), release.id.clone()))
            })
        }) else {
            return;
        };
        let Ok(stream) = self
            .deps
            .source
            .resolve_stream(&source_id, &release_id)
            .await
        else {
            return;
        };
        if stream.authorization.is_some() && !self.player.as_ref().is_some_and(|p| p.trusted) {
            return;
        }
        if self
            .send(Command::LoadNext {
                id: next.clone(),
                url: stream.stream.url,
                headers: headers(stream.authorization),
            })
            .await
        {
            self.kept.queue.handed_next = Some(next);
            self.persist();
        }
    }

    async fn switched(&mut self, from: String, id: String) {
        if self.kept.queue.now.as_deref() == Some(from.as_str()) {
            self.finish_heard(true);
            self.report(
                &from,
                self.duration.unwrap_or(self.kept.position_seconds),
                true,
            );
        }
        if self.kept.queue.switched(&id) {
            self.music.planned.pop_front();
            self.first_heard(&id);
            let episode = self.find(&id).map(|(_, episode)| episode.clone());
            self.kept.release_id = episode
                .as_ref()
                .and_then(|e| e.release().map(|r| r.id.clone()));
            self.kept.position_seconds = 0.0;
            self.duration = episode.and_then(|e| e.duration_seconds);
            if let Some((t, _)) = self.queue_track(0, &id) {
                let dur = t.duration_seconds;
                self.kept.release_id = t.releases.first().map(|r| r.id.clone());
                self.duration = dur;
            }
            if let Some(live) = self.player.as_mut() {
                live.loaded = Some(id);
            }
            self.cadence.started(self.deps.clock.now());
            self.persist();
            self.hand_next().await;
        } else {
            // Removed after it was handed: skip it (ADR 0112).
            self.advance().await;
        }
    }

    /// The current item is over: the next plays, or listening stops.
    async fn advance(&mut self) {
        self.music.planned.pop_front();
        match self.kept.queue.ended() {
            Some(next) => self.start_item(next, None).await,
            None => self.clear().await,
        }
    }

    fn closed(&mut self) {
        self.finish_heard(false);
        let was_playing = self.playing || self.want_play;
        self.player = None;
        if was_playing {
            self.fail(Problem::PlayerFailed);
        }
    }

    fn fail(&mut self, problem: Problem) {
        self.finish_heard(false);
        self.problem = Some(problem);
        self.playing = false;
        self.want_play = false;
        self.kept.paused = true;
        self.persist();
    }

    /// Listening is empty: the player stops (ADR 0112).
    async fn clear(&mut self) {
        self.music.planned.clear();
        self.send(Command::Quit).await;
        self.player = None;
        self.deps.player.stop().await;
        let levels = self.kept.levels;
        self.kept = Kept {
            levels,
            ..Kept::default()
        };
        self.playing = false;
        self.want_play = false;
        self.problem = None;
        self.duration = None;
        self.persist();
    }

    async fn send(&mut self, command: Command) -> bool {
        match self.player.as_mut() {
            Some(live) => live.connection.send(&command).await,
            None => false,
        }
    }

    // ------------------------------------------------------------ reports

    fn tick(&mut self) {
        let now = self.deps.clock.now();
        let due = self
            .last_crawl
            .is_none_or(|last| now.saturating_sub(last) >= RECRAWL);
        if self.missing() && due {
            self.crawl();
        }
        if self.cadence.due(now, self.playing) {
            self.report_current(false);
            self.persist();
        }
    }

    fn report_current(&mut self, played: bool) {
        if let Some(now) = self.kept.queue.now.clone() {
            self.report(&now, self.kept.position_seconds, played);
        }
    }

    /// Tell the source where `episode` stands. The plugin returns the call
    /// as data; korrid performs it in the background.
    fn report(&mut self, episode: &str, seconds: f64, played: bool) {
        if self.find(episode).is_none() {
            return;
        }
        if played {
            self.mark_played(episode);
        }
        self.cadence.reported(self.deps.clock.now());
        let Some(source_id) = self.kept.source_id.clone() else {
            return;
        };
        let (source, name, episode_id, unnamed) = (
            self.deps.source.clone(),
            self.deps.device_name.clone(),
            episode.to_owned(),
            self.unnamed.clone(),
        );
        tokio::spawn(async move {
            // Reading the device name reads korrid's config: off the async threads.
            let device_name = tokio::task::spawn_blocking(move || name())
                .await
                .unwrap_or_default();
            // A source needs the name (ossicle's position.write); without
            // one korrid reports nothing, and says so once.
            if device_name.is_empty() {
                if !unnamed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    eprintln!(
                        "korrid listening: this device has no name; playback is not reported"
                    );
                }
                return;
            }
            let report = Report {
                episode_id,
                seconds,
                played,
                device_name,
            };
            if let Err(error) = source.report(&source_id, report).await {
                eprintln!("korrid listening: playback.report failed: {error:?}");
            }
        });
    }

    // ------------------------------------------------------------ sources

    /// What the sources give is missing: a read that failed, or the kept
    /// item's episode before a read has completed. A device with no source,
    /// or a source with no podcasts, misses nothing.
    fn missing(&self) -> bool {
        self.crawl_failed
            || self.kept.queue.now.as_deref().is_some_and(|now| {
                self.find(now).is_none()
                    && !self
                        .music
                        .catalog
                        .libraries
                        .contains_key(self.kept.source_id.as_deref().unwrap_or(""))
            })
    }

    fn crawl(&mut self) {
        if !self.crawling {
            self.music_crawl(music::Refresh::All);
            self.podcast_crawl(false);
        }
    }

    fn podcast_crawl(&mut self, registry_change: bool) {
        if self.crawling {
            return;
        }
        if !registry_change {
            self.podcast_reads.clear();
            self.crawl_failed = false;
        }
        let already_read = self.podcast_reads.clone();
        self.crawling = true;
        self.last_crawl = Some(self.deps.clock.now());
        let (source, tx) = (self.deps.source.clone(), self.tx.clone());
        tokio::spawn(async move {
            let listed = source.clone();
            let ids = tokio::task::spawn_blocking(move || listed.sources())
                .await
                .unwrap_or_default();
            let _ = tx.send(Msg::PodcastSources(ids.clone()));
            for source_id in ids.into_iter().filter(|id| !already_read.contains(id)) {
                let result = source.podcasts(&source_id).await;
                let listed: Vec<String> = result
                    .iter()
                    .flatten()
                    .map(|podcast| podcast.id.clone())
                    .collect();
                let _ = tx.send(Msg::Podcasts {
                    source_id: source_id.clone(),
                    result,
                });
                // Every podcast's episodes: Continue listening and the kept
                // item after a restart come from them.
                for podcast_id in listed {
                    let result = source.episodes(&source_id, &podcast_id).await;
                    let _ = tx.send(Msg::Episodes {
                        source_id: source_id.clone(),
                        podcast_id,
                        result,
                    });
                }
            }
            // After every answer of this crawl: the channel keeps order.
            let _ = tx.send(Msg::Crawled);
        });
    }

    async fn crawled(&mut self) {
        self.crawling = false;
        if std::mem::take(&mut self.registry_change_pending) {
            self.podcast_crawl(true);
            return;
        }
        if let Some(Open::Loading(id)) = &self.open {
            if !self.podcasts.iter().any(|(_, podcast)| podcast.id == *id) {
                self.open = Some(Open::Problem(id.clone(), Problem::SourceUnreachable));
            }
        }
        // Every source answered and none has the kept episode: it left its
        // feed, so listening lets it go rather than read again forever.
        let gone = self
            .kept
            .queue
            .now
            .as_deref()
            .is_some_and(|now| self.find(now).is_none());
        if gone
            && self.kept.source_id.as_ref().is_some_and(|s| {
                self.podcast_reads.contains(s) && !self.music.catalog.libraries.contains_key(s)
            })
            && !self.crawl_failed
            && !self.playing
            && !self.want_play
        {
            eprintln!("korrid listening: the kept episode is no longer in its source; listening is cleared");
            self.clear().await;
        }
    }

    fn podcasts_read(&mut self, source_id: String, result: Result<Vec<Podcast>, SourceError>) {
        let podcasts = match result {
            Ok(podcasts) => podcasts,
            Err(error) => {
                eprintln!("korrid listening: podcasts.list of {source_id} failed: {error:?}");
                self.crawl_failed = true;
                return;
            }
        };
        self.podcast_reads.insert(source_id.clone());
        self.podcasts.retain(|(source, _)| *source != source_id);
        self.podcasts.extend(
            podcasts
                .into_iter()
                .map(|podcast| (source_id.clone(), podcast)),
        );
    }

    fn read_episodes(&self, asked: Vec<(String, String)>) {
        let (source, tx) = (self.deps.source.clone(), self.tx.clone());
        tokio::spawn(async move {
            for (source_id, podcast_id) in asked {
                let result = source.episodes(&source_id, &podcast_id).await;
                let _ = tx.send(Msg::Episodes {
                    source_id,
                    podcast_id,
                    result,
                });
            }
        });
    }

    fn episodes_read(
        &mut self,
        source_id: String,
        podcast_id: String,
        result: Result<Vec<Episode>, SourceError>,
    ) {
        // An open-page read can finish after this podcast's source was removed.
        if !self
            .podcasts
            .iter()
            .any(|(id, p)| id == &source_id && p.id == podcast_id)
        {
            return;
        }
        // A read that answers turns an opened podcast's problem into its page.
        let opened = matches!(
            &self.open,
            Some(Open::Loading(id) | Open::Ready(id) | Open::Problem(id, _)) if *id == podcast_id
        );
        match result {
            Ok(episodes) => {
                self.episodes
                    .insert((source_id, podcast_id.clone()), episodes);
                if opened {
                    self.open = Some(Open::Ready(podcast_id));
                }
            }
            Err(error) => {
                eprintln!("korrid listening: episodes.list of {podcast_id} failed: {error:?}");
                self.crawl_failed = true;
                if matches!(&self.open, Some(Open::Loading(id)) if *id == podcast_id) {
                    self.open = Some(Open::Problem(podcast_id, Problem::SourceUnreachable));
                }
            }
        }
    }

    // ------------------------------------------------------------ facts

    /// An episode korrid has read, with its source id.
    pub(super) fn find(&self, episode: &str) -> Option<(&str, &Episode)> {
        self.episodes
            .iter()
            .filter(|((source, _), _)| Some(source) == self.kept.source_id.as_ref())
            .find_map(|((source, _), episodes)| {
                episodes
                    .iter()
                    .find(|e| e.id == episode)
                    .map(|e| (source.as_str(), e))
            })
    }

    fn home_of(&self, episode: &str) -> Option<(String, String)> {
        let mut found = self
            .episodes
            .iter()
            .filter(|(_, rows)| rows.iter().any(|e| e.id == episode));
        let (key, _) = found.next()?;
        found.next().is_none().then(|| key.clone())
    }

    /// Where `episode` stands, in the record and in the episodes korrid
    /// read, so Continue listening follows it.
    fn set_position(&mut self, episode: &str, seconds: f64) {
        if self.kept.queue.now.as_deref() == Some(episode) {
            self.kept.position_seconds = seconds;
        }
        self.edit_position(episode, |position| position.seconds = seconds);
    }

    fn mark_played(&mut self, episode: &str) {
        self.edit_position(episode, |position| position.played = true);
    }

    fn edit_position(&mut self, episode: &str, edit: impl Fn(&mut super::source::Position)) {
        for (_, episodes) in self
            .episodes
            .iter_mut()
            .filter(|((source, _), _)| Some(source) == self.kept.source_id.as_ref())
        {
            for e in episodes.iter_mut().filter(|e| e.id == episode) {
                let position = e.position.get_or_insert(super::source::Position {
                    seconds: 0.0,
                    played: false,
                    revision: 0,
                });
                edit(position);
            }
        }
    }

    fn persist(&self) {
        if let Err(error) = self.kept.write(&self.deps.state_dir) {
            eprintln!("korrid listening: the record was not kept: {error}");
        }
    }
}

/// The queue the session holds, for the snapshot.
impl Actor {
    pub(super) fn queue(&self) -> &Queue {
        &self.kept.queue
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
