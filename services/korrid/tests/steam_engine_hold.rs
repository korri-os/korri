//! ADR 0101 through the shipped `korrid plugin-launch`, as the init of the
//! game's PID namespace: a Steam engine launch makes its native writes at
//! the engine host's launch hold, after Steam's download, and restores its
//! one-launch values before it ends, so before korrid releases the upload.
//! The engine host is this test's thread on the launch channel; the game is
//! a shell script that speaks the session program's lines.
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SCALE: &str = "[video]\nscale = 1\n";

/// The session program's part: `launched`, the game once the launch sync
/// has ended (it reads the config the way a game does), then `exited`.
const GAME: &str = r#"ch="$KORRI_STEAM_ENGINE_CHANNEL"
printf 'launched 70\n' > "$ch/commands"
i=0
until grep -q '"kind":"launch","result"' "$ch/events.jsonl"; do
  i=$((i + 1)); [ "$i" -lt 400 ] || exit 90
  sleep 0.05
done
cat "$KORRI_TEST_CONFIG" > "$ch/game-saw"
printf 'exited 70\n' > "$ch/commands"
"#;

/// What the engine host saw: each line it got, with the config file's
/// content at that moment.
type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// The engine host's side of the channel, as the plugins' host speaks it in
/// session mode with Steam Cloud on (`cloud`) or off.
fn host(channel: &Path, config: PathBuf, cloud: bool) -> Seen {
    let fifo =
        std::ffi::CString::new(channel.join("commands").as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    fs::write(channel.join("events.jsonl"), b"").unwrap();
    // Read and write, so the FIFO always has a reader and never ends.
    let commands = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(channel.join("commands"))
        .unwrap();
    let events = channel.join("events.jsonl");
    let seen: Seen = Arc::default();
    let record = Arc::clone(&seen);
    std::thread::spawn(move || {
        let emit = |line: &str| {
            let mut file = fs::OpenOptions::new().append(true).open(&events).unwrap();
            writeln!(file, "{line}").unwrap();
        };
        let mut exit_held = false;
        for line in BufReader::new(commands).lines() {
            let line = line.unwrap();
            let config = fs::read_to_string(&config).unwrap_or_default();
            record.lock().unwrap().push((line.clone(), config));
            match line.as_str() {
                "launched 70" => {
                    emit(r#"{"event":"sync_started","appid":70,"kind":"launch"}"#);
                    emit(r#"{"event":"sync_held","appid":70,"kind":"launch"}"#);
                }
                "release 70" if exit_held => {
                    emit(r#"{"event":"sync_released","appid":70,"kind":"exit"}"#);
                    emit(
                        r#"{"event":"sync_finished","appid":70,"kind":"exit","result":"synchronized"}"#,
                    );
                }
                "release 70" => {
                    emit(r#"{"event":"sync_released","appid":70,"kind":"launch"}"#);
                    emit(
                        r#"{"event":"sync_finished","appid":70,"kind":"launch","result":"downloaded"}"#,
                    );
                }
                "exited 70" => {
                    emit(r#"{"event":"command","command":"exited","appid":70,"queued":false}"#);
                    if cloud {
                        exit_held = true;
                        emit(r#"{"event":"sync_held","appid":70,"kind":"exit"}"#);
                    } else {
                        emit(
                            r#"{"event":"sync_finished","appid":70,"kind":"exit","result":"cloud_disabled"}"#,
                        );
                    }
                }
                _ => {}
            }
        }
    });
    seen
}

/// `korrid plugin-launch` with a prepared Steam engine handoff: the runner
/// keeps `scale = 2`, this launch alone sets `scale = 4`.
fn plugin_launch(root: &Path, channel: &Path, config: &Path) -> Command {
    launch_with(
        root,
        channel,
        config,
        Native::Toml,
        "[video]\nscale = 2\n",
        "[video]\nscale = 4\n",
    )
}

/// Which native format the handoff's writes use.
enum Native {
    Toml,
    Ini,
}

/// The same handoff with `persistent` as the plan's direct write and
/// `effective` as this launch's value, in TOML or INI.
fn launch_with(
    root: &Path,
    channel: &Path,
    config: &Path,
    native: Native,
    persistent: &str,
    effective: &str,
) -> Command {
    let account = root.join("account");
    let (persistent, effective) = (
        serde_json::json!({"path": config, "content": persistent}),
        serde_json::json!({"path": config, "content": effective}),
    );
    let (temporary_key, plan_key) = match native {
        Native::Toml => ("temporaryToml", "tomlUpdates"),
        Native::Ini => ("temporaryIni", "iniUpdates"),
    };
    let input = serde_json::json!({
        "runnerId": "@korri:steam/engine", "program": "/bin/sh",
        "accountRoot": account, "saveRoot": root.join("saves"),
        "cacheRoot": root.join("cache"), "files": {}, "artifacts": {},
    });
    let composition = serde_json::json!({
        "modifiers": [],
        "steamEngine": {
            "hostProgram": root.join("korri-steam-host"),
            "engine": root.join("steamclient.so"),
            "accountRoot": account,
        },
    });
    let argv = ["/bin/sh", "-c", GAME];
    let mut prepared = serde_json::json!({
        "plan": {"command": argv[0], "args": &argv[1..]},
        "runnerArgv": argv,
        "bubblewrap": false,
    });
    prepared[temporary_key] =
        serde_json::json!([{"persistent": persistent, "effective": effective}]);
    prepared["plan"][plan_key] = serde_json::json!([persistent]);
    // The game unit's PID namespace (PrivatePIDs=yes), plugin-launch its
    // init. It dies with this test.
    let Some(bwrap) = option_env!("KORRID_BWRAP") else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let mut command = Command::new(bwrap);
    command
        .args([
            "--unshare-pid",
            "--as-pid-1",
            "--die-with-parent",
            "--dev-bind",
            "/",
            "/",
            "--proc",
            "/proc",
            "--",
        ])
        .arg(env!("CARGO_BIN_EXE_korrid"))
        .arg("plugin-launch")
        .arg(root.join("plugin.ts"))
        .arg(input.to_string())
        .arg(composition.to_string())
        .arg(prepared.to_string())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("KORRI_STEAM_ENGINE_CHANNEL", channel)
        .env("KORRI_TEST_CONFIG", config)
        .stdin(Stdio::null());
    command
}

/// Run it, bounded: a launch that hangs fails the test instead.
fn run(mut command: Command) -> (Option<i32>, String) {
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("plugin-launch did not end");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn setup(config_text: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let channel = root.path().join("channel");
    fs::create_dir(&channel).unwrap();
    let account = root.path().join("account");
    fs::create_dir(&account).unwrap();
    let config = account.join("Config.toml");
    fs::write(&config, config_text).unwrap();
    (root, channel, config)
}

/// ADR 0101: download → korrid writes → the game runs → korrid restores →
/// upload. korrid releases the upload only after the game unit (this
/// plugin-launch) has ended.
#[test]
fn an_engine_launch_writes_at_the_hold_and_restores_before_the_upload() {
    let (root, channel, config) = setup(SCALE);
    let seen = host(&channel, config.clone(), true);
    let (status, stderr) = run(plugin_launch(root.path(), &channel, &config));
    assert_eq!(status, Some(0), "{stderr}");
    // The game unit is gone: korrid's Sessions::finish releases the upload.
    let mut fifo = fs::OpenOptions::new()
        .write(true)
        .open(channel.join("commands"))
        .unwrap();
    writeln!(fifo, "release 70").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen.lock().unwrap().len() < 4 {
        assert!(Instant::now() < deadline, "{:?}", seen.lock().unwrap());
        std::thread::sleep(Duration::from_millis(20));
    }
    let seen = seen.lock().unwrap().clone();
    let lines: Vec<&str> = seen.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(
        lines,
        ["launched 70", "release 70", "exited 70", "release 70"]
    );
    // Steam's download found the file as it was: no Korri value yet.
    assert_eq!(seen[0].1, SCALE);
    // Released only once the launch's values were written.
    assert_eq!(seen[1].1, "[video]\nscale = 4\n");
    assert_eq!(
        fs::read_to_string(channel.join("game-saw")).unwrap(),
        "[video]\nscale = 4\n",
        "the game ran with this launch's value"
    );
    // The upload finds the one-launch value restored; the runner's own
    // value stays, as a direct write does.
    assert_eq!(seen[3].1, "[video]\nscale = 2\n");
    assert_eq!(fs::read_to_string(&config).unwrap(), "[video]\nscale = 2\n");
}

/// A game with no Steam Cloud: the host holds at once at `launched`, so the
/// writes still come before the game, with no wait, and the exit asks for
/// nothing.
#[test]
fn an_engine_launch_without_steam_cloud_writes_at_once_and_ends_as_before() {
    let (root, channel, config) = setup(SCALE);
    let seen = host(&channel, config.clone(), false);
    let started = Instant::now();
    let (status, stderr) = run(plugin_launch(root.path(), &channel, &config));
    assert_eq!(status, Some(0), "{stderr}");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    let lines: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|(line, _)| line.clone())
        .collect();
    assert_eq!(lines, ["launched 70", "release 70", "exited 70"]);
    assert_eq!(
        fs::read_to_string(channel.join("game-saw")).unwrap(),
        "[video]\nscale = 4\n"
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), "[video]\nscale = 2\n");
}

/// Writes that fail at the hold end the launch: no release, no game, and
/// the launch fails with the reason.
#[test]
fn writes_that_fail_at_the_hold_start_no_game() {
    let broken = "[video\nscale = 1\n";
    let (root, channel, config) = setup(broken);
    let seen = host(&channel, config.clone(), true);
    let (status, stderr) = run(plugin_launch(root.path(), &channel, &config));
    assert_eq!(status, Some(1), "{stderr}");
    assert!(stderr.contains("korrid plugin-launch: "), "{stderr}");
    let lines: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|(line, _)| line.clone())
        .collect();
    assert_eq!(lines, ["launched 70"], "no release");
    assert!(!channel.join("game-saw").exists(), "no game");
    assert_eq!(fs::read_to_string(&config).unwrap(), broken);
}

/// The same order for INI updates (ADR 0102's engine adapters write them):
/// Steam's download finds the game's own file, the game runs with this
/// launch's value, and the upload finds the permanent value with every
/// other line, line ending and comment as the game left it.
#[test]
fn an_engine_launch_writes_ini_updates_at_the_hold_and_restores_them_before_the_upload() {
    let section = "[/Script/hotwheels.GameSpecificGameUserSettings]";
    let original =
        format!("; the game's\r\n{section}\r\nResolutionScale=100\r\nbUseVSync=True\r\n");
    let root = tempfile::tempdir().unwrap();
    let channel = root.path().join("channel");
    fs::create_dir(&channel).unwrap();
    let account = root.path().join("account");
    fs::create_dir(&account).unwrap();
    let config = account.join("GameUserSettings.ini");
    fs::write(&config, &original).unwrap();
    let seen = host(&channel, config.clone(), true);
    let (status, stderr) = run(launch_with(
        root.path(),
        &channel,
        &config,
        Native::Ini,
        &format!("{section}\nResolutionScale=75\n"),
        &format!("{section}\nResolutionScale=50\n"),
    ));
    assert_eq!(status, Some(0), "{stderr}");
    let mut fifo = fs::OpenOptions::new()
        .write(true)
        .open(channel.join("commands"))
        .unwrap();
    writeln!(fifo, "release 70").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen.lock().unwrap().len() < 4 {
        assert!(Instant::now() < deadline, "{:?}", seen.lock().unwrap());
        std::thread::sleep(Duration::from_millis(20));
    }
    let seen = seen.lock().unwrap().clone();
    let lines: Vec<&str> = seen.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(
        lines,
        ["launched 70", "release 70", "exited 70", "release 70"]
    );
    let with = |scale: &str| original.replace("ResolutionScale=100", scale);
    assert_eq!(seen[0].1, original, "the download saw no Korri value");
    assert_eq!(seen[1].1, with("ResolutionScale=50"));
    assert_eq!(
        fs::read_to_string(channel.join("game-saw")).unwrap(),
        with("ResolutionScale=50"),
        "the game ran with this launch's value"
    );
    assert_eq!(seen[3].1, with("ResolutionScale=75"));
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        with("ResolutionScale=75")
    );
}
