//! The device's one watching session (ADR 0123): the movie or episode on the
//! main display, the shelves a source gives, and the movie or show a person
//! opened. One task owns it; requests, player events, source answers and
//! clock ticks reach it as messages, in order, and after each it publishes
//! the treaty's `SurfaceWatching`. korrid keeps nothing on disk: the source
//! keeps the position and the watched mark (point 4).

use std::{collections::BTreeMap, sync::Arc};

use korri_player_treaty::{Command, Event};
use korri_surface_treaty::SurfaceWatching;
use tokio::sync::{mpsc, watch};

use super::{
    pictures::{Fetch, Pictures},
    screen::{Listening, Screen},
    source::{release, Episode, Item, Movie, Offer, Report, ReportedItem, Season, Show, Source},
};
use crate::media::{
    mixer::{Lookup, Mixer},
    player::{Connection, Heard, PlayerHost},
    problem::Problem,
    report::{Cadence, Clock},
};

#[path = "reads.rs"]
mod reads;

/// What a surface asks of watching (the eleven `SurfaceRequest`s).
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    OpenMovie { movie_id: String },
    OpenShow { show_id: String },
    Play { item_id: String },
    PlayShow { show_id: String },
    Pause,
    Resume,
    Seek { seconds: f64 },
    Stop,
    Next,
    SetPlayed { item_id: String, played: bool },
    Search { text: String },
}

/// What the session needs from the device.
pub struct Deps {
    pub source: Arc<dyn Source>,
    pub player: Arc<dyn PlayerHost>,
    pub mixer: Arc<dyn Mixer>,
    pub clock: Arc<dyn Clock>,
    /// korrid's device name, for `playback.report`.
    pub device_name: Arc<dyn Fn() -> String + Send + Sync>,
    pub screen: Arc<dyn Screen>,
    pub listening: Arc<dyn Listening>,
    pub pictures: Arc<Pictures>,
    pub fetch: Fetch,
}

pub(super) enum Msg {
    Request(Request),
    Tick,
    Refresh,
    RegistryChanged,
    /// The media level moved (listening's `SetLevel`).
    Level(f64),
    /// Home: pause and give the shell the screen, on one display.
    Leave(tokio::sync::oneshot::Sender<bool>),
    /// A game starts: watching stops first and reports.
    GameStarting(std::sync::mpsc::Sender<()>),
    Read(reads::Answer),
    Pictures,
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
    model: watch::Receiver<SurfaceWatching>,
}

impl Session {
    /// Start the session's task; the sources' shelves are read at once.
    pub fn spawn(deps: Deps) -> Session {
        let (tx, rx) = mpsc::unbounded_channel();
        let actor = Actor::new(deps, tx.clone());
        let model = actor.out.subscribe();
        tokio::spawn(actor.run(rx));
        let _ = tx.send(Msg::Refresh);
        Session { tx, model }
    }

    pub fn perform(&self, request: Request) {
        let _ = self.tx.send(Msg::Request(request));
    }

    pub fn model(&self) -> SurfaceWatching {
        self.model.borrow().clone()
    }

    pub fn changes(&self) -> watch::Receiver<SurfaceWatching> {
        self.model.clone()
    }

    /// The clock moved: a periodic report may be due.
    pub fn tick(&self) {
        let _ = self.tx.send(Msg::Tick);
    }

    /// Retry and Reload: read the sources again, and every read a person
    /// asked for that ended in a problem.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }

    pub fn registry_changed(&self) {
        let _ = self.tx.send(Msg::RegistryChanged);
    }

    /// The media level moved.
    pub fn level(&self, value: f64) {
        let _ = self.tx.send(Msg::Level(value));
    }

    /// Home pressed with no game: true when watching paused and gave the
    /// shell the screen, false when it holds no screen to give.
    pub async fn leave(&self) -> bool {
        let (done, answer) = tokio::sync::oneshot::channel();
        if self.tx.send(Msg::Leave(done)).is_err() {
            return false;
        }
        answer.await.unwrap_or(false)
    }

    /// A game starts: stop watching and report, waiting at most `within`.
    /// Blocking: call it off the async threads.
    pub fn game_starting(&self, within: std::time::Duration) {
        let (done, stopped) = std::sync::mpsc::channel();
        if self.tx.send(Msg::GameStarting(done)).is_ok() {
            let _ = stopped.recv_timeout(within);
        }
    }
}

