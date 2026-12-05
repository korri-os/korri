//! ADR 0015: every Linux launch runs under bubblewrap, as a mount view.
//!
//! This slice shows the program the host as it is. The runner's plan is
//! wrapped before any launch modifier composes it, so Gamescope stays outside
//! bubblewrap: Gamescope, then bubblewrap, then the program. A host.toml game
//! has no runner and no modifier; its command is wrapped the same way.
//!
//! The wrapped argv is
//!
//! ```text
//! korrid bubblewrap-enter BWRAP --dev-bind / / -- korrid bubblewrap-exec -- PROGRAM ARGS...
//! ```
//!
//! A modifier may put programs before this argv. It may not change or drop
//! it: korrid refuses a composition whose argv does not end with it.
//!
//! `bubblewrap-enter` stays as the parent of bubblewrap until it exits, and
//! exits with its status. It owns three facts:
//!
//! - bubblewrap keeps a parent process that waits for the program and dies at
//!   once on SIGTERM, while the program may still be writing its save (a stop
//!   gives every process in the unit SIGTERM). Its death would end korrid's
//!   wait, or a modifier's wait, early. So bubblewrap and its parent run with
//!   SIGTERM blocked.
//! - A stop can arrive before the program exists. systemd signals only the
//!   processes that exist at that moment, so a program started later would
//!   never see it. `bubblewrap-exec`, inside the namespace, asks
//!   `bubblewrap-enter` before it starts the program. A stop that reached
//!   `bubblewrap-enter` first ends the launch there, before exec. A stop
//!   that comes later reaches the program's own process, where it stays
//!   pending until that process unblocks SIGTERM: it ends before exec, or
//!   the program gets it. The program starts with the default SIGTERM and an
//!   empty signal mask, as an unwrapped program does.
//! - When bubblewrap cannot build the namespace, or the program cannot start
//!   inside it, the launch fails with that reason. `bubblewrap-enter` reports
//!   it to systemd (`STATUS=plugin-launch: ...`), to plugin-launch through
//!   the refusal file, and on stderr, and exits 1. Neither the reason nor the
//!   failure depends on the exit status of a modifier around it.
use super::plugin_launch::PluginLaunchOutput;
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{ffi::OsStrExt, net::UnixStream, process::CommandExt},
    },
    path::Path,
    process::{Command, Stdio},
};

/// The bubblewrap program in korrid's own Nix closure. The Nix package and the
/// development shell set it at build time; a build without it refuses every
/// wrapped launch.
const PROGRAM: Option<&str> = option_env!("KORRID_BWRAP");

/// korrid's subcommand that starts bubblewrap and waits for it.
pub const ENTER: &str = "bubblewrap-enter";
/// korrid's subcommand, inside the namespace, that starts the program.
pub const EXEC: &str = "bubblewrap-exec";
/// `SOCKET_FD,STDERR_FD` from `bubblewrap-enter` to `bubblewrap-exec`.
/// `bubblewrap-exec` removes it before the program starts.
const CHANNEL_ENV: &str = "KORRI_BUBBLEWRAP_CHANNEL";
/// The file in which `bubblewrap-enter` writes the reason a wrapped launch
/// failed, for plugin-launch, which waits for the whole composed launch.
pub(crate) const REFUSAL_ENV: &str = "KORRI_BUBBLEWRAP_REFUSAL_FILE";
/// Bytes of bubblewrap's own stderr kept for the reason.
const REASON_BYTES: usize = 4096;
const STOP_STATUS: i32 = 128 + libc::SIGTERM;

/// Whether this launch runs under bubblewrap. This is the one place that
/// decides it. `runner_id` is the launch's runner; a host.toml game has none.
/// `setting` is the person's resolved launch setting, when a place sets one.
/// Without one, every launch is wrapped except one by the Steam runners:
/// Steam starts its own bubblewrap (pressure-vessel) for each game, and Steam
/// saves are left to Steam Cloud (ADR 0015).
pub fn wraps(runner_id: Option<&str>, setting: Option<bool>) -> bool {
    setting.unwrap_or_else(|| !runner_id.is_some_and(is_steam_runner))
}

