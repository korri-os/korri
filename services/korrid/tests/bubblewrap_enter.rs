//! ADR 0015: the stop and failure contract of `korrid bubblewrap-enter`, run
//! with the real bubblewrap korrid was built with.
use std::{
    fs,
    os::unix::{net::UnixDatagram, process::CommandExt},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

const KORRID: &str = env!("CARGO_BIN_EXE_korrid");
const BWRAP: Option<&str> = option_env!("KORRID_BWRAP");

/// The wrapped argv korrid builds, with extra bubblewrap arguments.
fn wrapped(bwrap: &str, extra: &[&str], program: &[&str]) -> Vec<String> {
    let mut argv = vec![KORRID, "bubblewrap-enter", bwrap, "--dev-bind", "/", "/"];
    argv.extend(extra);
    argv.extend(["--", KORRID, "bubblewrap-exec", "--"]);
    argv.extend(program);
    argv.into_iter().map(String::from).collect()
}

/// The launch's environment is PATH only: every environment value is a word
/// that korrid redacts from a published reason.
fn command(argv: &[String]) -> Command {
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .stdin(Stdio::null());
    command
}

/// systemd's notification socket, which keeps the unit's STATUS=.
fn notify_socket(root: &Path) -> (std::path::PathBuf, UnixDatagram) {
    let path = root.join("notify");
    let socket = UnixDatagram::bind(&path).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    (path, socket)
}

fn status_text(socket: &UnixDatagram) -> String {
    let mut status = [0u8; 2048];
    let length = socket.recv(&mut status).unwrap();
    std::str::from_utf8(&status[..length]).unwrap().to_owned()
}

fn wait(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

fn shell() -> String {
    // The game programs here are shell scripts; the shell's coreutils come
    // from the test's PATH.
    which("sh")
}

fn which(name: &str) -> String {
    std::env::var("PATH")
        .unwrap()
        .split(':')
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{name} is on PATH"))
        .display()
        .to_string()
}

/// A stop that arrives while bubblewrap starts reaches the game or ends the
/// launch before the game starts. It is never lost. systemd sends it once to
/// every process that exists at that moment; a process group signal does the
/// same here. Before this, bubblewrap-exec inherited SIGTERM ignored and the
/// game never saw the stop (aka probe, 10 out of 10).
#[test]
fn a_stop_during_startup_is_never_lost() {
    let Some(bwrap) = BWRAP else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let sh = shell();
    let sleep = which("sleep");
    let script = format!("exec {sleep} 1000");
    let mut outcomes = std::collections::BTreeMap::<String, usize>::new();
    for attempt in 0..60u64 {
        let mut child = command(&wrapped(bwrap, &[], &[&sh, "-c", &script]))
            .process_group(0)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let group = child.id() as libc::pid_t;
        // Spread the stop over the whole startup, from before korrid blocks
        // SIGTERM to after the game started.
        std::thread::sleep(Duration::from_micros(attempt * 250));
        unsafe { libc::kill(-group, libc::SIGTERM) };
        let Some(status) = wait(&mut child, Duration::from_secs(10)) else {
            unsafe { libc::kill(-group, libc::SIGKILL) };
            let _ = child.wait();
            panic!("attempt {attempt}: the stop was lost and the game kept running");
        };
        // 143: the game ended by SIGTERM, or ended before exec with that
        // status. Signal 15: korrid itself ended before it blocked SIGTERM,
        // before it started anything.
        use std::os::unix::process::ExitStatusExt;
        assert!(
            status.code() == Some(143) || status.signal() == Some(libc::SIGTERM),
            "attempt {attempt}: {status:?}"
        );
        // Nothing of the launch is left behind.
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(
            unsafe { libc::kill(-group, 0) },
            -1,
            "attempt {attempt}: a process of the launch survived"
        );
        *outcomes.entry(format!("{status:?}")).or_default() += 1;
    }
    eprintln!("stop outcomes: {outcomes:?}");
}

/// This test process's descriptors above stderr that a child inherits.
fn inherited_descriptors() -> Vec<i32> {
    fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|fd| {
            *fd > 2 && {
                let flags = unsafe { libc::fcntl(*fd, libc::F_GETFD) };
                flags >= 0 && flags & libc::FD_CLOEXEC == 0
            }
        })
        .collect()
}

/// The game sees the signals and file descriptors of an unwrapped program,
/// and nothing of korrid's channel.
#[test]
fn the_game_starts_with_default_signals_and_no_korrid_channel() {
    let Some(bwrap) = BWRAP else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let root = tempfile::tempdir().unwrap();
    let report = root.path().join("report");
    let script = format!(
        "grep -E '^Sig(Blk|Ign):' /proc/self/status > {0}; ls /proc/self/fd >> {0}; env >> {0}; exit 7",
        report.display()
    );
    let status = command(&wrapped(bwrap, &[], &[&shell(), "-c", &script]))
        .status()
        .unwrap();
    // The game's own exit status.
    assert_eq!(status.code(), Some(7));
    let report = fs::read_to_string(report).unwrap();
    let mut lines = report.lines();
    assert_eq!(lines.next(), Some("SigBlk:\t0000000000000000"));
    let ignored =
        u64::from_str_radix(lines.next().unwrap().trim_start_matches("SigIgn:\t"), 16).unwrap();
    assert_eq!(ignored & (1 << (libc::SIGTERM - 1)), 0, "{report}");
    // stdin, stdout, stderr, and the folder ls reads. A descriptor the test
    // itself inherited without close-on-exec (a CI runner leaves some open)
    // reaches any child it starts, so it is not korrid's.
    let inherited = inherited_descriptors();
    let fds: Vec<&str> = lines
        .by_ref()
        .take_while(|line| line.parse::<u32>().is_ok())
        .filter(|fd| !inherited.contains(&fd.parse::<i32>().unwrap()))
        .collect();
    assert!(fds.len() <= 4, "{report}");
    assert!(!report.contains("KORRI_BUBBLEWRAP_"), "{report}");
}

/// A bubblewrap that cannot build the namespace fails the launch with its
/// own reason, through a modifier that exits 0 whatever its child does. The
/// published reason carries no value of the launch's environment: here
/// bubblewrap's loader prints the LD_PRELOAD path.
#[test]
fn a_bubblewrap_that_cannot_start_fails_the_launch_behind_any_modifier() {
    let Some(bwrap) = BWRAP else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let root = tempfile::tempdir().unwrap();
    let ran = root.path().join("ran");
    let (notify, socket) = notify_socket(root.path());
    let game = format!("touch {}", ran.display());
    let child = wrapped(
        bwrap,
        &[
            "--ro-bind",
            "/korri-test-missing-source",
            "/korri-test-target",
        ],
        &[&shell(), "-c", &game],
    );
    let mut modifier = vec![
        shell(),
        "-c".into(),
        "\"$@\"; exit 0".into(),
        "modifier".into(),
    ];
    modifier.extend(child);
    let output = command(&modifier)
        .env("NOTIFY_SOCKET", &notify)
        .env("LD_PRELOAD", "/korri-test-private-preload.so")
        .output()
        .unwrap();
    assert!(output.status.success(), "the modifier hides the status");
    assert!(!ran.exists(), "the game never started");
    let status = status_text(&socket);
    assert!(
        status.starts_with(
            "STATUS=plugin-launch: bubblewrap cannot start, so Korri did not start the game: "
        ) && status.contains("bwrap: Can't find source path /korri-test-missing-source"),
        "{status}"
    );
    // The loader's line is part of the reason, without the private path.
    assert!(status.contains("from LD_PRELOAD"), "{status}");
    assert!(!status.contains("korri-test-private"), "{status}");
    assert!(status.contains("[redacted]"), "{status}");
    // Without a modifier, the launch's own status is a failure too.
    let direct = command(&wrapped(
        bwrap,
        &[
            "--ro-bind",
            "/korri-test-missing-source",
            "/korri-test-target",
        ],
        &[&shell(), "-c", &game],
    ))
    .output()
    .unwrap();
    assert_eq!(direct.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&direct.stderr).contains("bubblewrap cannot start"));
}