/// The player while its connection lasts.
struct Live {
    trusted: bool,
    generation: u64,
    connection: Connection,
    /// The item the player holds, once it said `loaded`.
    loaded: Option<String>,
    /// The media level is on its stream.
    leveled: bool,
}

/// The item on the screen.
#[derive(Clone, Debug)]
pub(super) struct Now {
    pub(super) source: String,
    pub(super) item: Item,
    pub(super) position: f64,
    pub(super) duration: Option<f64>,
    pub(super) playing: bool,
    pub(super) problem: Option<Problem>,
}

/// One read a person asked for, and what korrid has of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Open<T> {
    Loading(String),
    Ready(String, T),
    Problem(String, Problem),
}

/// An opened show: its facts, seasons and every episode.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ShowPage {
    pub(super) show: Show,
    pub(super) seasons: Vec<Season>,
    pub(super) episodes: Vec<Episode>,
}

/// Search results, each with its source.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Found {
    pub(super) movies: Vec<(String, Movie)>,
    pub(super) shows: Vec<(String, Show)>,
}

pub(super) struct Actor {
    pub(super) deps: Deps,
    pub(super) tx: mpsc::UnboundedSender<Msg>,
    out: watch::Sender<SurfaceWatching>,
    pub(super) offers: Vec<Offer>,
    /// A crawl runs; its answers carry this epoch.
    pub(super) crawl: Option<u64>,
    pub(super) epoch: u64,
    pub(super) movies: BTreeMap<String, Result<Vec<Movie>, Problem>>,
    pub(super) shows: BTreeMap<String, Result<Vec<Show>, Problem>>,
    pub(super) resume: BTreeMap<String, Result<Vec<Item>, Problem>>,
    pub(super) open_movie: Option<Open<Movie>>,
    pub(super) open_show: Option<Open<ShowPage>>,
    pub(super) search: Option<Open<Found>>,
    /// (source, show id) -> every episode, in the source's order.
    pub(super) episodes: BTreeMap<(String, String), Vec<Episode>>,
    pub(super) now: Option<Now>,
    player: Option<Live>,
    generation: u64,
    want_play: bool,
    seek_on_load: Option<f64>,
    cadence: Cadence,
    level: f64,
    /// Reports go out one at a time, in the order korrid made them, so a
    /// source never stores an older position after a newer one.
    reports: mpsc::UnboundedSender<Outgoing>,
}

/// One report waiting for its turn.
struct Outgoing {
    source_id: String,
    item: ReportedItem,
    seconds: f64,
    played: bool,
}

/// Send each report after the one before it has finished.
async fn send_reports(
    mut queue: mpsc::UnboundedReceiver<Outgoing>,
    source: Arc<dyn Source>,
    name: Arc<dyn Fn() -> String + Send + Sync>,
) {
    let mut unnamed = false;
    while let Some(outgoing) = queue.recv().await {
        // Reading the device name reads korrid's config: off the async threads.
        let name = name.clone();
        let device_name = tokio::task::spawn_blocking(move || name())
            .await
            .unwrap_or_default();
        if device_name.is_empty() {
            if !unnamed {
                unnamed = true;
                eprintln!("korrid watching: this device has no name; playback is not reported");
            }
            continue;
        }
        let report = Report {
            item: outgoing.item,
            seconds: outgoing.seconds,
            played: outgoing.played,
            device_name,
        };
        if let Err(error) = source.report(&outgoing.source_id, report).await {
            eprintln!("korrid watching: playback.report failed: {error:?}");
        }
    }
}

impl Actor {
    fn new(deps: Deps, tx: mpsc::UnboundedSender<Msg>) -> Self {
        let level = deps.listening.media_level();
        let (reports, queue) = mpsc::unbounded_channel();
        tokio::spawn(send_reports(
            queue,
            deps.source.clone(),
            deps.device_name.clone(),
        ));
        let actor = Self {
            deps,
            tx,
            out: watch::channel(SurfaceWatching::default()).0,
            offers: Vec::new(),
            crawl: None,
            epoch: 0,
            movies: BTreeMap::new(),
            shows: BTreeMap::new(),
            resume: BTreeMap::new(),
            open_movie: None,
            open_show: None,
            search: None,
            episodes: BTreeMap::new(),
            now: None,
            player: None,
            generation: 0,
            want_play: false,
            seek_on_load: None,
            cadence: Cadence::default(),
            level,
            reports,
        };
        actor.out.send_replace(super::model::build(&actor));
        actor
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        while let Some(message) = rx.recv().await {
            self.handle(message).await;
            let model = super::model::build(&self);
            self.out.send_if_modified(|current| {
                let changed = *current != model;
                *current = model;
                changed
            });
        }
    }