fn is_steam_runner(runner_id: &str) -> bool {
    runner_id
        .split_once('/')
        .is_some_and(|(plugin, _)| crate::plugin_discovery::is_steam_plugin(plugin))
}

/// The mount view: the whole host, writable where it is writable today.
/// `--dev-bind` keeps device nodes usable; `--bind` would add `nodev`.
/// bubblewrap keeps each submount's own flags, so read-only and hidden paths
/// of the game unit stay as they are.
pub fn mount_view() -> Vec<String> {
    ["--dev-bind", "/", "/"].map(String::from).to_vec()
}

fn unavailable(reason: impl std::fmt::Display) -> String {
    format!("bubblewrap is not available, so Korri did not start the game: {reason}")
}

/// The bubblewrap program, checked before korrid names it in a plan.
pub fn program() -> Result<&'static str, String> {
    let program = PROGRAM.ok_or_else(|| unavailable("this korrid was built without it"))?;
    let usable = Path::new(program).is_absolute()
        && std::fs::metadata(program).is_ok_and(|metadata| metadata.is_file());
    if !usable {
        return Err(unavailable(format!("{program} is missing")));
    }
    Ok(program)
}

/// The korrid program that runs this launch, which is also the program that
/// starts the game unit.
pub fn korrid() -> Result<String, String> {
    std::env::current_exe()
        .map_err(|error| format!("cannot name korrid for bubblewrap: {error}"))?
        .into_os_string()
        .into_string()
        .map_err(|_| "korrid's path must be UTF-8 for bubblewrap".into())
}

/// Wrap the runner's plan.
pub fn wrap(plan: &mut PluginLaunchOutput, korrid: &str) -> Result<(), String> {
    wrap_with(plan, korrid, program()?);
    Ok(())
}

pub(crate) fn wrap_with(plan: &mut PluginLaunchOutput, korrid: &str, bwrap: &str) {
    let argv: Vec<String> = std::iter::once(std::mem::take(&mut plan.command))
        .chain(std::mem::take(&mut plan.args))
        .collect();
    let mut wrapped = wrapped_argv(korrid, bwrap, &argv).into_iter();
    plan.command = wrapped.next().expect("a wrapped argv names korrid");
    plan.args = wrapped.collect();
}

/// Wrap a whole command, as for a host.toml game.
pub fn wrap_command(command: &[String], korrid: &str) -> Result<Vec<String>, String> {
    Ok(wrapped_argv(korrid, program()?, command))
}

fn wrapped_argv(korrid: &str, bwrap: &str, argv: &[String]) -> Vec<String> {
    let mut wrapped = vec![korrid.to_owned(), ENTER.to_owned(), bwrap.to_owned()];
    wrapped.extend(mount_view());
    wrapped.extend(["--".into(), korrid.into(), EXEC.into(), "--".into()]);
    wrapped.extend_from_slice(argv);
    wrapped
}

/// Whether `argv` ends with the wrapped `runner_argv`: the runner under this
/// korrid's bubblewrap, with only programs before it.
pub(crate) fn holds(argv: &[String], runner_argv: &[String]) -> bool {
    let Some(start) = argv
        .len()
        .checked_sub(runner_argv.len() + mount_view().len() + 7)
    else {
        return false;
    };
    let tail = &argv[start..];
    let Ok(bwrap) = program() else {
        return false;
    };
    let korrid = &tail[0];
    Path::new(korrid).is_absolute() && tail == wrapped_argv(korrid, bwrap, runner_argv).as_slice()
}

/// The refusal for a modifier whose composition does not keep the wrapped
/// runner as the end of its argv.
pub(crate) const DROPPED: &str = "the composition does not end with the game under bubblewrap, so Korri did not start the game; a modifier may only put programs before it";