/// A program that cannot start inside the namespace fails the launch with
/// that reason, not only with exit status 127 on stderr.
#[test]
fn a_program_that_cannot_start_inside_fails_the_launch() {
    let Some(bwrap) = BWRAP else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let root = tempfile::tempdir().unwrap();
    let (notify, socket) = notify_socket(root.path());
    let status = command(&wrapped(bwrap, &[], &["/korri-test-missing/game"]))
        .env("NOTIFY_SOCKET", &notify)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
    assert_eq!(
        status_text(&socket),
        "STATUS=plugin-launch: cannot start /korri-test-missing/game: No such file or directory (os error 2)"
    );
}

/// An inherited SIGCHLD=SIG_IGN makes the kernel reap bubblewrap by itself.
/// korrid puts the default back before it starts bubblewrap, so it still
/// sees bubblewrap end and keeps the game's status. Before, it waited
/// forever.
#[test]
fn an_inherited_ignored_sigchld_does_not_hang_the_launch() {
    let Some(bwrap) = BWRAP else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let sleep = which("sleep");
    let script = format!("{sleep} 0.2; exit 7");
    let mut launch = command(&wrapped(bwrap, &[], &[&shell(), "-c", &script]));
    unsafe {
        launch.pre_exec(|| {
            if libc::signal(libc::SIGCHLD, libc::SIG_IGN) == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = launch.process_group(0).spawn().unwrap();
    let group = child.id() as libc::pid_t;
    let Some(status) = wait(&mut child, Duration::from_secs(10)) else {
        unsafe { libc::kill(-group, libc::SIGKILL) };
        let _ = child.wait();
        panic!("bubblewrap-enter waited forever for a bubblewrap the kernel had reaped");
    };
    assert_eq!(status.code(), Some(7));
}

/// The pid of `parent`'s only child, once it is `korrid bubblewrap-enter`
/// with SIGTERM blocked.
fn blocked_enter(parent: u32) -> libc::pid_t {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let children = fs::read_to_string(format!("/proc/{parent}/task/{parent}/children"))
            .unwrap_or_default();
        if let Some(pid) = children.split_whitespace().next() {
            let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
            let blocked = status
                .lines()
                .find_map(|line| line.strip_prefix("SigBlk:\t"))
                .and_then(|mask| u64::from_str_radix(mask, 16).ok())
                .is_some_and(|mask| mask & (1 << (libc::SIGTERM - 1)) != 0);
            let enter = cmdline
                .split(|byte| *byte == 0)
                .nth(1)
                .is_some_and(|argument| argument == b"bubblewrap-enter");
            if enter && blocked {
                return pid.parse().unwrap();
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("korrid bubblewrap-enter did not start under {parent}");
}

/// A host.toml game's `bubblewrap-enter` is PID 1 of the unit's PID
/// namespace, where the kernel drops a default, unblocked SIGTERM. A stop
/// that comes before bubblewrap-exec asks is kept and ends the launch before
/// the game starts. bubblewrap holds the namespace's program until the test
/// writes to `--block-fd`, so the stop comes first every time.
#[test]
fn a_stop_before_readiness_ends_a_pid_1_launch_before_the_game_starts() {
    let Some(bwrap) = BWRAP else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let root = tempfile::tempdir().unwrap();
    let ran = root.path().join("ran");
    let mut pipe = [0; 2];
    assert_eq!(
        unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) },
        0
    );
    let [hold, release] = pipe;
    let game = format!("touch {}; exec {} 1000", ran.display(), which("sleep"));
    let hold_fd = hold.to_string();
    let launch = wrapped(bwrap, &["--block-fd", &hold_fd], &[&shell(), "-c", &game]);
    // A new PID namespace with korrid bubblewrap-enter as its PID 1, as in
    // the game unit (PrivatePIDs=yes).
    let mut namespace = vec![
        bwrap.to_owned(),
        "--unshare-pid".into(),
        "--as-pid-1".into(),
        "--dev-bind".into(),
        "/".into(),
        "/".into(),
        "--".into(),
    ];
    namespace.extend(launch);
    let mut child = command(&namespace);
    // Only this launch inherits the hold, not the launches of other tests;
    // the release stays in this process.
    unsafe {
        child.pre_exec(move || {
            if libc::fcntl(hold, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = child
        .process_group(0)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    unsafe { libc::close(hold) };
    let group = child.id() as libc::pid_t;
    let enter = blocked_enter(child.id());
    // The stop systemd sends, from outside the namespace.
    assert_eq!(unsafe { libc::kill(enter, libc::SIGTERM) }, 0);
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        child.try_wait().unwrap().is_none(),
        "the launch waits for its program"
    );
    assert_eq!(unsafe { libc::write(release, b"x".as_ptr().cast(), 1) }, 1);
    unsafe { libc::close(release) };
    let Some(status) = wait(&mut child, Duration::from_secs(10)) else {
        unsafe { libc::kill(-group, libc::SIGKILL) };
        let _ = child.wait();
        panic!("the stop was lost and the game kept running");
    };
    assert_eq!(status.code(), Some(143));
    assert!(!ran.exists(), "the game never started");
}
