//! The engine host beside one game unit: started before it, watched while
//! it runs, stopped after the exit sync (ADR 0083, contract "Lifetime").
//!
//! While the session runs korrid reads the host's events: each
//! `save_export` replaces the contents of the game's `steam-cloud` save
//! folder (the session capture snapshots it), a `sync_conflict` writes the
//! cloud side of a split, and the engine states become the runner's
//! availability. The shim in the game unit sends the pre-game commands.
//!
//! ADR 0101: the host holds the launch sync until `korrid plugin-launch`,
//! in the game unit, has written the game's settings and released it, and
//! holds the exit sync's upload until korrid releases it here, in
//! `finish`, after the game unit has ended: plugin-launch restores the
//! one-launch values before it ends, so Steam Cloud never uploads them.
use super::{
    availability::{EngineHealth, Unavailable},
    host::{Channel, EventReader, HostPlan, HostUnits, Mode},
    protocol::{Answer, Command, Event, PendingOperation},
    saves::Conflicts,
};
use crate::saves::{store::NativeSaveStore, types::SnapshotRecord};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How long korrid waits for the exit sync after the game unit is gone.
/// The host's own stop grace is 45 s (FINDINGS section 8); an upload of a
/// large save can take longer, so korrid allows a margin over it.
pub const EXIT_SYNC_BOUND: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(200);
/// A session host gets this long to end after `shutdown`.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
/// The reason of a session whose game unit ended before any game ran, with
/// no word from the host.
pub const NO_GAME: &str = "The Steam engine session ended before the game started.";

/// A launch sync that waits for the person: another device's save has not
/// finished uploading (ADR 0083, owner decision 2026-11-21). The session
/// program waits too, until korrid answers or stops the game unit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CloudQuestion {
    pub launch_id: String,
    /// Counts this session's questions: a question asked again after
    /// `retry` is a new one, even with the same words.
    pub serial: u64,
    pub appid: u32,
    pub operations: Vec<PendingOperation>,
}

/// Who and what the session is, for its save snapshots.
#[derive(Clone, Debug)]
pub struct SessionContext {
    pub person: String,
    pub game_id: String,
    pub runner_id: String,
    pub release_id: Option<String>,
    pub device: String,
    /// `<saveRoot>/steam-cloud`.
    pub save_folder: PathBuf,
    pub private_root: PathBuf,
}

struct Running {
    mode: Mode,
    channel: PathBuf,
    stop: Arc<AtomicBool>,
    exit_synced: Arc<AtomicBool>,
    refusal: Arc<Mutex<Option<String>>>,
    /// The launch sync finished or the game exited: a game ran.
    game_started: Arc<AtomicBool>,
    /// The launch sync's open question, while it waits for the person.
    question: Arc<Mutex<Option<CloudQuestion>>>,
    /// Steam answered the launch intent with a question, or the launch sync
    /// ran to its hold: Steam may know a session.
    intent: Arc<AtomicBool>,
    /// Apps whose exit sync waits for korrid's `release` (ADR 0101).
    exit_holds: Arc<Mutex<BTreeSet<u32>>>,
    /// korrid stopped the game unit itself: no refusal of its own.
    stopped: AtomicBool,
    watcher: Option<JoinHandle<()>>,
}

pub struct Sessions {
    units: Arc<dyn HostUnits>,
    launches_root: PathBuf,
    runtime_uid: u32,
    running: Mutex<BTreeMap<String, Running>>,
    pub conflicts: Arc<Conflicts>,
    /// The engine state the hosts reported, for the sign-in model and routes.
    pub health: Arc<EngineHealth>,
    /// Session hosts running now. The plugin's start wrapper allows one
    /// engine per person's folder, so job hosts wait while this is not 0.
    pub live: Arc<std::sync::atomic::AtomicUsize>,
}

impl Sessions {
    pub fn new(units: Arc<dyn HostUnits>, launches_root: &Path, runtime_uid: u32) -> Self {
        Self::with_state(
            units,
            launches_root,
            runtime_uid,
            Arc::default(),
            Arc::default(),
            Arc::default(),
        )
    }

    /// The device's sessions share the conflicts and availability that the
    /// save pick and the sign-in model read.
    pub fn with_state(
        units: Arc<dyn HostUnits>,
        launches_root: &Path,
        runtime_uid: u32,
        conflicts: Arc<Conflicts>,
        health: Arc<EngineHealth>,
        live: Arc<std::sync::atomic::AtomicUsize>,
    ) -> Self {
        Self {
            units,
            launches_root: launches_root.to_path_buf(),
            runtime_uid,
            running: Mutex::new(BTreeMap::new()),
            conflicts,
            health,
            live,
        }
    }

    /// The channel the game unit binds, made before the host starts.
    pub fn channel(&self, launch_id: &str) -> PathBuf {
        Mode::Session {
            launch_id: launch_id.into(),
        }
        .channel(&self.launches_root)
    }