/// Start bubblewrap once with this launch's mount view, before any declared
/// effect and before any modifier starts. When it cannot build the
/// namespace, the launch is refused with bubblewrap's own reason. Korri never
/// starts the game without it. The launch's own invocation reports its own
/// failure too (`enter`).
pub fn probe() -> Result<(), String> {
    probe_with(program()?)
}

pub(crate) fn probe_with(bwrap: &str) -> Result<(), String> {
    let output = Command::new(bwrap)
        .args(mount_view())
        .args(["--", bwrap, "--version"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| cannot_start(&error.to_string()))?;
    if output.status.success() {
        return Ok(());
    }
    Err(cannot_start(&reason_text(&output.stderr)))
}

fn reason_text(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        "it exited without a reason".into()
    } else {
        lines.join("; ")
    }
}

fn cannot_start(reason: &str) -> String {
    format!(
        "bubblewrap cannot start, so Korri did not start the game: {}",
        super::redaction::status_text(reason, 600)
    )
}

/// `korrid bubblewrap-enter BWRAP ARGS...`: start the compiled bubblewrap,
/// and only it, wait for it, and return the exit status for this process.
/// It must run before any other thread starts: SIGTERM is blocked in this
/// thread only.
pub fn enter(arguments: &[OsString]) -> i32 {
    match supervise(arguments) {
        Ok(status) => status,
        Err(reason) => {
            refuse(&reason);
            1
        }
    }
}

fn refuse(reason: &str) {
    eprintln!("korrid {ENTER}: {reason}");
    super::plugin_launch::notify_failure(reason);
    if let Some(path) = std::env::var_os(REFUSAL_ENV) {
        if let Err(error) = write_refusal(Path::new(&path), reason) {
            eprintln!("korrid {ENTER}: cannot record the refusal: {error}");
        }
    }
}

fn write_refusal(path: &Path, reason: &str) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.write_all(super::redaction::status_text(reason, 1024).as_bytes())
}

/// plugin-launch's side of the refusal file: a private folder for one launch.
pub(crate) struct Refusal(tempfile::TempDir);

impl Refusal {
    pub(crate) fn new() -> Result<Self, String> {
        tempfile::Builder::new()
            .prefix("korri-bubblewrap-")
            .tempdir()
            .map(Self)
            .map_err(|error| format!("cannot prepare the bubblewrap refusal file: {error}"))
    }

    pub(crate) fn path(&self) -> std::path::PathBuf {
        self.0.path().join("refusal")
    }

