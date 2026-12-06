//! ADR 0015: every Linux launch runs under bubblewrap, as a mount view.
//!
//! The program sees the host as it is, changed only by the binds its runner
//! declares (`binds.rs`). The runner's plan is wrapped before any launch
//! modifier composes it, so Gamescope stays outside bubblewrap: Gamescope,
//! then bubblewrap, then the program. A host.toml game has no runner, no
//! binds and no modifier; its command is wrapped the same way.
//!
//! The wrapped argv is
//!
//! ```text
//! korrid bubblewrap-enter BWRAP --dev-bind / / [CAPS...] -- korrid bubblewrap-exec BINDS... -- PROGRAM ARGS...
//! ```
//!
//! A plan with binds gives `bubblewrap-exec` CAP_SYS_ADMIN and CAP_SETPCAP
//! in the namespace's own user namespace (`CAPS`). `bubblewrap-exec` makes
//! the binds with mount(2), then drops every capability, including from the
//! bounding set, before the program starts. bubblewrap cannot make them:
//! it opens every folder above a bind's target for reading, and the game
//! user may only pass through the folders above the account root (#660).
//! The program starts with no capability, as without binds.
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
//!   SIGTERM blocked. korrid's main blocks it before it reads its arguments:
//!   a host.toml game's `bubblewrap-enter` is PID 1 of the unit's PID
//!   namespace, and the kernel drops a default, unblocked SIGTERM sent to it.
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
//!   inside it, the launch fails with that reason, on stderr and with exit
//!   status 1. Under plugin-launch, the namespace's init, `bubblewrap-enter`
//!   connects to plugin-launch before it starts bubblewrap and sends the
//!   reason there (`Refusals`). plugin-launch waits for every connected
//!   `bubblewrap-enter` after the composed launch ends, and fails the unit
//!   with the reason. The channel is named after the PID namespace, so it
//!   depends on neither the exit status nor the environment of a modifier
//!   around it. Without plugin-launch (a host.toml game), `bubblewrap-enter`
//!   reports to systemd itself (`STATUS=plugin-launch: ...`). Each side
//!   applies korrid's launch redaction before it publishes the reason.
use super::plugin_launch::PluginLaunchOutput;
#[cfg(target_os = "android")]
use std::os::android::net::SocketAddrExt;
#[cfg(target_os = "linux")]
use std::os::linux::net::SocketAddrExt;
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{
            ffi::OsStrExt,
            net::{SocketAddr, UnixListener, UnixStream},
            process::CommandExt,
        },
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
/// Bytes of bubblewrap's own stderr kept for the reason.
const REASON_BYTES: usize = 4096;
/// Characters of a published refusal, as systemd's STATUS= keeps them.
const REFUSAL_CHARS: usize = 1024;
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