    /// Start the host before the game unit. A resolve the person chose for
    /// this game's conflict is sent before anything else.
    pub fn start(
        &self,
        launch_id: &str,
        plan: &HostPlan,
        context: Option<SessionContext>,
    ) -> Result<(), String> {
        if !super::host::valid_id(launch_id) {
            return Err("invalid launch identity".into());
        }
        let mode = Mode::Session {
            launch_id: launch_id.into(),
        };
        let dir = mode.channel(&self.launches_root);
        // A channel left by a crashed korrid belongs to no running host.
        let _ = self.units.stop(&mode);
        let _ = Channel::open(&dir).remove();
        let channel = Channel::create(&dir, self.runtime_uid)
            .map_err(|error| format!("cannot prepare the Steam engine channel: {error}"))?;
        if let Err(error) = self.units.start(plan, &mode) {
            let _ = channel.remove();
            return Err(format!("cannot start the Steam engine host: {error}"));
        }
        if let Some(context) = &context {
            if let Some((appid, side)) = self
                .conflicts
                .take_resolve(&context.person, &context.game_id)
            {
                if let Err(error) =
                    channel.send_within(Command::Resolve(appid, side), Duration::from_secs(30))
                {
                    // Keep the pick for the next attempt.
                    self.conflicts
                        .keep_resolve(&context.person, &context.game_id, appid, side);
                    let _ = self.units.stop(&mode);
                    let _ = channel.remove();
                    return Err(format!("cannot apply the Steam Cloud choice: {error}"));
                }
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let exit_synced = Arc::new(AtomicBool::new(false));
        let refusal = Arc::new(Mutex::new(None));
        let game_started = Arc::new(AtomicBool::new(false));
        let question = Arc::new(Mutex::new(None));
        let intent = Arc::new(AtomicBool::new(false));
        let exit_holds = Arc::new(Mutex::new(BTreeSet::new()));
        let watcher = {
            let watch = Watch {
                launch_id: launch_id.into(),
                reader: EventReader::new(&dir),
                channel: dir.clone(),
                host_channel: mode.host_channel(),
                context,
                conflicts: Arc::clone(&self.conflicts),
                health: Arc::clone(&self.health),
                plan: plan.clone(),
                exit_synced: Arc::clone(&exit_synced),
                refusal: Arc::clone(&refusal),
                game_started: Arc::clone(&game_started),
                question: Arc::clone(&question),
                intent: Arc::clone(&intent),
                exit_holds: Arc::clone(&exit_holds),
                asked: 0,
                conflict: None,
            };
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("steam-engine-watch".into())
                .spawn(move || watch.run(&stop))
                .map_err(|error| error.to_string())?
        };
        self.live.fetch_add(1, Ordering::SeqCst);
        self.running.lock().expect("sessions poisoned").insert(
            launch_id.into(),
            Running {
                mode,
                channel: dir,
                stop,
                exit_synced,
                refusal,
                game_started,
                question,
                intent,
                exit_holds,
                stopped: AtomicBool::new(false),
                watcher: Some(watcher),
            },
        );
        Ok(())
    }

    /// The reason the host reported for this session (its engine state, a
    /// launch-sync conflict, or the session program's `launch_refused`),
    /// once, with no wait and no generic fallback. For a game unit that
    /// failed: this beats the unit's raw stderr.
    pub fn take_reported(&self, launch_id: &str) -> Option<String> {
        let guard = self.running.lock().expect("sessions poisoned");
        let running = guard.get(launch_id)?;
        let reason = running.refusal.lock().ok()?.take();
        if reason.is_some() {
            running.stopped.store(true, Ordering::SeqCst);
        }
        reason
    }

    /// Why this session's game never started, once: the host's engine
    /// state or a Steam Cloud conflict at the launch sync. The session
    /// program refuses then, but a wrapper in the game unit (gamescope) may
    /// end with 0 and the unit is collected with its status text, so korrid
    /// says it from the host's own events.
    ///
    /// With no word from the host at all (the session program could not
    /// reach it), a game unit that ended before any game ran still failed:
    /// `NO_GAME`, unless korrid stopped the unit itself.
    pub fn take_refusal(&self, launch_id: &str) -> Option<String> {
        let said = |guard: &BTreeMap<String, Running>| {
            if let Some(running) = guard.get(launch_id) {
                running.stopped.store(true, Ordering::SeqCst);
            }
        };
        let (refusal, game_started, stopped) = {
            let guard = self.running.lock().expect("sessions poisoned");
            let running = guard.get(launch_id)?;
            (
                Arc::clone(&running.refusal),
                Arc::clone(&running.game_started),
                running.stopped.load(Ordering::SeqCst),
            )
        };
        if stopped {
            return refusal.lock().ok()?.take();
        }
        // The watcher reads every POLL: give it the host's last words.
        let deadline = Instant::now() + 3 * POLL;
        loop {
            if let Some(reason) = refusal.lock().ok()?.take() {
                // The session's one reason: no generic one after it.
                said(&self.running.lock().expect("sessions poisoned"));
                return Some(reason);
            }
            if game_started.load(Ordering::SeqCst) {
                return None;
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(POLL / 4);
        }
        // Said once, as a refusal is.
        let running = self.running.lock().expect("sessions poisoned");
        let running = running.get(launch_id)?;
        (!running.stopped.swap(true, Ordering::SeqCst)).then(|| NO_GAME.to_owned())
    }

    /// The open launch-sync question of this device's sessions, if any.
    pub fn cloud_question(&self) -> Option<CloudQuestion> {
        self.running
            .lock()
            .expect("sessions poisoned")
            .values()
            .find_map(|running| running.question.lock().ok()?.clone())
    }

    /// The person's answer: the host gets `retry` or `play-anyway` for the
    /// app it asked about. The question closes once the host has the line.
    pub fn answer(&self, launch_id: &str, appid: u32, answer: Answer) -> Result<(), String> {
        let (channel, question) = {
            let guard = self.running.lock().expect("sessions poisoned");
            let running = guard.get(launch_id).ok_or("this launch has ended")?;
            (running.channel.clone(), Arc::clone(&running.question))
        };
        let asked = question
            .lock()
            .expect("question poisoned")
            .as_ref()
            .map(|open| open.appid);
        if asked != Some(appid) {
            return Err("the Steam engine is not asking about this game".into());
        }
        Channel::open(&channel)
            .send_within(Command::Answer(appid, answer), Duration::from_secs(5))
            .map_err(|error| format!("cannot answer the Steam engine: {error}"))?;
        *question.lock().expect("question poisoned") = None;
        Ok(())
    }

    /// korrid is stopping this session's game unit: its end is no failure.
    pub fn stopping(&self, launch_id: &str) {
        if let Some(running) = self
            .running
            .lock()
            .expect("sessions poisoned")
            .get(launch_id)
        {
            running.stopped.store(true, Ordering::SeqCst);
        }
    }

    /// After the game unit is gone: release the held exit syncs, wait for
    /// the exit sync (or the host's own end), read the last events, then
    /// stop the host and remove the channel. Repeated calls for the same
    /// launch do nothing.
    ///
    /// ADR 0101: the game unit's plugin-launch restores the one-launch
    /// values before the unit ends, so here, after it, the upload may run.
    pub fn finish(&self, launch_id: &str, bound: Duration) -> Result<(), String> {
        let Some(mut running) = self
            .running
            .lock()
            .expect("sessions poisoned")
            .remove(launch_id)
        else {
            self.release_leftover(launch_id, bound);
            return Ok(());
        };
        let _live = Live(&self.live);
        // With no game there is no exit sync to wait for, unless the launch
        // sync already told Steam that a session starts (a launch cancelled
        // at the question): its exit sync ends that session for Steam.
        let intent = running.intent.load(Ordering::SeqCst);
        let bound = if running.game_started.load(Ordering::SeqCst) || intent {
            bound
        } else {
            Duration::ZERO
        };
        let deadline = Instant::now() + bound;
        let channel = Channel::open(&running.channel);
        loop {
            // An implied `exited` can reach its hold after this call began.
            release_exits(&running.exit_holds, &channel, launch_id);
            if running.exit_synced.load(Ordering::SeqCst)
                || !self.units.active(&running.mode).unwrap_or(false)
                || Instant::now() >= deadline
            {
                break;
            }
            std::thread::sleep(POLL);
        }
        // Ask the host to end by itself (it writes the engine's stores),
        // then stop the unit, whose KillSignal is SIGKILL, for what is left.
        if self.units.active(&running.mode).unwrap_or(false)
            && channel
                .send_within(Command::Shutdown, Duration::from_secs(2))
                .is_ok()
        {
            let deadline = Instant::now() + SHUTDOWN_GRACE;
            while self.units.active(&running.mode).unwrap_or(false) && Instant::now() < deadline {
                std::thread::sleep(POLL);
            }
        }
        running.stop.store(true, Ordering::SeqCst);
        if let Some(watcher) = running.watcher.take() {
            let _ = watcher.join();
        }
        self.units
            .stop(&running.mode)
            .map_err(|error| format!("cannot stop the Steam engine host: {error}"))?;
        Channel::open(&running.channel)
            .remove()
            .map_err(|error| format!("cannot remove the Steam engine channel: {error}"))
    }

    /// A host that a previous korrid started, kept while its game ran
    /// (`host::clean_leftovers`): it ends by itself after its exit sync, but
    /// that sync's upload waits for korrid (ADR 0101). Release it from the
    /// host's own events, within `bound`.
    fn release_leftover(&self, launch_id: &str, bound: Duration) {
        if !super::host::valid_id(launch_id) {
            return;
        }
        let mode = Mode::Session {
            launch_id: launch_id.into(),
        };
        let dir = mode.channel(&self.launches_root);
        if !dir.is_dir() {
            return;
        }
        let (mut reader, channel) = (EventReader::new(&dir), Channel::open(&dir));
        let holds = Mutex::new(BTreeSet::new());
        let deadline = Instant::now() + bound;
        loop {
            for event in reader.read().unwrap_or_default() {
                match event {
                    Event::SyncHeld { appid, kind } if kind == "exit" => {
                        holds.lock().expect("exit holds poisoned").insert(appid);
                    }
                    Event::SyncFinished { kind, .. } if kind == "exit" => return,
                    _ => {}
                }
            }
            release_exits(&holds, &channel, launch_id);
            if !self.units.active(&mode).unwrap_or(false) || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(POLL);
        }
    }
}

/// Send `release` for each app whose exit sync the host holds. A line the
/// host did not take stays for the next try.
fn release_exits(holds: &Mutex<BTreeSet<u32>>, channel: &Channel, launch_id: &str) {
    let held = std::mem::take(&mut *holds.lock().expect("exit holds poisoned"));
    for appid in held {
        match channel.send_within(Command::Release(appid), Duration::from_secs(2)) {
            Ok(()) => eprintln!(
                "korrid steam engine: session {launch_id}: released the exit sync of {appid}"
            ),
            Err(error) => {
                eprintln!(
                    "korrid steam engine: session {launch_id}: cannot release the exit sync of {appid}: {error}"
                );
                holds.lock().expect("exit holds poisoned").insert(appid);
            }
        }
    }
}

/// Counts a session down when its finish ends, however it ends.
struct Live<'a>(&'a std::sync::atomic::AtomicUsize);
impl Drop for Live<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Watch {
    launch_id: String,
    reader: EventReader,
    channel: PathBuf,
    host_channel: PathBuf,
    context: Option<SessionContext>,
    conflicts: Arc<Conflicts>,
    health: Arc<EngineHealth>,
    plan: HostPlan,
    exit_synced: Arc<AtomicBool>,
    refusal: Arc<Mutex<Option<String>>>,
    game_started: Arc<AtomicBool>,
    question: Arc<Mutex<Option<CloudQuestion>>>,
    intent: Arc<AtomicBool>,
    exit_holds: Arc<Mutex<BTreeSet<u32>>>,
    /// The questions this session asked so far.
    asked: u64,
    /// A `sync_conflict` whose split is not written yet: its app, Steam's
    /// remote time, and whether its job was the exit sync.
    conflict: Option<Pending>,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    appid: u32,
    remote_time: u64,
    /// The exit sync hit it: the host exports the files the game wrote only
    /// after that job ends, and they are the local side.
    exit: bool,
}

impl Watch {
    fn run(mut self, stop: &AtomicBool) {
        loop {
            // The stop flag is read before the last read, so events written
            // before finish() returned are never lost.
            let last = stop.load(Ordering::SeqCst);
            match self.reader.read() {
                Ok(events) => {
                    for event in events {
                        self.handle(&event);
                    }
                }
                Err(error) => eprintln!("korrid steam engine: cannot read host events: {error}"),
            }
            if last {
                // A host that ended before its job did, or before the exit
                // export: the conflict is still a split, of what korrid has.
                self.split_pending();
                return;
            }
            std::thread::sleep(POLL);
        }
    }

    fn handle(&mut self, event: &Event) {
        self.health.observe(&self.plan, event);
        let refusal = match event {
            Event::EngineMapMissing {} => Some(Unavailable::MapMissing.reason().to_owned()),
            Event::EngineMismatch {} => Some(Unavailable::EngineMismatch.reason().to_owned()),
            Event::EngineRefused { eresult } => Some(
                Unavailable::EngineRefused { eresult: *eresult }
                    .reason()
                    .to_owned(),
            ),
            Event::LaunchRefused { reason, message } => {
                eprintln!(
                    "korrid steam engine: session {} refused: {reason}",
                    self.launch_id
                );
                Some(message.clone())
            }
            Event::SyncFinished { kind, result, .. }
                if kind == "launch" && result == "conflict" =>
            {
                Some(super::CONFLICT_REFUSAL.to_owned())
            }
            _ => None,
        };
        if let Some(refusal) = refusal {
            *self.refusal.lock().expect("refusal poisoned") = Some(refusal);
        }
        let ran = match event {
            Event::SyncFinished { kind, result, .. } => {
                kind == "launch" && !matches!(result.as_str(), "conflict" | "hold_expired")
            }
            Event::Command { command, .. } => command == "exited",
            _ => false,
        };
        if ran {
            self.game_started.store(true, Ordering::SeqCst);
        }
        // The launch sync's question opens on `cloud_pending` and closes on
        // the host's answer or the sync's end.
        match event {
            Event::CloudPending { appid, operations } => {
                eprintln!(
                    "korrid steam engine: session {}: {appid} waits for another device's Steam Cloud operation ({})",
                    self.launch_id,
                    operations
                        .iter()
                        .map(|operation| operation.operation.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                self.asked += 1;
                self.intent.store(true, Ordering::SeqCst);
                *self.question.lock().expect("question poisoned") = Some(CloudQuestion {
                    launch_id: self.launch_id.clone(),
                    serial: self.asked,
                    appid: *appid,
                    operations: operations.clone(),
                });
            }
            Event::CloudPendingAnswered { .. } => {
                *self.question.lock().expect("question poisoned") = None;
            }
            Event::SyncFinished { kind, .. } if kind == "launch" => {
                *self.question.lock().expect("question poisoned") = None;
            }
            _ => {}
        }
        // ADR 0101's holds. plugin-launch releases the launch hold; finish()
        // releases the exit hold once the game unit is gone.
        match event {
            Event::SyncHeld { appid, kind } => {
                eprintln!(
                    "korrid steam engine: session {}: the {kind} sync of {appid} waits for korrid",
                    self.launch_id
                );
                if kind == "exit" {
                    self.exit_holds
                        .lock()
                        .expect("exit holds poisoned")
                        .insert(*appid);
                } else {
                    self.intent.store(true, Ordering::SeqCst);
                }
            }
            Event::SyncReleased { appid, kind } if kind == "exit" => {
                self.exit_holds
                    .lock()
                    .expect("exit holds poisoned")
                    .remove(appid);
            }
            _ => {}
        }
        // The host's events go with its channel; the journal keeps what
        // each Steam Cloud sync of the session found.
        match event {
            Event::SyncFinished {
                appid,
                kind,
                result,
            } => eprintln!(
                "korrid steam engine: session {}: {kind} sync of {appid}: {result}",
                self.launch_id
            ),
            Event::SyncConflict {
                appid,
                local_time,
                remote_time,
            } => eprintln!(
                "korrid steam engine: session {}: Steam Cloud conflict for {appid}: local {local_time}, cloud {remote_time}",
                self.launch_id
            ),
            _ => {}
        }
        match event {
            Event::SyncFinished { kind, .. } => {
                if kind == "exit" {
                    self.exit_synced.store(true, Ordering::SeqCst);
                    if let Some(pending) = &mut self.conflict {
                        pending.exit = true;
                    }
                } else {
                    // The launch export is in the save folder already.
                    self.split_pending();
                }
            }
            Event::SaveExportEmpty { .. } => {
                if let Some(context) = &self.context {
                    if let Err(error) = replace_folder(&context.save_folder, |_| Ok(())) {
                        eprintln!("korrid steam engine: empty save export not applied: {error}");
                    }
                }
                self.split_after_exit_export();
            }
            Event::SaveExport { archive, .. } => {
                if let Err(error) = self.import(archive) {
                    eprintln!("korrid steam engine: save export not imported: {error}");
                }
                self.split_after_exit_export();
            }
            Event::SyncConflict {
                appid, remote_time, ..
            } => {
                self.conflict = Some(Pending {
                    appid: *appid,
                    remote_time: *remote_time,
                    exit: false,
                });
            }
            _ => {}
        }
    }

    /// The host exports after the exit sync ends: with that export in the
    /// save folder, an exit conflict's local side is what the game wrote.
    fn split_after_exit_export(&mut self) {
        if self.conflict.is_some_and(|pending| pending.exit) {
            self.split_pending();
        }
    }

    fn split_pending(&mut self) {
        if let Some(pending) = self.conflict.take() {
            if let Err(error) = self.split(pending.appid, pending.remote_time) {
                eprintln!("korrid steam engine: conflict not recorded: {error}");
            }
        }
    }

    /// The archive path as the host names it, inside the channel only.
    fn archive(&self, reported: &str) -> Result<PathBuf, String> {
        let reported = Path::new(reported);
        let relative = reported
            .strip_prefix(&self.host_channel)
            .or_else(|_| reported.strip_prefix(&self.channel))
            .map_err(|_| "the export is outside the channel".to_string())?;
        // The host writes `saves/<appid>-<launch|exit>-<n>.tar`.
        use std::path::Component::Normal;
        let parts: Vec<_> = relative.components().collect();
        match parts.as_slice() {
            [Normal(saves), Normal(name)] if saves.to_str() == Some("saves") => {
                Ok(self.channel.join("saves").join(name))
            }
            _ => Err("the export is not a file of the channel's saves".into()),
        }
    }

    fn import(&self, reported: &str) -> Result<(), String> {
        let Some(context) = &self.context else {
            return Ok(());
        };
        let archive = self.archive(reported)?;
        replace_folder(&context.save_folder, |work| {
            super::saves::extract(&archive, work)
        })?;
        let _ = fs::remove_file(&archive);
        Ok(())
    }

    /// A sync reported a conflict: the files in the save folder and the cloud
    /// side become a split. For the launch sync that is the launch export,
    /// and the split is written when the job ends, so the shim's refusal of
    /// this same attempt can go straight to the split choice. For the exit
    /// sync it is the exit export, which the host writes after the job.
    /// This session's completion adds no snapshot.
    fn split(&self, appid: u32, remote_time: u64) -> Result<(), String> {
        let Some(context) = &self.context else {
            return Ok(());
        };
        let store = NativeSaveStore::new(&context.private_root);
        let local = super::saves::capture(
            &store,
            &context.person,
            &context.save_folder,
            SnapshotRecord {
                parents: vec![],
                game_id: context.game_id.clone(),
                release_id: context.release_id.clone(),
                runner_id: context.runner_id.clone(),
                device: context.device.clone(),
                ended_at: rfc3339_now(),
                duration_seconds: 0,
                interrupted: false,
                locations: vec![],
            },
        )
        .map_err(|error| error.to_string())?;
        let conflict = super::saves::split(&store, &context.person, appid, local, remote_time)
            .map_err(|error| error.to_string())?;
        self.conflicts.open(
            &context.person,
            &context.game_id,
            Some(&self.launch_id),
            conflict,
        );
        Ok(())
    }
}

fn rfc3339_now() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// Fill a fresh folder beside `folder`, then put it in `folder`'s place.
fn replace_folder(
    folder: &Path,
    fill: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let parent = folder.parent().ok_or("save folder has no parent")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let suffix = format!("{:016x}", rand::random::<u64>());
    let work = parent.join(format!(".steam-cloud-new-{suffix}"));
    let old = parent.join(format!(".steam-cloud-old-{suffix}"));
    fs::create_dir(&work).map_err(|e| e.to_string())?;
    if let Err(error) = fill(&work) {
        let _ = fs::remove_dir_all(&work);
        return Err(error);
    }
    let had = match fs::rename(folder, &old) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            let _ = fs::remove_dir_all(&work);
            return Err(error.to_string());
        }
    };
    fs::rename(&work, folder).map_err(|e| e.to_string())?;
    if had {
        let _ = fs::remove_dir_all(&old);
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::steam_engine::host::{process_units::ProcessHostUnits, tests::script_host};

    const PERSON: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
    pub(crate) const LAUNCH: &str = "0123456789abcdef0123456789abcdef";

    /// The host's export: a plain tar.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, data) in files {
            let mut header = tar::Header::new_ustar();
            header.set_size(data.len() as u64);
            header.set_mode(0o600);
            header.set_entry_type(tar::EntryType::Regular);
            builder.append_data(&mut header, path, *data).unwrap();
        }
        builder.into_inner().unwrap()
    }

    /// A host that, like the product host, exports before the launch sync
    /// and after the exit sync, and reports a conflict when told to.
    fn session_host(dir: &Path, export: &Path, conflict: bool) -> PathBuf {
        let conflict = if conflict {
            r#"echo '{"event":"sync_conflict","appid":70,"found":true,"local_time":1,"remote_time":1763390000}'; echo '{"event":"sync_finished","appid":70,"kind":"launch","result":"conflict"}'"#
        } else {
            ""
        };
        script_host(
            dir,
            &format!(
                r#"channel="$(dirname "$fifo")"
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    "resolve "*) echo "{{\"event\":\"resolved\",\"line\":\"$line\"}}"; echo "$line" > "$channel/resolved.partial"; mv "$channel/resolved.partial" "$channel/resolved" ;;
    "launched "*) mkdir -p "$channel/saves"; cp '{export}' "$channel/saves/70-launch-1.tar"; echo "{{\"event\":\"save_export\",\"appid\":70,\"archive\":\"$channel/saves/70-launch-1.tar\"}}"; {conflict} ;;
    "exited "*) echo '{{"event":"command","command":"exited","appid":70,"queued":false}}'; mkdir -p "$channel/saves"; cp '{export}' "$channel/saves/70-exit-2.tar"; echo "{{\"event\":\"save_export\",\"appid\":70,\"archive\":\"$channel/saves/70-exit-2.tar\"}}"; sleep 0.3; echo '{{"event":"sync_finished","appid":70,"kind":"exit","result":"synchronized"}}' ;;
    shutdown) exit 0 ;;
  esac
done"#,
                export = export.display()
            ),
        )
    }

    fn context(root: &Path) -> SessionContext {
        SessionContext {
            person: PERSON.into(),
            game_id: "half-life".into(),
            runner_id: "@korri:steam/engine".into(),
            release_id: None,
            device: "a".repeat(64),
            save_folder: root.join("saves/half-life/steam-cloud"),
            private_root: root.join("private"),
        }
    }

    fn plan(host: PathBuf, root: &Path) -> HostPlan {
        HostPlan {
            host_program: host,
            engine: root.join("steamclient.so"),
            proton: None,
            account_root: root.to_path_buf(),
            device_name: None,
        }
    }

    #[test]
    fn the_host_runs_before_and_after_the_game_and_its_exports_fill_the_save_folder() {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("private")).unwrap();
        let export = temp.path().join("export.zip");
        fs::write(&export, zip(&[("remote/SaveData.bin", b"exit save")])).unwrap();
        let host = session_host(temp.path(), &export, false);
        let launches = temp.path().join("launches");
        let units = Arc::new(ProcessHostUnits::new(&launches));
        let sessions = Sessions::new(units.clone(), &launches, unsafe { libc::geteuid() });
        let context = context(temp.path());
        sessions
            .start(LAUNCH, &plan(host, temp.path()), Some(context.clone()))
            .unwrap();
        let mode = Mode::Session {
            launch_id: LAUNCH.into(),
        };
        assert!(
            units.active(&mode).unwrap(),
            "the host runs before the game"
        );
        // The shim in the game unit: launched, then exited.
        let channel = Channel::open(&sessions.channel(LAUNCH));
        channel
            .send_within(Command::Launched(70), Duration::from_secs(5))
            .unwrap();
        channel
            .send_within(Command::Exited(70), Duration::from_secs(5))
            .unwrap();
        let started = Instant::now();
        sessions.finish(LAUNCH, Duration::from_secs(10)).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(9),
            "it waits for the exit sync, not the bound"
        );
        assert!(
            !units.active(&mode).unwrap(),
            "the host is stopped after the exit sync"
        );
        assert!(!sessions.channel(LAUNCH).exists());
        assert_eq!(
            fs::read(context.save_folder.join("remote/SaveData.bin")).unwrap(),
            b"exit save"
        );
        // A second finish is a no-op.
        sessions.finish(LAUNCH, Duration::from_secs(1)).unwrap();
    }

    #[test]
    fn a_conflict_writes_the_cloud_side_and_the_pick_is_resolved_before_the_next_launch() {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("private")).unwrap();
        let export = temp.path().join("export.zip");
        fs::write(&export, zip(&[("remote/s", b"local")])).unwrap();
        let launches = temp.path().join("launches");
        let units = Arc::new(ProcessHostUnits::new(&launches));
        let sessions = Sessions::new(units.clone(), &launches, unsafe { libc::geteuid() });
        let context = context(temp.path());
        let host = session_host(temp.path(), &export, true);
        sessions
            .start(
                LAUNCH,
                &plan(host.clone(), temp.path()),
                Some(context.clone()),
            )
            .unwrap();
        Channel::open(&sessions.channel(LAUNCH))
            .send_within(Command::Launched(70), Duration::from_secs(5))
            .unwrap();
        // The shim refuses the game; the session ends with no exit sync.
        std::thread::sleep(Duration::from_millis(800));
        sessions.finish(LAUNCH, Duration::from_millis(500)).unwrap();
        let store = NativeSaveStore::new(&context.private_root);
        use crate::saves::SaveRepository;
        let records = store.records(PERSON, "half-life").unwrap();
        assert_eq!(
            records.len(),
            2,
            "both sides, before the refused session ends"
        );
        let cloud = records
            .iter()
            .find(|record| crate::steam_engine::saves::in_steam_cloud(record))
            .map(|record| crate::saves::record::snapshot_id(record).unwrap())
            .unwrap();
        assert!(
            sessions.conflicts.take_launch(LAUNCH),
            "the refused session takes no snapshot of its own"
        );
        assert_eq!(
            sessions.conflicts.pick(PERSON, "half-life", &cloud),
            Some(crate::steam_engine::protocol::Side::Cloud)
        );
        let next = "fedcba9876543210fedcba9876543210";
        sessions
            .start(next, &plan(host, temp.path()), Some(context))
            .unwrap();
        let resolved = sessions.channel(next).join("resolved");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !resolved.exists() {
            assert!(Instant::now() < deadline, "no resolve reached the host");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(fs::read_to_string(&resolved).unwrap(), "resolve 70 cloud\n");
        sessions.finish(next, Duration::from_millis(100)).unwrap();
    }

    /// Device run 2026-11-20, session 1 (VVVVVV): the game ran, the exit
    /// sync found a conflict and uploaded nothing, as the host does with
    /// any conflict. The host reports the conflict, ends the job, then
    /// exports the files the game wrote: those are the local side, and the
    /// split keeps both heads through the session's completion.
    #[test]
    fn an_exit_sync_conflict_is_a_split_of_the_files_the_game_wrote() {
        use crate::saves::{record::snapshot_id, store::head_ids, types::SaveMark, SaveRepository};
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("private")).unwrap();
        let before = temp.path().join("before.tar");
        fs::write(&before, zip(&[("remote/s", b"before the game")])).unwrap();
        let after = temp.path().join("after.tar");
        fs::write(&after, zip(&[("remote/s", b"the game wrote this")])).unwrap();
        let host = script_host(
            temp.path(),
            &format!(
                r#"channel="$(dirname "$fifo")"
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    "launched "*) mkdir -p "$channel/saves"; cp '{before}' "$channel/saves/70-launch-1.tar"; echo "{{\"event\":\"save_export\",\"appid\":70,\"archive\":\"$channel/saves/70-launch-1.tar\"}}"; echo '{{"event":"sync_finished","appid":70,"kind":"launch","result":"local_changes"}}' ;;
    "exited "*) echo '{{"event":"command","command":"exited","appid":70,"queued":false}}'; sleep 0.3; echo '{{"event":"sync_conflict","appid":70,"found":true,"local_time":1795194441,"remote_time":1734585251}}'; echo '{{"event":"sync_finished","appid":70,"kind":"exit","result":"conflict_not_resolved"}}'; sleep 0.3; cp '{after}' "$channel/saves/70-exit-2.tar"; echo "{{\"event\":\"save_export\",\"appid\":70,\"archive\":\"$channel/saves/70-exit-2.tar\"}}" ;;
    shutdown) exit 0 ;;
  esac
