//! `korrid plugin-launch`'s side of ADR 0101's launch hold, in the game unit.
//!
//! When Steam Cloud syncs a config file, Korri writes its values after Steam
//! downloads the cloud copy. The engine host holds every session launch sync
//! that lets the game start (`sync_held`, kind `launch`), also with no Steam
//! Cloud or offline, until it gets `release <appid>`. In a Steam engine
//! launch plugin-launch, as the game user, makes the launch's native writes
//! only at that hold and then releases it. Steam's download never overwrites
//! them, and Steam sees no change of Korri's before it.
//!
//! The host bounds the hold: with no release the session program starts no
//! game and says why. A launch that never reaches the hold writes nothing.
//! The exit hold is not plugin-launch's: korrid releases it after the game
//! unit has ended (`sessions::Sessions::finish`).
use super::{
    host::{Channel, EventReader, CHANNEL_ENV},
    protocol::{Command, Event},
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::Duration,
};

/// How often plugin-launch reads the host's events until the hold. The
/// session program reads them every 500 ms; an install can take an hour.
const POLL: Duration = Duration::from_millis(100);
/// The host has the FIFO open for its whole life; this only covers a host
/// that is busy in an engine call.
const RELEASE_BOUND: Duration = Duration::from_secs(10);

/// This game unit's engine channel, as korrid binds it
/// (`/run/korri-game-<launch id>/steam-engine`).
pub(crate) fn channel() -> Result<PathBuf, String> {
    std::env::var_os(CHANNEL_ENV)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "the Steam engine launch has no engine channel".to_owned())
}

/// What plugin-launch logs when a launch with native writes ended and the
/// engine host never held it: an engine host older than the hold (version
/// skew) starts the game without waiting, so the writes never happened.
pub(crate) const NOT_HELD: &str =
    "the Steam engine host did not hold; Korri's settings were not applied";

/// The writes of one launch, made at the host's launch hold.
pub(crate) struct LaunchHold<T> {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Result<Option<T>, String>>,
    /// The launch has native writes to make: a launch that never reaches
    /// the hold then says so.
    writes: bool,
}

/// The warning for a launch's end: only when it had writes and never
/// reached the hold.
fn not_held_warning<T>(outcome: &Result<Option<T>, String>, writes: bool) -> Option<&'static str> {
    (writes && matches!(outcome, Ok(None))).then_some(NOT_HELD)
}

impl<T: Send + 'static> LaunchHold<T> {
    /// Read the host's events in `channel`. At the first launch hold run
    /// `apply` once, then send `release` for that app. When `apply` or the
    /// release fails, run `failed`, which ends the launch: the game must not
    /// start without its settings.
    pub(crate) fn start(
        channel: PathBuf,
        apply: impl FnOnce() -> Result<T, String> + Send + 'static,
        failed: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("steam-engine-hold".into())
                .spawn(move || {
                    let result = wait_and_apply(&channel, &stop, apply);
                    if result.is_err() {
                        failed();
                    }
                    result
                })
                .map_err(|error| format!("cannot watch the Steam engine host: {error}"))?
        };
        Ok(Self {
            stop,
            thread,
            writes: false,
        })
    }

    /// The launch has native writes, so ending without the hold is a
    /// warning (`NOT_HELD`).
    pub(crate) fn with_writes(mut self, writes: bool) -> Self {
        self.writes = writes;
        self
    }

    /// After the game: the writes made at the hold, `None` when the launch
    /// never reached it, or why they failed. Nothing is written after this.
    pub(crate) fn finish(self) -> Result<Option<T>, String> {
        self.stop.store(true, Ordering::SeqCst);
        let outcome = self
            .thread
            .join()
            .map_err(|_| "the Steam engine hold watch failed".to_owned())?;
        if let Some(warning) = not_held_warning(&outcome, self.writes) {
            eprintln!("korrid plugin-launch: {warning}");
        }
        outcome
    }
}