/// What `bubblewrap-exec` needs, in the namespace's user namespace only, to
/// make a plan's binds and then drop them and every other capability.
fn bind_capabilities() -> Vec<String> {
    ["--cap-add", "CAP_SYS_ADMIN", "--cap-add", "CAP_SETPCAP"]
        .map(String::from)
        .to_vec()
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

/// Wrap the runner's plan, with the binds it declares. The plan's binds
/// must have passed `binds::validate`.
pub fn wrap(plan: &mut PluginLaunchOutput, save_root: &str, korrid: &str) -> Result<(), String> {
    wrap_with(plan, save_root, korrid, program()?);
    Ok(())
}

pub(crate) fn wrap_with(plan: &mut PluginLaunchOutput, save_root: &str, korrid: &str, bwrap: &str) {
    let binds = bind_arguments(plan, save_root);
    let argv: Vec<String> = std::iter::once(std::mem::take(&mut plan.command))
        .chain(std::mem::take(&mut plan.args))
        .collect();
    let mut wrapped = wrapped_argv(korrid, bwrap, &binds, &argv).into_iter();
    plan.command = wrapped.next().expect("a wrapped argv names korrid");
    plan.args = wrapped.collect();
}

/// The bubblewrap arguments of a plan's binds.
pub(crate) fn bind_arguments(plan: &PluginLaunchOutput, save_root: &str) -> Vec<String> {
    super::binds::arguments(
        save_root,
        &plan.save_locations,
        &plan.save_binds,
        &plan.runtime_binds,
    )
}

/// Wrap a whole command, as for a host.toml game.
pub fn wrap_command(command: &[String], korrid: &str) -> Result<Vec<String>, String> {
    Ok(wrapped_argv(korrid, program()?, &[], command))
}

fn wrapped_argv(korrid: &str, bwrap: &str, binds: &[String], argv: &[String]) -> Vec<String> {
    let mut wrapped = vec![korrid.to_owned(), ENTER.to_owned(), bwrap.to_owned()];
    wrapped.extend(mount_view());
    if !binds.is_empty() {
        wrapped.extend(bind_capabilities());
    }
    wrapped.extend(["--".into(), korrid.into(), EXEC.into()]);
    wrapped.extend_from_slice(binds);
    wrapped.push("--".into());
    wrapped.extend_from_slice(argv);
    wrapped
}

/// Whether `argv` ends with the wrapped `runner_argv` and its `binds`: the
/// runner under this korrid's bubblewrap, with only programs before it.
pub(crate) fn holds(argv: &[String], runner_argv: &[String], binds: &[String]) -> bool {
    let Ok(bwrap) = program() else {
        return false;
    };
    let length = wrapped_argv("", bwrap, binds, runner_argv).len();
    let Some(start) = argv.len().checked_sub(length) else {
        return false;
    };
    let tail = &argv[start..];
    let korrid = &tail[0];
    Path::new(korrid).is_absolute()
        && tail == wrapped_argv(korrid, bwrap, binds, runner_argv).as_slice()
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
/// thread only. korrid's main blocks it before it reads its arguments.
pub fn enter(arguments: &[OsString]) -> i32 {
    // Connected before bubblewrap starts, and open until this process ends:
    // plugin-launch waits for this connection after the composed launch ends.
    let report = Report::connect();
    match supervise(arguments) {
        Ok(status) => status,
        Err(reason) => {
            report.refuse(&reason);
            1
        }
    }
}

/// Where `bubblewrap-enter` sends the reason a wrapped launch failed.
struct Report(Option<UnixStream>);

impl Report {
    /// plugin-launch's channel, when plugin-launch is the init of this PID
    /// namespace. The listener must be PID 1 here and run as this user.
    fn connect() -> Self {
        if unsafe { libc::getpid() } == 1 {
            return Self(None);
        }
        let stream = channel_address()
            .and_then(|address| UnixStream::connect_addr(&address))
            .ok()
            .filter(|stream| {
                peer(stream)
                    .is_ok_and(|peer| peer.pid == 1 && peer.uid == unsafe { libc::geteuid() })
            });
        Self(stream)
    }

    fn refuse(self, reason: &str) {
        // The launch's environment values: what bubblewrap and the program
        // print can contain them (an LD_PRELOAD path, a token). plugin-launch
        // redacts again with the composition's words before it publishes.
        let mut redaction = super::redaction::LaunchRedaction::default();
        redaction
            .add_env(std::env::vars_os().map(|(_, value)| value.to_string_lossy().into_owned()));
        let reason = super::redaction::status_text(&redaction.text(reason), REFUSAL_CHARS);
        let sent = self
            .0
            .is_some_and(|mut stream| stream.write_all(reason.as_bytes()).is_ok());
        // plugin-launch logs and publishes what it heard, after its own
        // redaction with the composition's words. Without it this process
        // publishes the reason itself.
        if !sent {
            eprintln!("korrid {ENTER}: {reason}");
            super::plugin_launch::notify_failure(&reason);
        }
    }
}

/// The abstract socket of this PID namespace's plugin-launch. Every process
/// of one launch shares the namespace, whatever a modifier does to the
/// environment, and no other launch does.
fn channel_address() -> std::io::Result<SocketAddr> {
    use std::os::unix::fs::MetadataExt;
    let namespace = std::fs::metadata("/proc/self/ns/pid")?.ino();
    SocketAddr::from_abstract_name(format!("korri-bubblewrap-{namespace}"))
}

/// The process and user at the other end, as this process's namespaces see
/// them. A process outside this PID namespace has pid 0.
fn peer(socket: &impl AsRawFd) -> std::io::Result<libc::ucred> {
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let result = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut length,
        )
    };
    if result < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(credentials)
}

/// plugin-launch's side, as the init of the game's PID namespace: hear the
/// reason a wrapped launch failed, and wait for every `bubblewrap-enter`
/// that connected, so the composed launch's end, or a modifier that exits
/// first, cannot end the unit before the wrapped game has.
pub(crate) struct Refusals(UnixListener);

/// What the init saw when the launch ended.
pub(crate) struct Ended {
    /// The composed launch's exit status.
    pub status: i32,
    /// The reason a wrapped launch failed, as `bubblewrap-enter` sent it.
    pub refusal: Option<String>,
}

