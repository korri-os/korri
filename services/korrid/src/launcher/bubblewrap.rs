//! ADR 0015: every Linux launch runs under bubblewrap, as a mount view.
//!
//! This slice shows the program the host as it is. The runner's plan is
//! wrapped before any launch modifier composes it, so Gamescope stays outside
//! bubblewrap: Gamescope, then bubblewrap, then the program.
//!
//! The wrapped runner argv is
//!
//! ```text
//! korrid bubblewrap-enter BWRAP --dev-bind / / -- korrid bubblewrap-exec -- PROGRAM ARGS...
//! ```
//!
//! bubblewrap keeps a parent process that waits for the program and exits
//! with its status. That parent dies at once on SIGTERM, while the program may
//! still be writing its save (a stop gives every process in the unit SIGTERM).
//! Its death would end korrid's wait, or a modifier's wait, early. So
//! `bubblewrap-enter` starts bubblewrap with SIGTERM ignored, and
//! `bubblewrap-exec` gives the program the default SIGTERM again before it
//! starts. The program then sees the same signals as an unwrapped program.
use super::plugin_launch::PluginLaunchOutput;
use std::{
    ffi::{OsStr, OsString},
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
};

/// The bubblewrap program in korrid's own Nix closure. The Nix package and the
/// development shell set it at build time; a build without it refuses every
/// wrapped launch.
const PROGRAM: Option<&str> = option_env!("KORRID_BWRAP");

/// korrid's subcommand that starts bubblewrap with SIGTERM ignored.
pub const ENTER: &str = "bubblewrap-enter";
/// korrid's subcommand, inside the namespace, that starts the program.
pub const EXEC: &str = "bubblewrap-exec";

/// Whether this launch runs under bubblewrap. This is the one place that
/// decides it. `setting` is the person's resolved launch setting, when a
/// place sets one. Without one, every runner is wrapped except the Steam
/// runners: Steam starts its own bubblewrap (pressure-vessel) for each game,
/// and Steam saves are left to Steam Cloud (ADR 0015).
pub fn wraps(runner_id: &str, setting: Option<bool>) -> bool {
    setting.unwrap_or_else(|| !is_steam_runner(runner_id))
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

/// Wrap the runner's plan. `korrid` is the korrid program that runs the
/// launch, which is also the program that starts the game unit.
pub fn wrap(plan: &mut PluginLaunchOutput, korrid: &str) -> Result<(), String> {
    wrap_with(plan, korrid, program()?);
    Ok(())
}

pub(crate) fn wrap_with(plan: &mut PluginLaunchOutput, korrid: &str, bwrap: &str) {
    let program = std::mem::replace(&mut plan.command, korrid.to_owned());
    let mut args = vec![ENTER.to_owned(), bwrap.to_owned()];
    args.extend(mount_view());
    args.extend([
        "--".into(),
        korrid.into(),
        EXEC.into(),
        "--".into(),
        program,
    ]);
    args.append(&mut plan.args);
    plan.args = args;
}

/// Start bubblewrap once with this launch's mount view, before any declared
/// effect and before any modifier starts. When it cannot build the
/// namespace, the launch is refused with bubblewrap's own reason. Korri never
/// starts the game without it.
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
    let reason = String::from_utf8_lossy(&output.stderr);
    let reason = reason.trim();
    Err(cannot_start(if reason.is_empty() {
        "it exited without a reason"
    } else {
        reason
    }))
}

fn cannot_start(reason: &str) -> String {
    format!(
        "bubblewrap cannot start, so Korri did not start the game: {}",
        super::redaction::status_text(reason, 600)
    )
}

/// `korrid bubblewrap-enter BWRAP ARGS...`: start the compiled bubblewrap,
/// and only it, with SIGTERM ignored. Returns only on failure.
pub fn enter(arguments: &[OsString]) -> String {
    let Some((bwrap, rest)) = arguments.split_first() else {
        return format!("usage: korrid {ENTER} BWRAP ARGS...");
    };
    let expected = match program() {
        Ok(program) => program,
        Err(error) => return error,
    };
    if bwrap.as_bytes() != expected.as_bytes() {
        return format!("{ENTER} starts only {expected}");
    }
    let mut command = Command::new(bwrap);
    command.args(rest);
    // SIG_IGN survives exec into bubblewrap and its child. bubblewrap-exec
    // restores the default before the program starts.
    unsafe {
        command.pre_exec(|| set_sigterm(libc::SIG_IGN));
    }
    format!("cannot start bubblewrap: {}", command.exec())
}

/// `korrid bubblewrap-exec -- PROGRAM ARGS...`: start the program with the
/// default SIGTERM. Returns only on failure.
pub fn exec(arguments: &[OsString]) -> String {
    let [separator, program, rest @ ..] = arguments else {
        return format!("usage: korrid {EXEC} -- PROGRAM ARGS...");
    };
    if separator != OsStr::new("--") {
        return format!("usage: korrid {EXEC} -- PROGRAM ARGS...");
    }
    let mut command = Command::new(program);
    command.args(rest);
    unsafe {
        command.pre_exec(|| set_sigterm(libc::SIG_DFL));
    }
    format!(
        "cannot start {}: {}",
        Path::new(program).display(),
        command.exec()
    )
}

fn set_sigterm(action: libc::sighandler_t) -> std::io::Result<()> {
    if unsafe { libc::signal(libc::SIGTERM, action) } == libc::SIG_ERR {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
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
    fn every_runner_is_wrapped_except_steam_and_the_setting_decides_first() {
        assert!(wraps("@korri:mgba/mgba", None));
        assert!(wraps("@korri:retroarch/retroarch", None));
        assert!(!wraps("@korri:steam/engine", None));
        assert!(!wraps("@korri:steam/steam", None));
        assert!(wraps("@korri:steam/engine", Some(true)));
        assert!(!wraps("@korri:mgba/mgba", Some(false)));
        // A runner named steam in another plugin is not a Steam runner.
        assert!(wraps("@korri:proton/steam", None));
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
        let refused = enter(&["/bin/sh".into(), "-c".into(), "true".into()]);
        assert!(
            refused.contains("starts only") || refused.starts_with("bubblewrap is not available"),
            "{refused}"
        );
        assert!(enter(&[]).starts_with("usage:"));
        assert!(exec(&["/bin/true".into()]).starts_with("usage:"));
    }
}
