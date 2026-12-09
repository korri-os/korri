//! The production `PlayerHost` (ADR 0112, ADR 0113 build details): the
//! first enabled `players` record's program, run by PID 1 as a transient
//! unit of the runtime user, as korrid's game audio unit is. korrid binds
//! the socket in its own runtime directory and PID 1 binds it into the
//! unit; the player connects to the path it gets as its first argument.
//! PipeWire runs as the runtime user, so the player reaches it natively
//! through `/run/user/<uid>`, with `state.restore-props=false` so
//! WirePlumber does not restore a volume over the media level.

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use futures::future::BoxFuture;
use tokio::net::UnixListener;

use super::{
    player::{PlayerFailure, PlayerHost, StartedPlayer},
    plugin_source::Registry,
};

pub const UNIT: &str = "korri-listening-player.service";
/// The unit's own runtime directory, where its end of the socket appears.
const RUNTIME: &str = "korri-listening-player";
const SOCKET: &str = "player.sock";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);

pub struct SystemdPlayer {
    registry: Registry,
    systemd_run: PathBuf,
    systemctl: PathBuf,
    uid: u32,
    gid: u32,
    /// A directory only korrid can enter; PID 1 binds the socket from it.
    socket_dir: PathBuf,
}

impl SystemdPlayer {
    pub fn for_current_process(registry: Registry, socket_dir: PathBuf) -> Self {
        let (uid, gid) = crate::host::configured_runtime_identity();
        let path = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .unwrap_or_default()
        };
        Self {
            registry,
            systemd_run: path("KORRID_SYSTEMD_RUN"),
            systemctl: path("KORRID_SYSTEMCTL"),
            uid,
            gid,
            socket_dir,
        }
    }

    /// The declared player's program: an absolute store path of its own
    /// package's files.
    fn program(&self) -> Result<(PathBuf, String), PlayerFailure> {
        let registry = (self.registry)().ok_or_else(|| PlayerFailure("no plugins".into()))?;
        let player = registry
            .listening_player()
            .ok_or_else(|| PlayerFailure("no enabled plugin declares a player".into()))?;
        let program = registry
            .installed_file(&player.id, &player.program)
            .map_err(|error| PlayerFailure(error.to_string()))?;
        if !program.is_absolute()
            || program
                .to_str()
                .is_none_or(|p| p.contains(char::is_whitespace))
        {
            return Err(PlayerFailure(format!(
                "invalid player program {}",
                program.display()
            )));
        }
        Ok((program, player.id.clone()))
    }

    /// `systemd-run` arguments for the player unit.
    pub(super) fn arguments(&self, program: &Path, socket: &Path) -> Vec<String> {
        let inside = format!("/run/{RUNTIME}/{SOCKET}");
        vec![
            "--system".into(),
            "--no-ask-password".into(),
            "--quiet".into(),
            "--collect".into(),
            "--service-type=exec".into(),
            format!("--unit={UNIT}"),
            format!("--property=User={}", self.uid),
            format!("--property=Group={}", self.gid),
            format!("--property=RuntimeDirectory={RUNTIME}"),
            "--property=RuntimeDirectoryMode=0700".into(),
            format!("--property=BindReadOnlyPaths={}:{inside}", socket.display()),
            "--property=NoNewPrivileges=yes".into(),
            "--property=ProtectSystem=strict".into(),
            // ProtectHome=yes hides /run/user, PipeWire's home: the player
            // sees an empty /run/user with only its user's PipeWire socket
            // in it (the Thor, 2026-12-09: "PipeWire: Creation failed").
            "--property=ProtectHome=tmpfs".into(),
            format!("--property=BindPaths=/run/user/{}/pipewire-0", self.uid),
            "--property=PrivateTmp=yes".into(),
            "--property=PrivateDevices=yes".into(),
            "--property=RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6".into(),
            "--property=TimeoutStopSec=5s".into(),
            format!("--setenv=XDG_RUNTIME_DIR=/run/user/{}", self.uid),
            "--setenv=PIPEWIRE_PROPS={ state.restore-props = false }".into(),
            "--".into(),
            program.display().to_string(),
            inside,
        ]
    }

    fn stop_unit(systemctl: &Path) {
        let _ = run(
            systemctl,
            &["--system", "--no-ask-password", "stop", UNIT].map(str::to_owned),
        );
    }
}