    /// The reason a wrapped launch failed, if `bubblewrap-enter` wrote one.
    pub(crate) fn reason(&self) -> Option<String> {
        let mut text = String::new();
        std::fs::File::open(self.path())
            .ok()?
            .take(4096)
            .read_to_string(&mut text)
            .ok()?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

fn sigset(signals: &[libc::c_int]) -> libc::sigset_t {
    let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::sigemptyset(&mut set);
        for signal in signals {
            libc::sigaddset(&mut set, *signal);
        }
    }
    set
}

fn mask(how: libc::c_int, signals: &[libc::c_int]) -> std::io::Result<()> {
    let set = sigset(signals);
    match unsafe { libc::pthread_sigmask(how, &set, std::ptr::null_mut()) } {
        0 => Ok(()),
        error => Err(std::io::Error::from_raw_os_error(error)),
    }
}

fn block(signals: &[libc::c_int]) -> std::io::Result<()> {
    mask(libc::SIG_BLOCK, signals)
}

/// Block exactly these signals. A signal mask survives fork and exec.
fn set_mask(signals: &[libc::c_int]) -> std::io::Result<()> {
    mask(libc::SIG_SETMASK, signals)
}

fn keep_open_across_exec(fd: RawFd) -> std::io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn close_on_exec(fd: RawFd) -> std::io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn set_nonblocking(fd: RawFd) -> std::io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Read what is there now. `Ok(None)` is the end of the stream.
fn read_now(fd: RawFd, buffer: &mut [u8]) -> std::io::Result<Option<usize>> {
    loop {
        let read = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
        if read > 0 {
            return Ok(Some(read as usize));
        }
        if read == 0 {
            return Ok(None);
        }
        let error = std::io::Error::last_os_error();
        match error.kind() {
            std::io::ErrorKind::Interrupted => continue,
            std::io::ErrorKind::WouldBlock => return Ok(Some(0)),
            _ => return Err(error),
        }
    }
}

/// What `bubblewrap-enter` knows about the launch while it waits.
#[derive(Default)]
struct Watch {
    stop: bool,
    asked: bool,
    exec_failure: Option<String>,
    status: Option<i32>,
    reason: Vec<u8>,
    messages: Vec<u8>,
}

fn supervise(arguments: &[OsString]) -> Result<i32, String> {
    let Some((bwrap, rest)) = arguments.split_first() else {
        return Err(format!("usage: korrid {ENTER} BWRAP ARGS..."));
    };
    let expected = program()?;
    if bwrap.as_bytes() != expected.as_bytes() {
        return Err(format!("{ENTER} starts only {expected}"));
    }
    // Block before anything starts, so no stop is lost or kills this process.
    block(&[libc::SIGTERM, libc::SIGCHLD]).map_err(|e| cannot_start(&e.to_string()))?;
    let signals = {
        let set = sigset(&[libc::SIGTERM, libc::SIGCHLD]);
        let fd = unsafe { libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK) };
        if fd < 0 {
            return Err(cannot_start(&std::io::Error::last_os_error().to_string()));
        }
        unsafe { OwnedFd::from_raw_fd(fd) }
    };
    let (ours, theirs) = UnixStream::pair().map_err(|e| cannot_start(&e.to_string()))?;
    let mut pipe = [0; 2];
    if unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(cannot_start(&std::io::Error::last_os_error().to_string()));
    }
    let (capture, capture_write) =
        unsafe { (OwnedFd::from_raw_fd(pipe[0]), OwnedFd::from_raw_fd(pipe[1])) };
    let stderr = unsafe { libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3) };
    if stderr < 0 {
        return Err(cannot_start(&std::io::Error::last_os_error().to_string()));
    }
    let stderr = unsafe { OwnedFd::from_raw_fd(stderr) };
    let bwrap_pid = {
        let mut command = Command::new(bwrap);
        command
            .args(rest)
            .stderr(Stdio::from(capture_write))
            .env(
                CHANNEL_ENV,
                format!("{},{}", theirs.as_raw_fd(), stderr.as_raw_fd()),
            )
            .env_remove(REFUSAL_ENV);
        let keep = [theirs.as_raw_fd(), stderr.as_raw_fd()];
        // bubblewrap, its parent process and bubblewrap-exec keep SIGTERM
        // blocked; SIGCHLD is bubblewrap's own again.
        unsafe {
            command.pre_exec(move || {
                for fd in keep {
                    keep_open_across_exec(fd)?;
                }
                set_mask(&[libc::SIGTERM])
            });
        }
        command
            .spawn()
            .map_err(|error| cannot_start(&error.to_string()))?
            .id() as libc::pid_t
    };
    drop(theirs);
    drop(stderr);
    let mut ours = ours;
    set_nonblocking(ours.as_raw_fd()).map_err(|e| e.to_string())?;
    set_nonblocking(capture.as_raw_fd()).map_err(|e| e.to_string())?;
    let mut watch = Watch::default();
    let mut channel_open = true;
    let mut capture_open = true;
    while watch.status.is_none() {
        let mut fds = vec![libc::pollfd {
            fd: signals.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        }];
        if channel_open {
            fds.push(libc::pollfd {
                fd: ours.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
        }
        if capture_open {
            fds.push(libc::pollfd {
                fd: capture.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
        }
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("waiting for bubblewrap failed: {error}"));
        }
        // Signals first: a stop and the program's question can arrive in
        // the same wake-up, and the answer must see the stop.
        watch.signals(signals.as_raw_fd(), bwrap_pid)?;
        if capture_open {
            capture_open = watch.capture(capture.as_raw_fd())?;
        }
        if channel_open {
            channel_open = watch.channel(&mut ours, signals.as_raw_fd(), bwrap_pid)?;
        }
    }
    // bubblewrap has exited; take what it wrote last.
    if capture_open {
        watch.capture(capture.as_raw_fd())?;
    }
    if channel_open {
        watch.channel(&mut ours, signals.as_raw_fd(), bwrap_pid)?;
    }
    watch.outcome()
}

impl Watch {
    fn signals(&mut self, fd: RawFd, bwrap: libc::pid_t) -> Result<(), String> {
        let mut info = [0u8; std::mem::size_of::<libc::signalfd_siginfo>()];
        loop {
            match read_now(fd, &mut info).map_err(|e| e.to_string())? {
                Some(0) | None => break,
                Some(_) => {}
            }
            let signal =
                unsafe { std::ptr::read_unaligned(info.as_ptr().cast::<libc::signalfd_siginfo>()) }
                    .ssi_signo as libc::c_int;
            if signal == libc::SIGTERM {
                // After the answer, the program's process exists and gets
                // its own stop; this one is not passed on twice.
                self.stop |= !self.asked;
            }
        }
        // Reap every child: as a host.toml game's unit process this is the
        // PID namespace's init, and orphans become its children.
        loop {
            let mut status = 0;
            let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
            if pid <= 0 {
                break;
            }
            if pid == bwrap {
                self.status = Some(super::plugin_launch::exit_code(status));
            }
        }
        Ok(())
    }

    fn capture(&mut self, fd: RawFd) -> Result<bool, String> {
        let mut buffer = [0u8; 4096];
        loop {
            match read_now(fd, &mut buffer).map_err(|e| e.to_string())? {
                None => return Ok(false),
                Some(0) => return Ok(true),
                Some(read) => {
                    // bubblewrap's stderr is the launch's stderr too.
                    let _ = std::io::stderr().write_all(&buffer[..read]);
                    if !self.asked {
                        self.reason.extend_from_slice(&buffer[..read]);
                        let excess = self.reason.len().saturating_sub(REASON_BYTES);
                        self.reason.drain(..excess);
                    }
                }
            }
        }
    }

    fn channel(
        &mut self,
        stream: &mut UnixStream,
        signals: RawFd,
        bwrap: libc::pid_t,
    ) -> Result<bool, String> {
        let mut buffer = [0u8; 1024];
        let open = loop {
            match read_now(stream.as_raw_fd(), &mut buffer).map_err(|e| e.to_string())? {
                None => break false,
                Some(0) => break true,
                Some(read) => self.messages.extend_from_slice(&buffer[..read]),
            }
        };
        while let Some(end) = self.messages.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.messages.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line[..end]).into_owned();
            if line == "ready" && !self.asked {
                // Every stop sent before this process read the question is
                // pending now. A later one reaches the program's process.
                self.signals(signals, bwrap)?;
                self.asked = true;
                let answer: &[u8] = if self.stop { b"stop\n" } else { b"start\n" };
                // A program process that is gone already needs no answer.
                let _ = stream.write_all(answer);
            } else if let Some(failure) = line.strip_prefix("failed ") {
                self.exec_failure = Some(failure.to_owned());
            }
        }
        Ok(open)
    }

    fn outcome(self) -> Result<i32, String> {
        let status = self.status.unwrap_or(1);
        if !self.asked {
            let reason = reason_text(&self.reason);
            return Err(cannot_start(&if self.reason.is_empty() {
                format!("it exited with status {status} without a reason")
            } else {
                reason
            }));
        }
        if let Some(failure) = self.exec_failure {
            return Err(failure);
        }
        Ok(status)
    }
}

