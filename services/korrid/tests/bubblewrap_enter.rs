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
const REFUSAL_ENV: &str = "KORRI_BUBBLEWRAP_REFUSAL_FILE";

/// The wrapped argv korrid builds, with extra bubblewrap arguments.
fn wrapped(bwrap: &str, extra: &[&str], program: &[&str]) -> Vec<String> {
    let mut argv = vec![KORRID, "bubblewrap-enter", bwrap, "--dev-bind", "/", "/"];
    argv.extend(extra);
    argv.extend(["--", KORRID, "bubblewrap-exec", "--"]);
    argv.extend(program);
    argv.into_iter().map(String::from).collect()
}

fn command(argv: &[String]) -> Command {
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env_remove("NOTIFY_SOCKET")
        .env_remove(REFUSAL_ENV)
        .stdin(Stdio::null());
    command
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
        .env(REFUSAL_ENV, root.path().join("refusal"))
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
    // stdin, stdout, stderr, and the folder ls reads.
    let fds: Vec<&str> = lines
        .by_ref()
        .take_while(|line| line.parse::<u32>().is_ok())
        .collect();
    assert!(fds.len() <= 4, "{report}");
    assert!(!report.contains("KORRI_BUBBLEWRAP_"), "{report}");
    assert!(!root.path().join("refusal").exists());
}

/// A bubblewrap that cannot build the namespace fails the launch with its
/// own reason, through a modifier that exits 0 whatever its child does.
#[test]
fn a_bubblewrap_that_cannot_start_fails_the_launch_behind_any_modifier() {
    let Some(bwrap) = BWRAP else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let root = tempfile::tempdir().unwrap();
    let ran = root.path().join("ran");
    let refusal = root.path().join("refusal");
    let notify = root.path().join("notify");
    let socket = UnixDatagram::bind(&notify).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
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
        .env(REFUSAL_ENV, &refusal)
        .env("NOTIFY_SOCKET", &notify)
        .output()
        .unwrap();
    assert!(output.status.success(), "the modifier hides the status");
    assert!(!ran.exists(), "the game never started");
    let reason = fs::read_to_string(&refusal).unwrap();
    assert!(
        reason.starts_with("bubblewrap cannot start, so Korri did not start the game: bwrap: ")
            && reason.contains("/korri-test-missing-source"),
        "{reason}"
    );
    let mut status = [0u8; 2048];
    let length = socket.recv(&mut status).unwrap();
    assert_eq!(
        std::str::from_utf8(&status[..length]).unwrap(),
        format!("STATUS=plugin-launch: {reason}")
    );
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
    let refusal = root.path().join("refusal");
    let status = command(&wrapped(bwrap, &[], &["/korri-test-missing/game"]))
        .env(REFUSAL_ENV, &refusal)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
    assert_eq!(
        fs::read_to_string(&refusal).unwrap(),
        "cannot start /korri-test-missing/game: No such file or directory (os error 2)"
    );
}