impl Refusals {
    /// Listen before the composed launch starts.
    pub(crate) fn listen() -> Result<Self, String> {
        let listen = || -> std::io::Result<UnixListener> {
            let listener = UnixListener::bind_addr(&channel_address()?)?;
            listener.set_nonblocking(true)?;
            Ok(listener)
        };
        listen()
            .map(Self)
            .map_err(|error| format!("cannot prepare the bubblewrap refusal channel: {error}"))
    }

    /// Wait for the composed launch, which runs as `launch`, and then for
    /// every `bubblewrap-enter` that connected before it ended. Orphans of
    /// the namespace are reaped as they end.
    pub(crate) fn wait(self, launch: libc::pid_t) -> Result<Ended, String> {
        let exits = reap_in_background()?;
        let mut pending = Vec::new();
        let mut exits_open = true;
        let mut status = None;
        let mut connections: Vec<(UnixStream, Vec<u8>)> = Vec::new();
        let mut refusal = None;
        loop {
            if status.is_some() {
                // Everything that connected before the composed launch
                // ended. A later `bubblewrap-enter` ends with the namespace
                // before it starts anything.
                self.accept(&mut connections)?;
                if connections.is_empty() {
                    break;
                }
            } else if !exits_open {
                return Err("the composed launch's exit status was lost".into());
            }
            let mut fds = Vec::new();
            if exits_open {
                fds.push(pollin(exits.as_raw_fd()));
            }
            fds.push(pollin(self.0.as_raw_fd()));
            fds.extend(
                connections
                    .iter()
                    .map(|(stream, _)| pollin(stream.as_raw_fd())),
            );
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("waiting for the game failed: {error}"));
            }
            if exits_open {
                let mut buffer = [0u8; 512];
                loop {
                    match read_now(exits.as_raw_fd(), &mut buffer).map_err(|e| e.to_string())? {
                        None => {
                            exits_open = false;
                            break;
                        }
                        Some(0) => break,
                        Some(read) => pending.extend_from_slice(&buffer[..read]),
                    }
                }
                while pending.len() >= 8 {
                    let record: Vec<u8> = pending.drain(..8).collect();
                    let pid = libc::pid_t::from_ne_bytes(record[..4].try_into().unwrap());
                    let code = libc::c_int::from_ne_bytes(record[4..].try_into().unwrap());
                    if pid == launch {
                        status = Some(super::plugin_launch::exit_code(code));
                    }
                }
            }
            self.accept(&mut connections)?;
            let mut index = 0;
            while index < connections.len() {
                let (stream, text) = &mut connections[index];
                let mut buffer = [0u8; 1024];
                let open = loop {
                    match read_now(stream.as_raw_fd(), &mut buffer) {
                        Ok(None) | Err(_) => break false,
                        Ok(Some(0)) => break true,
                        Ok(Some(read)) => {
                            let room = (4 * REFUSAL_CHARS).saturating_sub(text.len());
                            text.extend_from_slice(&buffer[..read.min(room)]);
                        }
                    }
                };
                if open {
                    index += 1;
                    continue;
                }
                let (_, text) = connections.swap_remove(index);
                let text = String::from_utf8_lossy(&text).trim().to_owned();
                if refusal.is_none() && !text.is_empty() {
                    refusal = Some(text);
                }
            }
        }
        Ok(Ended {
            status: status.expect("the loop ends only after the composed launch"),
            refusal,
        })
    }

    /// Take every waiting connection from a process of this launch.
    fn accept(&self, connections: &mut Vec<(UnixStream, Vec<u8>)>) -> Result<(), String> {
        loop {
            match self.0.accept() {
                Ok((stream, _)) => {
                    // A process outside this PID namespace has pid 0 here.
                    let ours = peer(&stream)
                        .is_ok_and(|peer| peer.pid > 0 && peer.uid == unsafe { libc::geteuid() });
                    if ours && stream.set_nonblocking(true).is_ok() {
                        connections.push((stream, Vec::new()));
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::Interrupted | std::io::ErrorKind::ConnectionAborted
                    ) => {}
                Err(error) => return Err(format!("waiting for bubblewrap failed: {error}")),
            }
        }
    }
}

fn pollin(fd: RawFd) -> libc::pollfd {
    libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    }
}

