//! The production `PlayerHost` (ADR 0112, ADR 0113 build details, ADR
//! 0123): the session's declared player's program, run by PID 1 as a
//! transient unit of the runtime user, as korrid's game audio unit is. korrid binds
//! the socket in its own runtime directory and PID 1 binds it into the
//! unit; the player connects to the path it gets as its first argument.
//! PipeWire runs as the runtime user, so the player reaches it natively
//! through `/run/user/<uid>`, with `state.restore-props=false` so
//! WirePlumber does not restore a volume over the media level. Each
//! session's `UnitKind` names its unit, its player and what else the unit
//! reaches.

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use futures::future::BoxFuture;
use tokio::net::UnixListener;

use super::{
    helper::run,
    player::{PlayerFailure, PlayerHost, StartedPlayer},
    turns::Registry,
};
use crate::plugin::{PlayerRecord, PluginRegistry};

const SOCKET: &str = "player.sock";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// One session's player unit.
#[derive(Clone, Copy)]
pub struct UnitKind {
    pub unit: &'static str,
    /// The unit's own runtime directory, where its end of the socket appears.
    pub runtime: &'static str,
    /// The player the session plays through.
    pub player: fn(&PluginRegistry) -> Option<&PlayerRecord>,
    /// What the unit reaches beyond its socket and PipeWire, for the
    /// runtime user's uid.
    pub reach: fn(u32) -> Vec<String>,
}

pub struct SystemdPlayer {
    kind: UnitKind,
    registry: Registry,
    systemd_run: PathBuf,
    systemctl: PathBuf,
    uid: u32,
    gid: u32,
    /// A directory only korrid can enter; PID 1 binds the socket from it.
    socket_dir: PathBuf,
}

impl SystemdPlayer {
    /// `(uid, gid)` is the runtime user's identity.
    pub fn for_current_process(
        kind: UnitKind,
        registry: Registry,
        socket_dir: PathBuf,
        (uid, gid): (u32, u32),
    ) -> Self {
        let path = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .unwrap_or_default()
        };
        Self {
            kind,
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
    fn program(&self) -> Result<(PathBuf, bool), PlayerFailure> {
        let registry = (self.registry)().ok_or_else(|| PlayerFailure("no plugins".into()))?;
        let player = (self.kind.player)(&registry)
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
        Ok((program, player.trusted))
    }

    /// `systemd-run` arguments for the player unit.
    pub(crate) fn arguments(&self, program: &Path, socket: &Path) -> Vec<String> {
        let (unit, runtime) = (self.kind.unit, self.kind.runtime);
        let inside = format!("/run/{runtime}/{SOCKET}");
        let mut arguments = vec![
            "--system".into(),
            "--no-ask-password".into(),
            "--quiet".into(),
            "--collect".into(),
            "--service-type=exec".into(),
            format!("--unit={unit}"),
            format!("--property=User={}", self.uid),
            format!("--property=Group={}", self.gid),
            format!("--property=RuntimeDirectory={runtime}"),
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
        ];
        arguments.extend((self.kind.reach)(self.uid));
        arguments.extend([
            "--property=RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6".into(),
            "--property=TimeoutStopSec=5s".into(),
            format!("--setenv=XDG_RUNTIME_DIR=/run/user/{}", self.uid),
            "--setenv=PIPEWIRE_PROPS={ state.restore-props = false }".into(),
            "--".into(),
            program.display().to_string(),
            inside,
        ]);
        arguments
    }

    fn stop_unit(systemctl: &Path, unit: &str) {
        let _ = run(
            systemctl,
            &["--system", "--no-ask-password", "stop", unit].map(str::to_owned),
        );
    }
}

impl PlayerHost for SystemdPlayer {
    fn start(&self) -> BoxFuture<'static, Result<StartedPlayer, PlayerFailure>> {
        let program = self.program();
        let socket = self.socket_dir.join(SOCKET);
        let arguments = program.map(|(program, id)| (self.arguments(&program, &socket), id));
        let (systemd_run, systemctl, dir, unit) = (
            self.systemd_run.clone(),
            self.systemctl.clone(),
            self.socket_dir.clone(),
            self.kind.unit,
        );
        Box::pin(async move {
            let (arguments, trusted) = arguments?;
            std::fs::create_dir_all(&dir).map_err(|e| PlayerFailure(e.to_string()))?;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| PlayerFailure(e.to_string()))?;
            let _ = std::fs::remove_file(&socket);
            let listener = UnixListener::bind(&socket).map_err(|e| PlayerFailure(e.to_string()))?;
            // Only the player's unit reaches it, through PID 1's bind.
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666))
                .map_err(|e| PlayerFailure(e.to_string()))?;
            let started = tokio::task::spawn_blocking(move || {
                SystemdPlayer::stop_unit(&systemctl, unit);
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
                Ok(Ok((stream, _))) => Ok(StartedPlayer { stream, trusted }),
                Ok(Err(error)) => Err(PlayerFailure(error.to_string())),
                Err(_) => Err(PlayerFailure("the player did not connect".into())),
            }
        })
    }

    fn stop(&self) -> BoxFuture<'static, ()> {
        let (systemctl, unit) = (self.systemctl.clone(), self.kind.unit);
        Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || SystemdPlayer::stop_unit(&systemctl, unit))
                .await;
        })
    }

    fn unit(&self) -> String {
        self.kind.unit.into()
    }
}

#[cfg(test)]
impl SystemdPlayer {
    /// A unit of `kind` for the runtime user 1000:100, its socket in
    /// `/run/korrid/<session>` (tests).
    pub(crate) fn for_test(kind: UnitKind, socket_dir: &str) -> Self {
        Self {
            kind,
            registry: std::sync::Arc::new(|| None),
            systemd_run: "/bin/systemd-run".into(),
            systemctl: "/bin/systemctl".into(),
            uid: 1000,
            gid: 100,
            socket_dir: socket_dir.into(),
        }
    }

    pub(crate) fn program_for_test(&self) -> Result<(PathBuf, bool), PlayerFailure> {
        self.program()
    }
}