fn wait_and_apply<T>(
    channel: &std::path::Path,
    stop: &AtomicBool,
    apply: impl FnOnce() -> Result<T, String>,
) -> Result<Option<T>, String> {
    let mut reader = EventReader::new(channel);
    loop {
        // A game that already ended gets no settings.
        if stop.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let events = reader
            .read()
            .map_err(|error| format!("cannot read the Steam engine host's events: {error}"))?;
        let held = events.into_iter().find_map(|event| match event {
            Event::SyncHeld { appid, kind } if kind == "launch" => Some(appid),
            _ => None,
        });
        if let Some(appid) = held {
            // On an error the writes made so far are restored when the
            // value drops (native_config_transaction's Drop).
            let applied = apply()?;
            Channel::open(channel)
                .send_within(Command::Release(appid), RELEASE_BOUND)
                .map_err(|error| format!("cannot release the Steam engine launch: {error}"))?;
            eprintln!(
                "korrid plugin-launch: wrote the settings at the Steam Cloud hold of {appid}"
            );
            return Ok(Some(applied));
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{BufRead, BufReader, Write},
        os::unix::fs::OpenOptionsExt,
        sync::Mutex,
        time::Instant,
    };

    /// A channel with the host's event file and command FIFO, the FIFO held
    /// open by the test (a reader thread that ends with the test).
    fn channel(dir: &std::path::Path) -> (PathBuf, Arc<Mutex<Vec<String>>>) {
        let channel = dir.join("channel");
        fs::create_dir(&channel).unwrap();
        fs::write(channel.join(super::super::host::EVENTS), b"").unwrap();
        let fifo = std::ffi::CString::new(
            channel
                .join(super::super::host::COMMANDS)
                .as_os_str()
                .as_encoded_bytes(),
        )
        .unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let lines = Arc::new(Mutex::new(Vec::new()));
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(channel.join(super::super::host::COMMANDS))
            .unwrap();
        let seen = Arc::clone(&lines);
        std::thread::spawn(move || {
            use std::os::fd::AsRawFd;
            // Blocking reads from here on; the descriptor is ours alone.
            unsafe {
                let flags = libc::fcntl(file.as_raw_fd(), libc::F_GETFL);
                libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK);
            }
            for line in BufReader::new(file).lines() {
                seen.lock().unwrap().push(line.unwrap());
            }
        });
        (channel, lines)
    }

    fn emit(channel: &std::path::Path, line: &str) {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(channel.join(super::super::host::EVENTS))
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }

    fn wait_for(lines: &Mutex<Vec<String>>, count: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let seen = lines.lock().unwrap().clone();
            if seen.len() >= count || Instant::now() >= deadline {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_writes_wait_for_the_launch_hold_then_release_it() {
        let temp = tempfile::tempdir().unwrap();
        let (channel, lines) = channel(temp.path());
        let applied = Arc::new(AtomicBool::new(false));
        let hold = {
            let applied = Arc::clone(&applied);
            LaunchHold::start(
                channel.clone(),
                move || {
                    applied.store(true, Ordering::SeqCst);
                    Ok(7)
                },
                || panic!("no failure"),
            )
            .unwrap()
        };
        emit(
            &channel,
            r#"{"event":"sync_started","appid":70,"kind":"launch"}"#,
        );
        emit(
            &channel,
            r#"{"event":"sync_held","appid":70,"kind":"exit"}"#,
        );
        std::thread::sleep(4 * POLL);
        assert!(
            !applied.load(Ordering::SeqCst),
            "nothing before the launch hold"
        );
        emit(
            &channel,
            r#"{"event":"sync_held","appid":70,"kind":"launch"}"#,
        );
        assert_eq!(wait_for(&lines, 1), ["release 70"]);
        assert!(applied.load(Ordering::SeqCst));
        assert_eq!(hold.finish().unwrap(), Some(7));
    }

    #[test]
    fn a_launch_that_never_reaches_the_hold_writes_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let (channel, lines) = channel(temp.path());
        let hold = LaunchHold::start(
            channel.clone(),
            || -> Result<(), String> { panic!("no writes") },
            || panic!("no failure"),
        )
        .unwrap();
        std::thread::sleep(2 * POLL);
        assert_eq!(hold.finish().unwrap(), None);
        // A hold after the game's end gets no settings either.
        emit(
            &channel,
            r#"{"event":"sync_held","appid":70,"kind":"launch"}"#,
        );
        std::thread::sleep(2 * POLL);
        assert!(lines.lock().unwrap().is_empty());
    }

    /// Version skew: an engine host that never holds starts the game
    /// without Korri's settings, and the launch says so when it ends.
    #[test]
    fn a_launch_with_writes_that_was_never_held_warns_that_its_settings_were_not_applied() {
        let warning = "the Steam engine host did not hold; Korri's settings were not applied";
        assert_eq!(NOT_HELD, warning);
        assert_eq!(not_held_warning::<()>(&Ok(None), true), Some(warning));
        // Applied at the hold, nothing to write, or failed (already an error).
        assert_eq!(not_held_warning(&Ok(Some(())), true), None);
        assert_eq!(not_held_warning::<()>(&Ok(None), false), None);
        assert_eq!(not_held_warning::<()>(&Err("failed".into()), true), None);
        // The hold keeps whether the launch has writes.
        let temp = tempfile::tempdir().unwrap();
        let (channel, _) = channel(temp.path());
        let hold = LaunchHold::start(channel, || Ok(()), || panic!("no failure"))
            .unwrap()
            .with_writes(true);
        assert!(hold.writes);
        assert_eq!(hold.finish().unwrap(), None);
    }

    #[test]
    fn failed_writes_end_the_launch_and_release_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let (channel, lines) = channel(temp.path());
        let ended = Arc::new(AtomicBool::new(false));
        let hold = {
            let ended = Arc::clone(&ended);
            LaunchHold::start(
                channel.clone(),
                || -> Result<(), String> { Err("native TOML recovery document is invalid".into()) },
                move || ended.store(true, Ordering::SeqCst),
            )
            .unwrap()
        };
        emit(
            &channel,
            r#"{"event":"sync_held","appid":70,"kind":"launch"}"#,
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ended.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "the launch was not ended");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            hold.finish().unwrap_err(),
            "native TOML recovery document is invalid"
        );
        assert!(lines.lock().unwrap().is_empty(), "no release");
    }
}