/// A thread that reaps every child of this process as it ends and writes
/// `pid, status` to the returned pipe. The pipe ends when no child is left.
/// A thread and not a SIGCHLD signalfd: the async runtime's threads do not
/// block SIGCHLD, so one of them could take the signal.
fn reap_in_background() -> Result<OwnedFd, String> {
    let failed = |error: std::io::Error| format!("cannot wait for the game: {error}");
    let mut pipe = [0; 2];
    if unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(failed(std::io::Error::last_os_error()));
    }
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(pipe[0]), OwnedFd::from_raw_fd(pipe[1])) };
    // Only the reader does not block. A record must never be dropped.
    set_nonblocking(read.as_raw_fd()).map_err(failed)?;
    std::thread::Builder::new()
        .name("namespace-reaper".into())
        .spawn(move || {
            let mut write = std::fs::File::from(write);
            loop {
                let mut status = 0;
                let pid = unsafe { libc::waitpid(-1, &mut status, 0) };
                if pid < 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    // ECHILD: nothing is left in the namespace.
                    return;
                }
                let mut record = [0u8; 8];
                record[..4].copy_from_slice(&pid.to_ne_bytes());
                record[4..].copy_from_slice(&status.to_ne_bytes());
                // The reader is gone once the launch has ended.
                if write.write_all(&record).is_err() {
                    return;
                }
            }
        })
        .map_err(failed)?;
    Ok(read)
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

/// The first step of korrid's main, before it reads its arguments: block
/// SIGTERM, so a stop that reaches `bubblewrap-enter` or `bubblewrap-exec`
/// stays pending until they take it. Returns the mask from before, for
/// every other subcommand.
pub fn block_stop() -> std::io::Result<libc::sigset_t> {
    let set = sigset(&[libc::SIGTERM]);
    let mut previous: libc::sigset_t = unsafe { std::mem::zeroed() };
    match unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &set, &mut previous) } {
        0 => Ok(previous),
        error => Err(std::io::Error::from_raw_os_error(error)),
    }
}

/// Put back the mask that `block_stop` returned.
pub fn restore_mask(previous: &libc::sigset_t) -> std::io::Result<()> {
    match unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, previous, std::ptr::null_mut()) } {
        0 => Ok(()),
        error => Err(std::io::Error::from_raw_os_error(error)),
    }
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
    /// The program's environment, for `bubblewrap-exec` to apply at its
    /// final exec only (`environment_block`).
    environment: Vec<u8>,
}

/// This process's environment as `bubblewrap-exec` reads it after
/// `start`: its length as 8 little-endian bytes, then each `KEY=VALUE`
/// followed by NUL.
fn environment_block() -> Vec<u8> {
    let mut entries = Vec::new();
    for (key, value) in std::env::vars_os() {
        entries.extend_from_slice(key.as_bytes());
        entries.push(b'=');
        entries.extend_from_slice(value.as_bytes());
        entries.push(0);
    }
    let mut block = (entries.len() as u64).to_le_bytes().to_vec();
    block.extend(entries);
    block
}

/// The most environment `bubblewrap-exec` accepts.
const ENVIRONMENT_BYTES: u64 = 16 << 20;

/// bubblewrap's options, exactly as `wrapped_argv` builds them: the mount
/// view, the two capabilities only when `bubblewrap-exec` gets binds, then
/// this korrid's `bubblewrap-exec`. No other bubblewrap option passes.
fn korri_shape(rest: &[OsString], korrid: &OsStr) -> Result<(), String> {
    let refused = || format!("{ENTER} passes only Korri's own bubblewrap options");
    let view = mount_view();
    let caps = bind_capabilities();
    let is = |arguments: &[OsString], expected: &[String]| {
        arguments.len() == expected.len()
            && arguments
                .iter()
                .zip(expected)
                .all(|(a, b)| a.as_bytes() == b.as_bytes())
    };
    if rest.len() < view.len() || !is(&rest[..view.len()], &view) {
        return Err(refused());
    }
    let rest = &rest[view.len()..];
    let (with_caps, rest) = if rest.len() >= caps.len() && is(&rest[..caps.len()], &caps) {
        (true, &rest[caps.len()..])
    } else {
        (false, rest)
    };
    let [separator, program, exec, tail @ ..] = rest else {
        return Err(refused());
    };
    if separator != OsStr::new("--") || program.as_os_str() != korrid || exec != OsStr::new(EXEC) {
        return Err(refused());
    }
    let binds = tail
        .first()
        .is_some_and(|flag| flag == OsStr::new(super::binds::SAVE_ROOT));
    if binds != with_caps {
        return Err(refused());
    }
    Ok(())
}

