//! #648 with native writes: `korrid plugin-launch`, as PID 1 of the game's
//! PID namespace, checks for a stop once before its native writes and once
//! after them, just before it starts the composed launch. A stop that comes
//! during the writes must start no game and restore the one-launch values.
//!
//! No modifier can raise that stop: a modifier runs only after the spawn,
//! after both checks. So the stop comes from inside the writes themselves:
//! an `LD_PRELOAD` shim raises SIGTERM in plugin-launch when it renames the
//! INI file into place, which is the last step of `Transaction::begin`.
//! SIGTERM is blocked in plugin-launch (#648), so it stays pending until the
//! second check.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const SHIM: &str = r#"
#define _GNU_SOURCE
#include <dlfcn.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static int target(const char *path) {
  const char *name = strrchr(path, '/');
  return name != NULL && strcmp(name + 1, "GameUserSettings.ini") == 0;
}

int rename(const char *from, const char *to) {
  int (*real)(const char *, const char *) = dlsym(RTLD_NEXT, "rename");
  int result = real(from, to);
  if (result == 0 && target(to) && getpid() == 1) kill(1, SIGTERM);
  return result;
}

int renameat(int from_dir, const char *from, int to_dir, const char *to) {
  int (*real)(int, const char *, int, const char *) = dlsym(RTLD_NEXT, "renameat");
  int result = real(from_dir, from, to_dir, to);
  if (result == 0 && target(to) && getpid() == 1) kill(1, SIGTERM);
  return result;
}

int renameat2(int from_dir, const char *from, int to_dir, const char *to, unsigned int flags) {
  int (*real)(int, const char *, int, const char *, unsigned int) = dlsym(RTLD_NEXT, "renameat2");
  int result = real(from_dir, from, to_dir, to, flags);
  if (result == 0 && target(to) && getpid() == 1) kill(1, SIGTERM);
  return result;
}
"#;

fn shim(dir: &Path) -> PathBuf {
    let source = dir.join("stop-shim.c");
    let library = dir.join("stop-shim.so");
    fs::write(&source, SHIM).unwrap();
    let status = Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&library)
        .arg(&source)
        .arg("-ldl")
        .status()
        .expect("korrid tests need a C compiler (the devshell's cc)");
    assert!(status.success());
    library
}

#[test]
fn a_stop_during_the_native_writes_starts_no_game_and_restores_them() {
    let Some(bwrap) = option_env!("KORRID_BWRAP") else {
        panic!("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
    };
    let root = tempfile::tempdir().unwrap();
    let account = root.path().join("account");
    fs::create_dir(&account).unwrap();
    let config = account.join("GameUserSettings.ini");
    let section = "[/Script/Engine.GameUserSettings]";
    let original = format!("{section}\r\nbUseVSync=True\r\nResolutionSizeX=1280\r\n");
    fs::write(&config, &original).unwrap();
    let ran = account.join("game-ran");
    let (persistent, effective) = (
        serde_json::json!({"path": config, "content": format!("{section}\nbUseVSync=True\n")}),
        serde_json::json!({"path": config, "content": format!("{section}\nbUseVSync=False\n")}),
    );
    let argv = ["/bin/sh", "-c", "touch \"$0\"", ran.to_str().unwrap()];
    let input = serde_json::json!({
        "runnerId": "@test:runner/runner", "program": "/bin/sh",
        "accountRoot": account, "saveRoot": root.path().join("saves"),
        "cacheRoot": root.path().join("cache"), "files": {}, "artifacts": {},
    });
    let prepared = serde_json::json!({
        "temporaryIni": [{"persistent": persistent, "effective": effective}],
        "plan": {"command": argv[0], "args": &argv[1..], "iniUpdates": [persistent]},
        "runnerArgv": argv,
        "bubblewrap": false,
    });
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
        .arg(root.path().join("plugin.ts"))
        .arg(input.to_string())
        .arg(serde_json::json!({"modifiers": []}).to_string())
        .arg(prepared.to_string())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("LD_PRELOAD", shim(root.path()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("plugin-launch did not end");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(143), "{stderr}");
    assert!(
        stderr.contains("a stop arrived before the game started"),
        "{stderr}"
    );
    assert!(!ran.exists(), "the game never started");
    // The one-launch value was written, then restored before the exit.
    assert_eq!(fs::read_to_string(&config).unwrap(), original);
}