done"#,
                before = before.display(),
                after = after.display()
            ),
        );
        let launches = temp.path().join("launches");
        let units = Arc::new(ProcessHostUnits::new(&launches));
        let sessions = Sessions::new(units, &launches, unsafe { libc::geteuid() });
        let context = context(temp.path());
        sessions
            .start(LAUNCH, &plan(host, temp.path()), Some(context.clone()))
            .unwrap();
        let channel = Channel::open(&sessions.channel(LAUNCH));
        channel
            .send_within(Command::Launched(70), Duration::from_secs(5))
            .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        channel
            .send_within(Command::Exited(70), Duration::from_secs(5))
            .unwrap();
        sessions.finish(LAUNCH, Duration::from_secs(10)).unwrap();

        let store = NativeSaveStore::new(&context.private_root);
        let records = store.records(PERSON, "half-life").unwrap();
        assert_eq!(records.len(), 2, "the two sides and nothing else");
        assert_eq!(head_ids(&records).unwrap().len(), 2);
        let local = records
            .iter()
            .find(|record| !crate::steam_engine::saves::in_steam_cloud(record))
            .unwrap();
        let file = &local.locations[0].files[0];
        assert_eq!(file.path, "remote/s");
        assert_eq!(
            file.sha256,
            crate::saves::record::hash(b"the game wrote this"),
            "the local side is the exit export"
        );
        assert!(
            sessions.conflicts.take_launch(LAUNCH),
            "the session's completion adds no third head"
        );
        assert_eq!(
            store.reconcile(PERSON, "half-life").unwrap(),
            SaveMark::Split
        );
        let cloud = records
            .iter()
            .find(|record| crate::steam_engine::saves::in_steam_cloud(record))
            .map(|record| snapshot_id(record).unwrap())
            .unwrap();
        assert_eq!(
            sessions.conflicts.pick(PERSON, "half-life", &cloud),
            Some(crate::steam_engine::protocol::Side::Cloud)
        );
    }

    /// Device proof 6: gamescope ended 0 around the refusing session
    /// program; korrid says why from the host's own events, once.
    #[test]
    fn a_host_that_refuses_the_engine_gives_the_session_its_reason() {
        let temp = tempfile::tempdir().unwrap();
        let launches = temp.path().join("launches");
        let units = Arc::new(ProcessHostUnits::new(&launches));
        let health = Arc::new(EngineHealth::default());
        let sessions = Sessions::with_state(
            units,
            &launches,
            unsafe { libc::geteuid() },
            Arc::default(),
            Arc::clone(&health),
            Arc::default(),
        );
        let host = crate::steam_engine::host::tests::script_host(
            temp.path(),
            r#"echo '{"event":"engine_mismatch","expected":"aa","found":"bb"}'; exit 1"#,
        );
        let plan = plan(host, temp.path());
        sessions.start(LAUNCH, &plan, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let reason = loop {
            if let Some(reason) = sessions.take_refusal(LAUNCH) {
                break reason;
            }
            assert!(Instant::now() < deadline, "no refusal");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(reason, Unavailable::EngineMismatch.reason());
        assert_eq!(sessions.take_refusal(LAUNCH), None, "said once");
        assert_eq!(health.current(&plan), Some(Unavailable::EngineMismatch));
        sessions.finish(LAUNCH, Duration::from_millis(100)).unwrap();
        assert_eq!(sessions.take_refusal(LAUNCH), None);
    }

    pub(crate) fn silent_sessions(temp: &Path, body: &str) -> (Sessions, HostPlan) {
        let launches = temp.join("launches");
        let sessions = Sessions::new(
            Arc::new(ProcessHostUnits::new(&launches)),
            &launches,
            unsafe { libc::geteuid() },
        );
        let host = crate::steam_engine::host::tests::script_host(temp, body);
        (sessions, plan(host, temp))
    }

    /// Device run 23:45: the session program died before it reached the
    /// host (no sh). No game, no refusal, no exited: still a failure.
    #[test]
    fn a_game_unit_that_ended_with_no_game_and_no_word_failed() {
        let temp = tempfile::tempdir().unwrap();
        let (sessions, plan) = silent_sessions(
            temp.path(),
            r#"exec 3<>"$fifo"
while read -r line <&3; do case "$line" in shutdown) exit 0 ;; esac; done"#,
        );
        sessions.start(LAUNCH, &plan, None).unwrap();
        assert_eq!(sessions.take_refusal(LAUNCH).as_deref(), Some(NO_GAME));
        assert_eq!(sessions.take_refusal(LAUNCH), None, "said once");
        sessions.finish(LAUNCH, Duration::from_millis(100)).unwrap();
        // korrid stopped it: no failure of the session program.
        sessions.start(LAUNCH, &plan, None).unwrap();
        sessions.stopping(LAUNCH);
        assert_eq!(sessions.take_refusal(LAUNCH), None);
        sessions.finish(LAUNCH, Duration::from_millis(100)).unwrap();
    }

    /// A game that ran ends as it always did, with no refusal.
    #[test]
    fn a_game_that_ran_has_no_refusal() {
        let temp = tempfile::tempdir().unwrap();
        let (sessions, plan) = silent_sessions(
            temp.path(),
            r#"echo '{"event":"sync_finished","appid":70,"kind":"launch","result":"synchronized"}'
exec 3<>"$fifo"
while read -r line <&3; do case "$line" in shutdown) exit 0 ;; esac; done"#,
        );
        sessions.start(LAUNCH, &plan, None).unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(sessions.take_refusal(LAUNCH), None);
        sessions.finish(LAUNCH, Duration::from_millis(100)).unwrap();
    }

    /// Device run 23:43: the host of a launch that never ran a game lived
    /// 62 s until SIGKILL. With no game there is no exit sync to wait for:
    /// the host is asked to shut down at once and ends by itself.
    #[test]
    fn with_no_game_the_host_shuts_down_at_once() {
        let temp = tempfile::tempdir().unwrap();
        let asked = temp.path().join("asked");
        let (sessions, plan) = silent_sessions(
            temp.path(),
            &format!(
                r#"exec 3<>"$fifo"
while read -r line <&3; do case "$line" in shutdown) touch '{}'; exit 0 ;; esac; done"#,
                asked.display()
            ),
        );
        sessions.start(LAUNCH, &plan, None).unwrap();
        let started = Instant::now();
        sessions.finish(LAUNCH, EXIT_SYNC_BOUND).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        assert!(asked.exists(), "the host was asked to shut down");
    }

    /// The session program's own refusal reaches the session as its text.
    #[test]
    fn a_launch_refusal_gives_the_session_its_message() {
        let temp = tempfile::tempdir().unwrap();
        let launches = temp.path().join("launches");
        let health = Arc::new(EngineHealth::default());
        let sessions = Sessions::with_state(
            Arc::new(ProcessHostUnits::new(&launches)),
            &launches,
            unsafe { libc::geteuid() },
            Arc::default(),
            Arc::clone(&health),
            Arc::default(),
        );
        let host = crate::steam_engine::host::tests::script_host(
            temp.path(),
            r#"echo '{"event":"phase","phase":"dlopen"}'
echo '{"event":"launch_refused","reason":"install_failed","message":"Steam could not install or update the game."}'
exec 3<>"$fifo"
while read -r line <&3; do :; done"#,
        );
        let plan = plan(host, temp.path());
        sessions.start(LAUNCH, &plan, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let reason = loop {
            if let Some(reason) = sessions.take_refusal(LAUNCH) {
                break reason;
            }
            assert!(Instant::now() < deadline, "no refusal");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(reason, "Steam could not install or update the game.");
        assert_eq!(sessions.take_refusal(LAUNCH), None, "said once");
        assert_eq!(sessions.take_reported(LAUNCH), None, "said once");
        // A refused launch is no engine state: the runner stays available.
        assert_eq!(health.current(&plan), None);
        sessions.finish(LAUNCH, Duration::from_millis(100)).unwrap();
    }

    /// Owner decision, 2026-11-21: a launch sync that meets another device's
    /// pending upload waits; korrid shows the question and sends the answer.
    #[test]
    fn a_pending_upload_holds_the_launch_until_korrid_answers() {
        for (answer, line) in [
            (Answer::PlayAnyway, "play-anyway 70\n"),
            (Answer::Retry, "retry 70\n"),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let (sessions, plan) = silent_sessions(
                temp.path(),
                r#"channel="$(dirname "$fifo")"
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    "launched "*) echo '{"event":"cloud_pending","appid":70,"operations":[{"operation":"upload_pending","machine":"Living room"}]}' ;;
    "retry "*|"play-anyway "*) echo "$line" >> "$channel/answers"; echo '{"event":"cloud_pending_answered","appid":70}'; echo '{"event":"sync_finished","appid":70,"kind":"launch","result":"downloaded"}' ;;
    shutdown) exit 0 ;;
  esac
done"#,
            );
            sessions.start(LAUNCH, &plan, None).unwrap();
            assert_eq!(sessions.cloud_question(), None);
            assert!(
                sessions.answer(LAUNCH, 70, answer).is_err(),
                "no question yet"
            );
            Channel::open(&sessions.channel(LAUNCH))
                .send_within(Command::Launched(70), Duration::from_secs(5))
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let question = loop {
                if let Some(question) = sessions.cloud_question() {
                    break question;
                }
                assert!(Instant::now() < deadline, "no question");
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(
                question,
                CloudQuestion {
                    launch_id: LAUNCH.into(),
                    serial: 1,
                    appid: 70,
                    operations: vec![PendingOperation {
                        operation: "upload_pending".into(),
                        machine: Some("Living room".into())
                    }],
                }
            );
            assert!(sessions.answer(LAUNCH, 71, answer).is_err(), "another game");
            sessions.answer(LAUNCH, 70, answer).unwrap();
            assert_eq!(sessions.cloud_question(), None, "closed at once");
            let answers = sessions.channel(LAUNCH).join("answers");
            let deadline = Instant::now() + Duration::from_secs(5);
            while !answers.exists() {
                assert!(Instant::now() < deadline, "the host got no answer");
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(3 * POLL.as_millis() as u64));
            assert_eq!(fs::read_to_string(&answers).unwrap(), line);
            assert_eq!(sessions.cloud_question(), None);
            assert!(
                sessions.answer(LAUNCH, 70, answer).is_err(),
                "answered once"
            );
            assert_eq!(sessions.take_refusal(LAUNCH), None, "the game goes on");
            sessions.finish(LAUNCH, Duration::from_millis(100)).unwrap();
            assert_eq!(sessions.cloud_question(), None);
        }
    }

    /// Cancel at the question: Steam already knows a session from the launch
    /// intent, so korrid still waits for the exit sync that ends it.
    #[test]
    fn a_launch_cancelled_at_the_question_still_gets_its_exit_sync() {
        let temp = tempfile::tempdir().unwrap();
        let (sessions, plan) = silent_sessions(
            temp.path(),
            r#"channel="$(dirname "$fifo")"
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    "launched "*) echo '{"event":"cloud_pending","appid":70,"operations":[{"operation":"unknown"}]}' ;;
    "exited "*) sleep 0.5; echo exit >> "$channel/order"; echo '{"event":"sync_finished","appid":70,"kind":"exit","result":"remote_changes_not_downloaded"}' ;;
    shutdown) echo shutdown >> "$channel/order"; cp "$channel/order" "$channel/../order-$$"; exit 0 ;;
  esac