fn supervise(arguments: &[OsString]) -> Result<i32, String> {
    let Some((bwrap, rest)) = arguments.split_first() else {
        return Err(format!("usage: korrid {ENTER} BWRAP ARGS..."));
    };
    let expected = program()?;
    if bwrap.as_bytes() != expected.as_bytes() {
        return Err(format!("{ENTER} starts only {expected}"));
    }
    let korrid = std::env::current_exe().map_err(|error| cannot_start(&error.to_string()))?;
    korri_shape(rest, korrid.as_os_str())?;
    // Block before anything starts, so no stop is lost or kills this process.
    // korrid's main blocked SIGTERM already; this keeps the step whole.
    block(&[libc::SIGTERM, libc::SIGCHLD]).map_err(|e| cannot_start(&e.to_string()))?;
    // An inherited SIGCHLD=SIG_IGN makes the kernel reap bubblewrap itself:
    // no SIGCHLD comes and waitpid has no status to give. A default SIGCHLD
    // also reaches bubblewrap, whose own wait needs it.
    if unsafe { libc::signal(libc::SIGCHLD, libc::SIG_DFL) } == libc::SIG_ERR {
        return Err(cannot_start(&std::io::Error::last_os_error().to_string()));
    }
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
        // bubblewrap and bubblewrap-exec start with no environment of the
        // launch: bubblewrap-exec may hold capabilities in the namespace, and
        // a dynamic loader variable (LD_PRELOAD) would run code there. The
        // program gets the launch's environment at its own exec.
        command
            .args(rest)
            .stderr(Stdio::from(capture_write))
            .env_clear()
            .env(
                CHANNEL_ENV,
                format!("{},{}", theirs.as_raw_fd(), stderr.as_raw_fd()),
            );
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
    let mut watch = Watch {
        environment: environment_block(),
        ..Watch::default()
    };
    if let Err(error) = watch.run(bwrap_pid, ours, capture, &signals) {
        // This process stays bubblewrap's parent until bubblewrap ends. The
        // channel is closed now, so a program that has not started ends
        // before exec; one that has runs until it ends.
        if watch.status.is_none() {
            reap(bwrap_pid);
        }
        return Err(error);
    }
    watch.outcome()
}

/// Wait for bubblewrap after an error, without a time limit. Orphans that
/// end meanwhile are reaped too: a host.toml game's `bubblewrap-enter` is
/// its PID namespace's init.
fn reap(bwrap: libc::pid_t) {
    loop {
        let pid = unsafe { libc::waitpid(-1, std::ptr::null_mut(), 0) };
        if pid == bwrap {
            return;
        }
        if pid < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            // ECHILD: bubblewrap has ended already.
            return;
        }
    }
}

impl Watch {
    /// Watch bubblewrap until it exits. The channel and the capture close
    /// when this returns, also on an error.
    fn run(
        &mut self,
        bwrap_pid: libc::pid_t,
        mut ours: UnixStream,
        capture: OwnedFd,
        signals: &OwnedFd,
    ) -> Result<(), String> {
        set_nonblocking(ours.as_raw_fd()).map_err(|e| e.to_string())?;
        set_nonblocking(capture.as_raw_fd()).map_err(|e| e.to_string())?;
        let mut channel_open = true;
        let mut capture_open = true;
        while self.status.is_none() {
            let mut fds = vec![pollin(signals.as_raw_fd())];
            if channel_open {
                fds.push(pollin(ours.as_raw_fd()));
            }
            if capture_open {
                fds.push(pollin(capture.as_raw_fd()));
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
            self.signals(signals.as_raw_fd(), bwrap_pid)?;
            if capture_open {
                capture_open = self.capture(capture.as_raw_fd())?;
            }
            if channel_open {
                channel_open = self.channel(&mut ours, signals.as_raw_fd(), bwrap_pid)?;
            }
        }
        // bubblewrap has exited; take what it wrote last.
        if capture_open {
            self.capture(capture.as_raw_fd())?;
        }
        if channel_open {
            self.channel(&mut ours, signals.as_raw_fd(), bwrap_pid)?;
        }
        Ok(())
    }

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
            if pid == 0 {
                break;
            }
            if pid < 0 {
                let error = std::io::Error::last_os_error();
                match error.raw_os_error() {
                    Some(libc::EINTR) => continue,
                    // No child is left. bubblewrap was reaped here, unless
                    // something reaped it behind this process's back.
                    Some(libc::ECHILD) if self.status.is_some() => break,
                    Some(libc::ECHILD) => {
                        return Err("bubblewrap ended, and its exit status is lost".into())
                    }
                    _ => return Err(format!("waiting for bubblewrap failed: {error}")),
                }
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
                // A program process that is gone already needs no answer.
                if self.stop {
                    let _ = stream.write_all(b"stop\n");
                } else {
                    let mut answer = b"start\n".to_vec();
                    answer.extend_from_slice(&self.environment);
                    // The environment can exceed the socket's buffer.
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.write_all(&answer);
                    let _ = stream.set_nonblocking(true);
                }
            } else if let Some(failure) = line.strip_prefix("failed ") {
                self.exec_failure = Some(failure.to_owned());
            }
        }
        Ok(open)
    }

    fn outcome(self) -> Result<i32, String> {
        // bubblewrap-exec's own reason: a bind it could not make, or a
        // program that could not start.
        if let Some(failure) = self.exec_failure {
            return Err(failure);
        }
        let status = self.status.unwrap_or(1);
        if !self.asked {
            let reason = reason_text(&self.reason);
            return Err(cannot_start(&if self.reason.is_empty() {
                format!("it exited with status {status} without a reason")
            } else {
                reason
            }));
        }
        Ok(status)
    }
}