/// `korrid bubblewrap-exec -- PROGRAM ARGS...`, inside the namespace: ask
/// `bubblewrap-enter` whether to start, then start the program with the
/// default SIGTERM and an empty signal mask (std's exec keeps the mask). Returns the exit status for this
/// process only when the program does not start.
pub fn exec(arguments: &[OsString]) -> i32 {
    let usage = || {
        eprintln!("korrid {EXEC}: usage: korrid {EXEC} -- PROGRAM ARGS...");
        127
    };
    let [separator, program, rest @ ..] = arguments else {
        return usage();
    };
    if separator != OsStr::new("--") {
        return usage();
    }
    let Some((socket, stderr)) = std::env::var(CHANNEL_ENV)
        .ok()
        .and_then(|value| {
            let (socket, stderr) = value.split_once(',')?;
            Some((socket.parse::<RawFd>().ok()?, stderr.parse::<RawFd>().ok()?))
        })
        .filter(|(socket, stderr)| *socket > 2 && *stderr > 2 && socket != stderr)
    else {
        eprintln!("korrid {EXEC}: runs only under korrid {ENTER}");
        return 127;
    };
    // From here bubblewrap's stderr capture is not the program's stderr.
    if unsafe { libc::dup2(stderr, 2) } < 0 || unsafe { libc::close(stderr) } < 0 {
        eprintln!(
            "korrid {EXEC}: cannot restore stderr: {}",
            std::io::Error::last_os_error()
        );
        return 127;
    }
    if let Err(error) = close_on_exec(socket) {
        eprintln!("korrid {EXEC}: cannot close the channel at exec: {error}");
        return 127;
    }
    let mut stream = unsafe { UnixStream::from_raw_fd(socket) };
    let mut answer = String::new();
    let asked = stream.write_all(b"ready\n").is_ok()
        && std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut answer).is_ok();
    if !asked || answer != "start\n" {
        // A stop came before the program started: end before exec, with the
        // status of a program that SIGTERM ended.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            let _ = mask(libc::SIG_UNBLOCK, &[libc::SIGTERM]);
            libc::raise(libc::SIGTERM);
        }
        return STOP_STATUS;
    }
    let mut command = Command::new(program);
    command.args(rest).env_remove(CHANNEL_ENV);
    // The default SIGTERM and an empty mask, as for an unwrapped program. A
    // stop pending in this process ends it here, before the program starts.
    unsafe {
        command.pre_exec(|| {
            if libc::signal(libc::SIGTERM, libc::SIG_DFL) == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error());
            }
            set_mask(&[])
        });
    }
    let failure = format!(
        "cannot start {}: {}",
        Path::new(program).display(),
        command.exec()
    );
    let _ = stream.write_all(format!("failed {failure}\n").as_bytes());
    eprintln!("korrid {EXEC}: {failure}");
    127
}