done"#,
        );
        sessions.start(LAUNCH, &plan, None).unwrap();
        let channel = Channel::open(&sessions.channel(LAUNCH));
        channel
            .send_within(Command::Launched(70), Duration::from_secs(5))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while sessions.cloud_question().is_none() {
            assert!(Instant::now() < deadline, "no question");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The game unit is stopped; the host's session-lock watch sends the
        // implied `exited` (here the test does).
        sessions.stopping(LAUNCH);
        channel
            .send_within(Command::Exited(70), Duration::from_secs(5))
            .unwrap();
        sessions.finish(LAUNCH, Duration::from_secs(10)).unwrap();
        let order = fs::read_dir(sessions.channel(LAUNCH).parent().unwrap())
            .unwrap()
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().starts_with("order-"))
            .map(|entry| fs::read_to_string(entry.path()).unwrap());
        assert_eq!(order.as_deref(), Some("exit\nshutdown\n"));
        assert_eq!(sessions.cloud_question(), None);
    }

    /// A session host with ADR 0101's holds, as the plugins' engine host
    /// has them. With `cloud` it downloads before the launch hold and holds
    /// the exit upload; without it the launch holds at once and the exit
    /// ends at once. `implied <appid>` stands for the host's own exit when
    /// the session lock is free (the shim was killed). It writes `download`
    /// and `upload` to `order`, and every line it got to `received`.
    fn holding_host(dir: &Path, order: &Path, received: &Path, cloud: bool) -> PathBuf {
        let (launched, exited) = if cloud {
            (
                r#"echo download >> '{order}'; echo '{"event":"sync_held","appid":70,"kind":"launch"}'; result=downloaded"#,
                r#"echo '{"event":"sync_held","appid":70,"kind":"exit"}'; exit_held=1"#,
            )
        } else {
            (
                r#"echo '{"event":"sync_held","appid":70,"kind":"launch"}'; result=cloud_disabled"#,
                r#"echo '{"event":"sync_finished","appid":70,"kind":"exit","result":"cloud_disabled"}'"#,
            )
        };
        let body = format!(
            r#"exec 3<>"$fifo"
exit_held=""
while read -r line <&3; do
  echo "$line" >> '{received}'
  case "$line" in
    "launched "*) {launched} ;;
    "exited "*) echo '{{"event":"command","command":"exited","appid":70,"queued":false}}'; {exited} ;;
    "implied "*) echo '{{"event":"command","command":"exited","appid":70,"queued":false,"implied_by_session_end":true}}'; {exited} ;;
    "release "*)
      if [ -n "$exit_held" ]; then
        echo upload >> '{order}'
        echo '{{"event":"sync_released","appid":70,"kind":"exit"}}'
        echo '{{"event":"sync_finished","appid":70,"kind":"exit","result":"synchronized"}}'
      else
        echo '{{"event":"sync_released","appid":70,"kind":"launch"}}'
        echo "{{\"event\":\"sync_finished\",\"appid\":70,\"kind\":\"launch\",\"result\":\"$result\"}}"
      fi ;;
    shutdown) exit 0 ;;
  esac