    async fn handle(&mut self, message: Msg) {
        match message {
            Msg::Request(request) => self.request(request).await,
            Msg::Tick => self.tick(),
            Msg::Refresh => self.retry(),
            Msg::RegistryChanged => self.start_crawl(),
            Msg::Level(value) => self.set_level(value),
            Msg::Leave(done) => {
                let _ = done.send(self.leave().await);
            }
            Msg::GameStarting(done) => {
                if self.now.is_some() {
                    eprintln!("korrid watching: a game starts; watching stops");
                    self.stop().await;
                }
                let _ = done.send(());
            }
            Msg::Read(answer) => self.answer(answer).await,
            Msg::Pictures => {}
            Msg::Player { generation, heard } => {
                if self.player.as_ref().map(|live| live.generation) == Some(generation) {
                    match heard {
                        Heard::Event(event) => self.event(event).await,
                        Heard::Closed => self.closed(),
                    }
                }
            }
            Msg::Leveled { generation } => {
                if let Some(live) = self
                    .player
                    .as_mut()
                    .filter(|live| live.generation == generation)
                {
                    live.leveled = true;
                    self.play_when_ready().await;
                }
            }
        }
    }

    async fn request(&mut self, request: Request) {
        match request {
            Request::OpenMovie { movie_id } => self.open_movie(movie_id),
            Request::OpenShow { show_id } => self.open_show(show_id),
            Request::Play { item_id } => match self.find(&item_id) {
                Some((source, item)) => {
                    // The item it replaces is reported where it stood.
                    self.report_now(false);
                    self.start(source, item, None).await
                }
                None => eprintln!("korrid watching: no movie or episode {item_id} is known"),
            },
            Request::PlayShow { show_id } => self.play_show(show_id).await,
            Request::Pause => self.pause().await,
            Request::Resume => self.resume().await,
            Request::Seek { seconds } => self.seek(seconds).await,
            Request::Stop => self.stop().await,
            Request::Next => {
                if let Some(next) = self.next_episode().await {
                    self.report_now(false);
                    self.start(next.0, next.1, Some(0.0)).await;
                }
            }
            Request::SetPlayed { item_id, played } => self.set_played(item_id, played),
            Request::Search { text } => self.search(text),
        }
    }

    // ------------------------------------------------------------ playing