/// The runner's own arguments inside a wrapped plan, for tests that check
/// what the runner asked for.
#[cfg(test)]
pub(crate) fn runner_args(plan: &PluginLaunchOutput) -> &[String] {
    match plan.args.iter().position(|arg| arg == EXEC) {
        Some(exec) => &plan.args[exec + 3..],
        None => &plan.args,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn plan(command: &str, args: &[&str]) -> PluginLaunchOutput {
        PluginLaunchOutput {
            command: command.into(),
            args: args.iter().map(|v| v.to_string()).collect(),
            env: HashMap::from([("KEEP".into(), "yes".into())]),
            env_unset: vec!["GONE".into()],
            cwd: Some("/games".into()),
            directories: vec![],
            files: vec![],
            toml_updates: vec![],
            save_locations: vec![],
        }
    }

    #[test]
    fn every_launch_is_wrapped_except_steam_and_the_setting_decides_first() {
        assert!(wraps(Some("@korri:mgba/mgba"), None));
        assert!(wraps(Some("@korri:retroarch/retroarch"), None));
        assert!(!wraps(Some("@korri:steam/engine"), None));
        assert!(!wraps(Some("@korri:steam/steam"), None));
        assert!(wraps(Some("@korri:steam/engine"), Some(true)));
        assert!(!wraps(Some("@korri:mgba/mgba"), Some(false)));
        // A runner named steam in another plugin is not a Steam runner.
        assert!(wraps(Some("@korri:proton/steam"), None));
        // A host.toml game has no runner; the person's setting still decides.
        assert!(wraps(None, None));
        assert!(!wraps(None, Some(false)));
    }

    #[test]
    fn the_runner_argv_is_the_untouched_tail_of_the_wrapped_argv() {
        let mut wrapped = plan("/nix/store/x-mgba/bin/mgba", &["-f", "/roms/a b.gba"]);
        wrap_with(
            &mut wrapped,
            "/nix/store/k/bin/korrid",
            "/nix/store/b/bin/bwrap",
        );
        assert_eq!(wrapped.command, "/nix/store/k/bin/korrid");
        assert_eq!(
            wrapped.args,
            [
                "bubblewrap-enter",
                "/nix/store/b/bin/bwrap",
                "--dev-bind",
                "/",
                "/",
                "--",
                "/nix/store/k/bin/korrid",
                "bubblewrap-exec",
                "--",
                "/nix/store/x-mgba/bin/mgba",
                "-f",
                "/roms/a b.gba",
            ]
        );
        // Environment, cwd and effects stay with the plan, unchanged.
        let original = plan("/nix/store/x-mgba/bin/mgba", &["-f", "/roms/a b.gba"]);
        assert_eq!(wrapped.env, original.env);
        assert_eq!(wrapped.env_unset, original.env_unset);
        assert_eq!(wrapped.cwd, original.cwd);
    }

    #[test]
    fn the_mount_view_is_the_host_as_it_is() {
        assert_eq!(mount_view(), ["--dev-bind", "/", "/"]);
    }

    #[test]
    fn a_bubblewrap_that_cannot_start_refuses_with_its_own_reason() {
        let root = tempfile::tempdir().unwrap();
        let fake = root.path().join("bwrap");
        std::fs::write(
            &fake,
            "#!/bin/sh\necho 'bwrap: setting up uid map: Permission denied' >&2\nexit 1\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            probe_with(fake.to_str().unwrap()).unwrap_err(),
            "bubblewrap cannot start, so Korri did not start the game: bwrap: setting up uid map: Permission denied"
        );
        let missing = root.path().join("missing");
        assert!(probe_with(missing.to_str().unwrap())
            .unwrap_err()
            .starts_with("bubblewrap cannot start, so Korri did not start the game: "));
    }

    #[test]
    fn enter_starts_only_the_compiled_bubblewrap() {
        assert_eq!(enter(&["/bin/sh".into(), "-c".into(), "true".into()]), 1);
        assert_eq!(enter(&[]), 1);
        assert_eq!(exec(&["/bin/true".into()]), 127);
        // Outside bubblewrap-enter there is no channel, and nothing starts.
        assert_eq!(exec(&["--".into(), "/bin/true".into()]), 127);
    }

    #[test]
    fn only_the_wrapped_runner_at_the_end_counts_as_held() {
        let Ok(bwrap) = program() else {
            return;
        };
        let runner = ["/bin/game".to_owned(), "a".into()];
        let child = wrapped_argv("/k/korrid", bwrap, &runner);
        let mut composed = vec!["/bin/gamescope".to_owned(), "--".into()];
        composed.extend(child.clone());
        assert!(holds(&child, &runner));
        assert!(holds(&composed, &runner));
        // Dropped, changed, or with arguments after it.
        assert!(!holds(
            &[
                "/bin/gamescope".into(),
                "--".into(),
                "/bin/game".into(),
                "a".into()
            ],
            &runner
        ));
        let mut appended = composed.clone();
        appended.push("extra".into());
        assert!(!holds(&appended, &runner));
        let other = wrapped_argv("/k/korrid", bwrap, &["/bin/other".into(), "a".into()]);
        assert!(!holds(&other, &runner));
        let relative = wrapped_argv("korrid", bwrap, &runner);
        assert!(!holds(&relative, &runner));
    }
}