done"#,
            launched = launched.replace("{order}", &order.display().to_string()),
            exited = exited,
            received = received.display(),
            order = order.display(),
        );
        script_host(dir, &body)
    }

    fn note(order: &Path, line: &str) {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(order)
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// One engine launch, korrid's side of ADR 0101: plugin-launch's hold
    /// (crate::steam_engine::hold, the code the game unit runs) writes at
    /// the launch hold; the game runs; the shim's `exited`, or the host's
    /// implied exit when the shim is killed, holds the upload; korrid
    /// releases it only in finish(), after the game unit (and its restore)
    /// has ended. Returns the order and the lines the host got.
    fn one_launch(cloud: bool, killed: bool) -> (String, String) {
        let temp = tempfile::tempdir().unwrap();
        let order = temp.path().join("order");
        let received = temp.path().join("received");
        let (sessions, plan) = {
            let launches = temp.path().join("launches");
            let sessions = Sessions::new(
                Arc::new(ProcessHostUnits::new(&launches)),
                &launches,
                unsafe { libc::geteuid() },
            );
            let host = holding_host(temp.path(), &order, &received, cloud);
            (sessions, plan(host, temp.path()))
        };
        sessions.start(LAUNCH, &plan, None).unwrap();
        let channel = sessions.channel(LAUNCH);
        let writes = {
            let order = order.clone();
            crate::steam_engine::hold::LaunchHold::start(
                channel.clone(),
                move || {
                    note(&order, "write");
                    Ok(())
                },
                || panic!("the writes did not fail"),
            )
            .unwrap()
        };
        let launched = Instant::now();
        Channel::open(&channel)
            .send_within(Command::Launched(70), Duration::from_secs(5))
            .unwrap();
        // The shim starts the game at the launch sync's end.
        wait_until("the launch sync did not end", || {
            read(&channel.join(super::super::host::EVENTS))
                .contains(r#""event":"sync_finished","appid":70,"kind":"launch""#)
        });
        assert_eq!(sessions.take_refusal(LAUNCH), None, "the game runs");
        assert!(
            launched.elapsed() < Duration::from_secs(2),
            "the launch does not wait: {:?}",
            launched.elapsed()
        );
        note(&order, "game");
        // The shim's `exited`, or, when the shim was killed, the line that
        // stands for the host's own implied exit.
        let line = if killed {
            "implied 70\n"
        } else {
            "exited 70\n"
        };
        let mut fifo = fs::OpenOptions::new()
            .write(true)
            .open(channel.join(super::super::host::COMMANDS))
            .unwrap();
        std::io::Write::write_all(&mut fifo, line.as_bytes()).unwrap();
        drop(fifo);
        // The game unit ends: plugin-launch restores, then the unit is gone.
        assert_eq!(writes.finish().unwrap(), Some(()));
        std::thread::sleep(5 * POLL);
        assert!(
            !read(&order).contains("upload"),
            "no upload while the game unit runs"
        );
        note(&order, "restore");
        sessions.finish(LAUNCH, Duration::from_secs(10)).unwrap();
        (read(&order), read(&received))
    }

    /// ADR 0101: download → korrid writes → the game runs → korrid
    /// restores → upload.
    #[test]
    fn a_steam_cloud_launch_writes_after_the_download_and_uploads_after_the_restore() {
        let (order, received) = one_launch(true, false);
        assert_eq!(order, "download\nwrite\ngame\nrestore\nupload\n");
        assert_eq!(
            received,
            "launched 70\nrelease 70\nexited 70\nrelease 70\nshutdown\n"
        );
    }

    /// ADR 0101: the shim was killed, so the host implies the exit. Its
    /// upload still waits for korrid, after the restore.
    #[test]
    fn a_killed_shims_implied_exit_uploads_only_after_the_restore() {
        let (order, received) = one_launch(true, true);
        assert_eq!(order, "download\nwrite\ngame\nrestore\nupload\n");
        assert_eq!(
            received,
            "launched 70\nrelease 70\nimplied 70\nrelease 70\nshutdown\n"
        );
    }

    /// A game with no Steam Cloud (or offline): the launch holds at once, so
    /// the writes come before the game with no wait, and the exit ends at
    /// once, as before: nothing waits for a release.
    #[test]
    fn a_game_without_steam_cloud_writes_at_once_and_keeps_todays_exit() {
        let (order, received) = one_launch(false, false);
        assert_eq!(order, "write\ngame\nrestore\n");
        assert_eq!(received, "launched 70\nrelease 70\nexited 70\nshutdown\n");
    }

    /// A host a previous korrid started and kept while its game ran: the
    /// new korrid still releases its held upload when the game ends.
    #[test]
    fn a_leftover_hosts_held_upload_is_released_when_its_game_ends() {
        let temp = tempfile::tempdir().unwrap();
        let order = temp.path().join("order");
        let launches = temp.path().join("launches");
        let units = Arc::new(ProcessHostUnits::new(&launches));
        let host = script_host(
            temp.path(),
            &format!(
                r#"echo '{{"event":"sync_held","appid":70,"kind":"exit"}}'
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    "release 70") echo upload >> '{order}'; echo '{{"event":"sync_finished","appid":70,"kind":"exit","result":"synchronized"}}'; exit 0 ;;
  esac
done"#,
                order = order.display()
            ),
        );
        let mode = Mode::Session {
            launch_id: LAUNCH.into(),
        };
        Channel::create(&mode.channel(&launches), unsafe { libc::geteuid() }).unwrap();
        units.start(&plan(host, temp.path()), &mode).unwrap();
        // The new korrid's sessions never started this host.
        let sessions = Sessions::new(units.clone(), &launches, unsafe { libc::geteuid() });
        sessions.finish(LAUNCH, Duration::from_secs(5)).unwrap();
        assert_eq!(read(&order), "upload\n");
        units.stop(&mode).unwrap();
    }

    #[test]
    fn an_export_outside_the_channel_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let watch = Watch {
            launch_id: LAUNCH.into(),
            reader: EventReader::new(temp.path()),
            channel: temp.path().join("c"),
            host_channel: "/run/korri-steam-host-x/channel".into(),
            context: None,
            conflicts: Arc::default(),
            health: Arc::default(),
            plan: plan(temp.path().join("host"), temp.path()),
            exit_synced: Arc::default(),
            refusal: Arc::default(),
            game_started: Arc::default(),
            question: Arc::default(),
            intent: Arc::default(),
            exit_holds: Arc::default(),
            asked: 0,
            conflict: None,
        };
        assert_eq!(
            watch
                .archive("/run/korri-steam-host-x/channel/saves/70-exit-2.tar")
                .unwrap(),
            temp.path().join("c/saves/70-exit-2.tar")
        );
        for bad in [
            "/home/korri/steam-engine/steam/userdata/x.tar",
            "/run/korri-steam-host-x/channel/saves/../../etc/passwd",
            "/run/korri-steam-host-x/channel/a/b.tar",
            "/run/korri-steam-host-x/channel/events.jsonl",
        ] {
            assert!(watch.archive(bad).is_err(), "{bad}");
        }
    }
}