    /// Put `item` on the screen: its release's stream in the player, from
    /// `position` or else where the source says it stands.
    pub(super) async fn start(&mut self, source: String, item: Item, position: Option<f64>) {
        if self.deps.screen.game_holds().await {
            eprintln!("korrid watching: a game holds the screen; watching does not start");
            return;
        }
        let (releases, stands, duration) = match &item {
            Item::Movie { movie } => (&movie.releases, &movie.position, movie.duration_seconds),
            Item::Episode { episode, .. } => (
                &episode.releases,
                &episode.position,
                episode.duration_seconds,
            ),
        };
        let release_id = release(releases).map(|release| release.id.clone());
        let position = position.unwrap_or_else(|| {
            stands
                .as_ref()
                .filter(|stands| !stands.played)
                .map_or(0.0, |stands| stands.seconds)
        });
        // ADR 0123, point 7: listening pauses and stays paused.
        self.deps.listening.pause();
        self.now = Some(Now {
            source: source.clone(),
            item: item.clone(),
            position,
            duration,
            playing: false,
            problem: None,
        });
        self.want_play = true;
        let Some(release_id) = release_id else {
            self.fail(Problem::StreamFailed);
            return;
        };
        let stream = match self.deps.source.resolve_stream(&source, &release_id).await {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("korrid watching: {release_id} did not resolve: {error:?}");
                self.send(Command::Pause).await;
                self.fail(error.into());
                return;
            }
        };
        self.seek_on_load = (position > 0.0).then_some(position);
        let load = Command::LoadCurrent {
            id: item.id().to_owned(),
            url: stream.stream.url,
            headers: stream.headers,
        };
        // A connection that ended before korrid heard of it: start the
        // player again, once.
        for _ in 0..2 {
            if !self.ensure_player().await {
                return;
            }
            let protected = matches!(
                &load,
                Command::LoadCurrent {
                    headers: Some(_),
                    ..
                }
            );
            if protected && !self.player.as_ref().is_some_and(|live| live.trusted) {
                self.send(Command::Pause).await;
                self.fail(Problem::PlayerFailed);
                return;
            }
            if let Some(live) = self.player.as_mut() {
                live.loaded = None;
            }
            if self.send(load.clone()).await {
                self.deps.screen.show().await;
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
                self.generation += 1;
                let (generation, tx) = (self.generation, self.tx.clone());
                let connection = Connection::open(started.stream, move |heard| {
                    let _ = tx.send(Msg::Player { generation, heard });
                });
                self.player = Some(Live {
                    trusted: started.trusted,
                    generation,
                    connection,
                    loaded: None,
                    leveled: false,
                });
                true
            }
            Err(failure) => {
                eprintln!("korrid watching: the player did not start: {}", failure.0);
                self.fail(Problem::PlayerFailed);
                false
            }
        }
    }

    async fn event(&mut self, event: Event) {
        let current = self.now.as_ref().map(|now| now.item.id().to_owned());
        match event {
            Event::Loaded { id, dur, .. } if Some(&id) == current.as_ref() => {
                if let Some(now) = self.now.as_mut() {
                    now.duration = dur.or(now.duration);
                }
                if let Some(live) = self.player.as_mut() {
                    live.loaded = Some(id);
                }
                if let Some(pos) = self.seek_on_load.take() {
                    self.send(Command::Seek { pos }).await;
                }
                if self.player.as_ref().is_some_and(|live| live.leveled) {
                    self.play_when_ready().await;
                } else if let Some(live) = &self.player {
                    // The media level goes on the new player's stream
                    // before the first sound (ADR 0112).
                    let (mixer, unit) = (self.deps.mixer.clone(), self.deps.player.unit());
                    let (level, generation, tx) = (self.level, live.generation, self.tx.clone());
                    tokio::spawn(async move {
                        if !mixer.set_unit(unit, level, Lookup::Anew).await {
                            eprintln!("korrid watching: the player's stream did not appear; it plays without its level");
                        }
                        let _ = tx.send(Msg::Leveled { generation });
                    });
                }
            }
            Event::Position { id, pos, dur } if Some(&id) == current.as_ref() => {
                if let Some(now) = self.now.as_mut() {
                    now.position = pos;
                    now.duration = dur.or(now.duration);
                }
            }
            Event::Ended { id } if Some(&id) == current.as_ref() => self.ended().await,
            Event::Error { id, .. } if id.is_none() || id == current => {
                eprintln!("korrid watching: the player reported an error");
                self.fail(if id.is_some() {
                    Problem::StreamFailed
                } else {
                    Problem::PlayerFailed
                });
            }
            _ => {}
        }
    }

    /// Play when the session wants it and the player holds the item.
    async fn play_when_ready(&mut self) {
        let current = self.now.as_ref().map(|now| now.item.id().to_owned());
        let ready = self.want_play
            && self.player.as_ref().is_some_and(|live| {
                live.leveled && live.loaded.is_some() && live.loaded == current
            });
        if !ready {
            return;
        }
        self.want_play = false;
        if self.send(Command::Play).await {
            if let Some(now) = self.now.as_mut() {
                now.playing = true;
            }
            self.deps.screen.awake(true);
            self.cadence.started(self.deps.clock.now());
        }
    }

    /// The item played to its end: the next episode of its show plays, or
    /// watching ends.
    async fn ended(&mut self) {
        if let Some(now) = self.now.as_mut() {
            now.position = now.duration.unwrap_or(now.position);
        }
        self.report_now(true);
        match self.next_episode().await {
            Some((source, episode)) => self.start(source, episode, Some(0.0)).await,
            None => self.clear().await,
        }
    }

    async fn pause(&mut self) {
        let playing = self.now.as_ref().is_some_and(|now| now.playing);
        if !playing && !self.want_play {
            return;
        }
        self.want_play = false;
        self.send(Command::Pause).await;
        if let Some(now) = self.now.as_mut() {
            now.playing = false;
        }
        self.deps.screen.awake(false);
        self.report_now(false);
    }

    async fn resume(&mut self) {
        let Some(now) = self.now.clone() else {
            return;
        };
        if now.playing {
            return;
        }
        let ready = now.problem.is_none()
            && self
                .player
                .as_ref()
                .is_some_and(|live| live.loaded.as_deref() == Some(now.item.id()));
        if ready {
            // ADR 0123: Resume gives the movie the screen again.
            self.deps.screen.show().await;
            self.want_play = true;
            self.play_when_ready().await;
        } else {
            self.start(now.source, now.item, Some(now.position)).await;
        }
    }

    async fn seek(&mut self, seconds: f64) {
        let Some(now) = self.now.as_mut() else {
            return;
        };
        if !seconds.is_finite() {
            return;
        }
        let mut position = seconds.max(0.0);
        if let Some(duration) = now.duration {
            position = position.min(duration);
        }
        now.position = position;
        let id = now.item.id().to_owned();
        let loaded = self
            .player
            .as_ref()
            .is_some_and(|live| live.loaded.as_deref() == Some(id.as_str()));
        if loaded {
            self.send(Command::Seek { pos: position }).await;
        } else if self.player.is_some() {
            self.seek_on_load = Some(position);
        }
        self.report_now(false);
    }

    /// End watching: report where it stands and give the screen back.
    pub(super) async fn stop(&mut self) {
        if self.now.is_none() {
            return;
        }
        self.report_now(false);
        self.clear().await;
    }

    /// Home on one display (ADR 0123): pause and give the shell focus.
    async fn leave(&mut self) -> bool {
        if self.now.is_none() || !self.deps.screen.one_display() {
            return false;
        }
        self.pause().await;
        self.deps.screen.shell().await;
        true
    }

    fn closed(&mut self) {
        let was_playing = self.now.as_ref().is_some_and(|now| now.playing) || self.want_play;
        self.player = None;
        if was_playing {
            self.fail(Problem::PlayerFailed);
        }
    }

    fn fail(&mut self, problem: Problem) {
        self.want_play = false;
        if let Some(now) = self.now.as_mut() {
            now.problem = Some(problem);
            now.playing = false;
        }
        self.deps.screen.awake(false);
    }

    /// Watching is empty: the player stops, the screen goes back, and the
    /// source's started items are read again.
    async fn clear(&mut self) {
        self.send(Command::Quit).await;
        self.player = None;
        self.deps.player.stop().await;
        self.deps.screen.hide();
        self.deps.screen.awake(false);
        self.want_play = false;
        self.seek_on_load = None;
        if let Some(now) = self.now.take() {
            self.read_resume(now.source);
        }
    }

    async fn send(&mut self, command: Command) -> bool {
        match self.player.as_mut() {
            Some(live) => live.connection.send(&command).await,
            None => false,
        }
    }

    fn set_level(&mut self, value: f64) {
        if !value.is_finite() {
            return;
        }
        self.level = value.clamp(0.0, 100.0);
        if self.player.as_ref().is_some_and(|live| live.leveled) {
            let (mixer, unit, level) =
                (self.deps.mixer.clone(), self.deps.player.unit(), self.level);
            tokio::spawn(async move { mixer.set_unit(unit, level, Lookup::Remembered).await });
        }
    }

    // ------------------------------------------------------------ reports

    fn tick(&mut self) {
        let playing = self.now.as_ref().is_some_and(|now| now.playing);
        if self.cadence.due(self.deps.clock.now(), playing) {
            self.report_now(false);
        }
    }

    /// Tell the source where the item on the screen stands. The plugin
    /// returns the call as data; korrid performs it in the background.
    fn report_now(&mut self, played: bool) {
        let Some(now) = &self.now else {
            return;
        };
        self.cadence.reported(self.deps.clock.now());
        let item = match &now.item {
            Item::Movie { movie } => ReportedItem::MovieId(movie.id.clone()),
            Item::Episode { episode, .. } => ReportedItem::EpisodeId(episode.id.clone()),
        };
        let _ = self.reports.send(Outgoing {
            source_id: now.source.clone(),
            item,
            seconds: now.position,
            played,
        });
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