/// Run a helper with no input, within `HELPER_TIMEOUT`.
pub(super) fn run(program: &Path, arguments: &[String]) -> Result<Vec<u8>, String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    // Drain both pipes while waiting: pw-dump writes far more than a pipe
    // holds, and a full pipe would stop it until the timeout (the Thor,
    // 2026-12-09: 217 KB).
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let stdout = stdout.join().unwrap_or_default();
            let stderr = stderr.join().unwrap_or_default();
            return if status.success() {
                Ok(stdout)
            } else {
                Err(format!(
                    "{} failed with {status}: {}",
                    program.display(),
                    String::from_utf8_lossy(&stderr).trim()
                ))
            };
        }
        if started.elapsed() > HELPER_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{} timed out", program.display()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl PlayerHost for SystemdPlayer {
    fn start(&self) -> BoxFuture<'static, Result<StartedPlayer, PlayerFailure>> {
        let program = self.program();
        let socket = self.socket_dir.join(SOCKET);
        let arguments = program.map(|(program, id)| (self.arguments(&program, &socket), id));
        let (systemd_run, systemctl, dir) = (
            self.systemd_run.clone(),
            self.systemctl.clone(),
            self.socket_dir.clone(),
        );
        Box::pin(async move {
            let (arguments, player_id) = arguments?;
            std::fs::create_dir_all(&dir).map_err(|e| PlayerFailure(e.to_string()))?;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| PlayerFailure(e.to_string()))?;
            let _ = std::fs::remove_file(&socket);
            let listener = UnixListener::bind(&socket).map_err(|e| PlayerFailure(e.to_string()))?;
            // Only the player's unit reaches it, through PID 1's bind.
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666))
                .map_err(|e| PlayerFailure(e.to_string()))?;
            let started = tokio::task::spawn_blocking(move || {
                SystemdPlayer::stop_unit(&systemctl);
                run(&systemd_run, &arguments)
            })
            .await
            .map_err(|e| PlayerFailure(e.to_string()))?;
            if let Err(error) = started {
                let _ = std::fs::remove_file(&socket);
                return Err(PlayerFailure(error));
            }
            let accepted = tokio::time::timeout(CONNECT_TIMEOUT, listener.accept()).await;
            // One connection per player: nobody else may connect.
            drop(listener);
            let _ = std::fs::remove_file(&socket);
            match accepted {
                Ok(Ok((stream, _))) => Ok(StartedPlayer { stream, player_id }),
                Ok(Err(error)) => Err(PlayerFailure(error.to_string())),
                Err(_) => Err(PlayerFailure("the player did not connect".into())),
            }
        })
    }

    fn stop(&self) -> BoxFuture<'static, ()> {
        let systemctl = self.systemctl.clone();
        Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || SystemdPlayer::stop_unit(&systemctl)).await;
        })
    }

    fn unit(&self) -> String {
        UNIT.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_unit_runs_as_the_runtime_user_with_its_socket_and_restore_off() {
        let player = SystemdPlayer {
            registry: std::sync::Arc::new(|| None),
            systemd_run: "/bin/systemd-run".into(),
            systemctl: "/bin/systemctl".into(),
            uid: 1000,
            gid: 100,
            socket_dir: "/run/korrid/listening".into(),
        };
        let arguments = player.arguments(
            Path::new("/nix/store/abc-player/bin/korri-player"),
            Path::new("/run/korrid/listening/player.sock"),
        );
        for expected in [
            "--system",
            "--unit=korri-listening-player.service",
            "--property=User=1000",
            "--property=Group=100",
            "--property=BindReadOnlyPaths=/run/korrid/listening/player.sock:/run/korri-listening-player/player.sock",
            "--setenv=XDG_RUNTIME_DIR=/run/user/1000",
            "--setenv=PIPEWIRE_PROPS={ state.restore-props = false }",
            "--property=ProtectHome=tmpfs",
            "--property=BindPaths=/run/user/1000/pipewire-0",
        ] {
            assert!(arguments.iter().any(|a| a == expected), "{expected}: {arguments:?}");
        }
        assert_eq!(
            &arguments[arguments.len() - 2..],
            [
                "/nix/store/abc-player/bin/korri-player",
                "/run/korri-listening-player/player.sock"
            ]
        );
        assert!(player.program().is_err(), "no registry, no player");
    }

    #[test]
    fn a_helper_that_writes_more_than_a_pipe_holds_finishes() {
        let output = run(
            Path::new("sh"),
            &["-c".to_owned(), "head -c 300000 /dev/zero".to_owned()],
        )
        .unwrap();
        assert_eq!(output.len(), 300_000);
    }
}