fn utf8(path: &OsStr) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "a bind's paths must be UTF-8".to_owned())
}

/// Open and check the binds, bind them from those open folders, then drop
/// every capability, also from the bounding set, and check that none is
/// left. With no binds only the drop and the check run.
fn bind_and_drop(
    save_root: Option<&OsStr>,
    binds: &[(bool, &OsStr, &OsStr)],
) -> Result<(), String> {
    if !binds.is_empty() {
        let save_root = utf8(save_root.ok_or("binds need --save-root")?)?;
        let requests = binds
            .iter()
            .map(|(read_only, source, target)| {
                Ok(super::binds::Request {
                    source: utf8(source)?,
                    target: utf8(target)?,
                    read_only: *read_only,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let opened = super::binds::open_all(save_root, &requests)?;
        super::binds::bind_all(&opened)?;
    }
    drop_capabilities()?;
    no_capability_left()
}

/// After the drop, the process holds no capability in any set.
fn no_capability_left() -> Result<(), String> {
    let status = std::fs::read_to_string("/proc/self/status")
        .map_err(|error| format!("cannot check the capabilities: {error}"))?;
    for line in status.lines() {
        if let Some((name, value)) = line.split_once(':') {
            if matches!(name, "CapInh" | "CapPrm" | "CapEff" | "CapBnd" | "CapAmb")
                && value.trim().trim_start_matches('0') != ""
            {
                return Err(format!("a capability is left after the drop: {line}"));
            }
        }
    }
    Ok(())
}

fn drop_capabilities() -> Result<(), String> {
    let failed = |what: &str| format!("cannot drop {what}: {}", std::io::Error::last_os_error());
    // CAP_SETPCAP drops the others from the bounding set, so it goes last.
    let last = std::fs::read_to_string("/proc/sys/kernel/cap_last_cap")
        .ok()
        .and_then(|text| text.trim().parse::<libc::c_ulong>().ok())
        .unwrap_or(63);
    // CAP_SETPCAP, linux/capability.h.
    let setpcap: libc::c_ulong = 8;
    for capability in (0..=last).filter(|c| *c != setpcap).chain([setpcap]) {
        // Only what the set holds: dropping needs CAP_SETPCAP, which a
        // launch without binds never had, with an empty set.
        let held = unsafe { libc::prctl(libc::PR_CAPBSET_READ, capability, 0, 0, 0) } == 1;
        if held && unsafe { libc::prctl(libc::PR_CAPBSET_DROP, capability, 0, 0, 0) } != 0 {
            return Err(failed("the capability bounding set"));
        }
    }
    if unsafe {
        libc::prctl(
            libc::PR_CAP_AMBIENT,
            libc::PR_CAP_AMBIENT_CLEAR_ALL,
            0,
            0,
            0,
        )
    } != 0
    {
        return Err(failed("the ambient capabilities"));
    }
    #[repr(C)]
    struct Header {
        version: u32,
        pid: libc::c_int,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Data {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    // _LINUX_CAPABILITY_VERSION_3: two 32-bit words of each set.
    let header = Header {
        version: 0x2008_0522,
        pid: 0,
    };
    let data = [Data::default(); 2];
    if unsafe { libc::syscall(libc::SYS_capset, &header, data.as_ptr()) } != 0 {
        return Err(failed("the capabilities"));
    }
    Ok(())
}

/// `korrid bubblewrap-exec [--bind|--ro-bind SOURCE TARGET]... -- PROGRAM
/// ARGS...`, inside the namespace: make the plan's binds and drop every
/// capability, ask `bubblewrap-enter` whether to start, then start the
/// program with the default SIGTERM and an empty signal mask (std's exec
/// keeps the mask). Returns the exit status for this process only when the
/// program does not start.
pub fn exec(arguments: &[OsString]) -> i32 {
    let usage = || {
        eprintln!(
            "korrid {EXEC}: usage: korrid {EXEC} [--bind|--ro-bind SOURCE TARGET]... -- PROGRAM ARGS..."
        );
        127
    };
    let mut binds = Vec::new();
    let mut save_root = None;
    let mut arguments = arguments;
    if let [flag, root, rest @ ..] = arguments {
        if flag.to_str() == Some(super::binds::SAVE_ROOT) {
            save_root = Some(root.as_os_str());
            arguments = rest;
        }
    }
    while let [flag, source, target, rest @ ..] = arguments {
        let read_only = match flag.to_str() {
            Some(super::binds::WRITABLE) => false,
            Some(super::binds::READ_ONLY) => true,
            _ => break,
        };
        binds.push((read_only, source.as_os_str(), target.as_os_str()));
        arguments = rest;
    }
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
    if let Err(reason) = bind_and_drop(save_root, &binds) {
        // bubblewrap-enter and plugin-launch redact and publish the reason.
        let failure = if binds.is_empty() {
            format!("Korri could not drop the launch's capabilities, so Korri did not start the game: {reason}")
        } else {
            format!("Korri could not bind the runner's folders, so Korri did not start the game: {reason}")
        };
        let _ = stream.write_all(format!("failed {failure}\n").as_bytes());
        return 127;
    }
    let mut answer = String::new();
    let mut reader = std::io::BufReader::new(&stream);
    let asked = (&stream).write_all(b"ready\n").is_ok()
        && std::io::BufRead::read_line(&mut reader, &mut answer).is_ok();
    let environment = (asked && answer == "start\n")
        .then(|| read_environment(&mut reader))
        .flatten();
    let Some(environment) = environment else {
        // A stop came before the program started: end before exec, with the
        // status of a program that SIGTERM ended.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            let _ = mask(libc::SIG_UNBLOCK, &[libc::SIGTERM]);
            libc::raise(libc::SIGTERM);
        }
        return STOP_STATUS;
    };
    drop(reader);
    let mut command = Command::new(program);
    // The launch's environment, only now, after every capability is gone.
    command.args(rest).env_clear().envs(environment);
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

/// The program's environment that `bubblewrap-enter` sends after `start`
/// (`environment_block`).
fn read_environment(reader: &mut impl std::io::Read) -> Option<Vec<(OsString, OsString)>> {
    let mut length = [0u8; 8];
    reader.read_exact(&mut length).ok()?;
    let length = u64::from_le_bytes(length);
    if length > ENVIRONMENT_BYTES {
        return None;
    }
    let mut entries = vec![0u8; length as usize];
    reader.read_exact(&mut entries).ok()?;
    Some(
        entries
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .filter_map(|entry| {
                let at = entry.iter().position(|byte| *byte == b'=')?;
                Some((
                    OsStr::from_bytes(&entry[..at]).to_owned(),
                    OsStr::from_bytes(&entry[at + 1..]).to_owned(),
                ))
            })
            .filter(|(key, _)| key != CHANNEL_ENV)
            .collect(),
    )
}

/// The runner's own arguments inside a wrapped plan, for tests that check
/// what the runner asked for.
#[cfg(test)]
pub(crate) fn runner_args(plan: &PluginLaunchOutput) -> &[String] {
    match plan.args.iter().position(|arg| arg == EXEC) {
        Some(exec) => {
            let separator = plan.args[exec..]
                .iter()
                .position(|arg| arg == "--")
                .expect("a wrapped argv separates the program");
            // After the separator: the program, then its arguments.
            &plan.args[exec + separator + 2..]
        }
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
            ini_updates: vec![],
            save_locations: vec![],
            save_binds: vec![],
            runtime_binds: vec![],
            diagnostics: vec![],
            applied_settings: vec![],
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
            "/saves",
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
    fn binds_go_to_bubblewrap_exec_with_the_capabilities_it_needs_for_them() {
        let mut bound = plan("/bin/game", &["a"]);
        bound.save_locations = vec![crate::saves::types::SaveLocation {
            key: "save".into(),
            kind: crate::saves::types::SaveKind::Save,
            path: "/saves/save".into(),
        }];
        bound.save_binds = vec![super::super::binds::SaveBind {
            key: "save".into(),
            path: "/games/save".into(),
        }];
        wrap_with(&mut bound, "/saves", "/k/korrid", "/b/bwrap");
        assert_eq!(
            bound.args,
            [
                "bubblewrap-enter",
                "/b/bwrap",
                "--dev-bind",
                "/",
                "/",
                "--cap-add",
                "CAP_SYS_ADMIN",
                "--cap-add",
                "CAP_SETPCAP",
                "--",
                "/k/korrid",
                "bubblewrap-exec",
                "--save-root",
                "/saves",
                "--bind",
                "/saves/save",
                "/games/save",
                "--",
                "/bin/game",
                "a",
            ]
        );
        assert_eq!(runner_args(&bound), ["a"]);
        // Outside bubblewrap-enter nothing is bound and nothing starts.
        let arguments: Vec<OsString> = bound.args[12..].iter().map(OsString::from).collect();
        assert_eq!(exec(&arguments), 127);
    }

    #[test]
    fn enter_passes_only_korris_own_bubblewrap_options() {
        let k = OsStr::new("/k/korrid");
        let argv = |items: &[&str]| -> Vec<OsString> { items.iter().map(OsString::from).collect() };
        let plain = argv(&[
            "--dev-bind",
            "/",
            "/",
            "--",
            "/k/korrid",
            "bubblewrap-exec",
            "--",
            "/bin/game",
        ]);
        assert!(korri_shape(&plain, k).is_ok());
        let bound = argv(&[
            "--dev-bind",
            "/",
            "/",
            "--cap-add",
            "CAP_SYS_ADMIN",
            "--cap-add",
            "CAP_SETPCAP",
            "--",
            "/k/korrid",
            "bubblewrap-exec",
            "--save-root",
            "/s",
            "--bind",
            "/s/a",
            "/g",
            "--",
            "/bin/game",
        ]);
        assert!(korri_shape(&bound, k).is_ok());
        for refused in [
            // Another bubblewrap option, before or after the mount view.
            argv(&[
                "--bind",
                "/x",
                "/y",
                "--dev-bind",
                "/",
                "/",
                "--",
                "/k/korrid",
                "bubblewrap-exec",
                "--",
                "/bin/game",
            ]),
            argv(&[
                "--dev-bind",
                "/",
                "/",
                "--ro-bind",
                "/x",
                "/y",
                "--",
                "/k/korrid",
                "bubblewrap-exec",
                "--",
                "/bin/game",
            ]),
            // Capabilities without binds, or another capability.
            argv(&[
                "--dev-bind",
                "/",
                "/",
                "--cap-add",
                "CAP_SYS_ADMIN",
                "--cap-add",
                "CAP_SETPCAP",
                "--",
                "/k/korrid",
                "bubblewrap-exec",
                "--",
                "/bin/game",
            ]),
            argv(&[
                "--dev-bind",
                "/",
                "/",
                "--cap-add",
                "ALL",
                "--",
                "/k/korrid",
                "bubblewrap-exec",
                "--save-root",
                "/s",
                "--",
                "/bin/game",
            ]),
            // Binds without the capabilities, or another program inside.
            argv(&[
                "--dev-bind",
                "/",
                "/",
                "--",
                "/k/korrid",
                "bubblewrap-exec",
                "--save-root",
                "/s",
                "--",
                "/bin/game",
            ]),
            argv(&["--dev-bind", "/", "/", "--", "/bin/sh", "-c", "true"]),
            argv(&[
                "--dev-bind",
                "/",
                "/",
                "--",
                "/other/korrid",
                "bubblewrap-exec",
                "--",
                "/bin/game",
            ]),
        ] {
            assert!(korri_shape(&refused, k).is_err(), "{refused:?}");
        }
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
        let child = wrapped_argv("/k/korrid", bwrap, &[], &runner);
        let mut composed = vec!["/bin/gamescope".to_owned(), "--".into()];
        composed.extend(child.clone());
        assert!(holds(&child, &runner, &[]));
        assert!(holds(&composed, &runner, &[]));
        // Dropped, changed, or with arguments after it.
        assert!(!holds(
            &[
                "/bin/gamescope".into(),
                "--".into(),
                "/bin/game".into(),
                "a".into()
            ],
            &runner,
            &[]
        ));
        let mut appended = composed.clone();
        appended.push("extra".into());
        assert!(!holds(&appended, &runner, &[]));
        let other = wrapped_argv("/k/korrid", bwrap, &[], &["/bin/other".into(), "a".into()]);
        assert!(!holds(&other, &runner, &[]));
        let relative = wrapped_argv("korrid", bwrap, &[], &runner);
        assert!(!holds(&relative, &runner, &[]));
        // The binds are part of the wrapped game: changed or dropped binds
        // do not hold it.
        let binds = [
            "--ro-bind".to_owned(),
            "/nix/store/x".into(),
            "/lib64".into(),
        ];
        let bound = wrapped_argv("/k/korrid", bwrap, &binds, &runner);
        assert!(holds(&bound, &runner, &binds));
        assert!(!holds(&bound, &runner, &[]));
        assert!(!holds(&child, &runner, &binds));
    }
}
