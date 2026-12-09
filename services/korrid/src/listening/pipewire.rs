//! The production `Mixer` (ADR 0112 grounding; the spike's `controller.py`
//! and `pwset.sh`): `pw-dump` and `pw-cli set-param` run as the runtime
//! user, whose PipeWire it is, in a short transient unit; korrid itself
//! cannot reach that user's socket. A stream belongs to a unit when its
//! client's `pipewire.sec.pid` is in the unit's cgroup, which korrid reads
//! from `/sys/fs/cgroup` (`level::player_nodes`).

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use futures::future::BoxFuture;
use serde_json::Value;

use super::{level, mixer::Mixer, systemd_player::run};

/// The one helper unit; its runs are serialised by `lock`.
const HELPER_UNIT: &str = "korri-listening-pipewire.service";
/// How long korrid waits for a new player's stream to appear.
const APPEAR_WITHIN: Duration = Duration::from_secs(3);
const CGROUP_ROOT: &str = "/sys/fs/cgroup";

#[derive(Clone)]
pub struct PipewireMixer {
    systemd_run: PathBuf,
    systemctl: PathBuf,
    uid: u32,
    gid: u32,
    /// The directory of `pw-dump` and `pw-cli` (`KORRID_PIPEWIRE_BIN`).
    tools: PathBuf,
    lock: Arc<std::sync::Mutex<()>>,
}

impl PipewireMixer {
    pub fn for_current_process() -> Self {
        let (uid, gid) = crate::host::configured_runtime_identity();
        let path = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .unwrap_or_default()
        };
        Self {
            systemd_run: path("KORRID_SYSTEMD_RUN"),
            systemctl: path("KORRID_SYSTEMCTL"),
            uid,
            gid,
            tools: path("KORRID_PIPEWIRE_BIN"),
            lock: Arc::default(),
        }
    }

    /// `systemd-run` arguments that run one PipeWire tool as the runtime
    /// user and hand back its output.
    pub(super) fn arguments(&self, tool: &str, arguments: &[String]) -> Vec<String> {
        let mut all = vec![
            "--system".into(),
            "--no-ask-password".into(),
            "--quiet".into(),
            "--collect".into(),
            "--wait".into(),
            "--pipe".into(),
            "--service-type=exec".into(),
            format!("--unit={HELPER_UNIT}"),
            format!("--property=User={}", self.uid),
            format!("--property=Group={}", self.gid),
            "--property=NoNewPrivileges=yes".into(),
            "--property=ProtectSystem=strict".into(),
            // ProtectHome=yes hides /run/user. The helper sees only the
            // manager socket: setting a node's volume needs write access,
            // which the plain socket does not give (the Thor, 2026-12-09).
            "--property=ProtectHome=tmpfs".into(),
            format!(
                "--property=BindPaths=/run/user/{}/pipewire-0-manager",
                self.uid
            ),
            "--property=RestrictAddressFamilies=AF_UNIX".into(),
            format!("--setenv=XDG_RUNTIME_DIR=/run/user/{}", self.uid),
            "--setenv=PIPEWIRE_REMOTE=pipewire-0-manager".into(),
            "--".into(),
            self.tools.join(tool).display().to_string(),
        ];
        all.extend(arguments.iter().cloned());
        all
    }

    fn tool(&self, tool: &str, arguments: &[String]) -> Result<Vec<u8>, String> {
        let _held = self.lock.lock().expect("pipewire helper poisoned");
        run(&self.systemd_run, &self.arguments(tool, arguments))
    }

    fn dump(&self) -> Result<Value, String> {
        let output = self.tool("pw-dump", &[])?;
        serde_json::from_slice(&output).map_err(|error| error.to_string())
    }

    /// Set `level` on every output stream of `unit` in `dump`. The number
    /// of streams set.
    fn set_in(&self, dump: &Value, unit: &str, level: f64) -> usize {
        let pids = unit_pids(&self.systemctl, unit);
        let cgroup = format!("0::/{unit}");
        let nodes = level::player_nodes(dump, unit, |pid| {
            pids.contains(&pid).then(|| cgroup.clone())
        });
        for node in &nodes {
            let volume = level::channel_volume(level);
            let channels = channel_count(dump, *node);
            let props = format!(
                "{{ channelVolumes: [ {} ] }}",
                vec![volume.to_string(); channels].join(", ")
            );
            if let Err(error) = self.tool(
                "pw-cli",
                &["set-param".into(), node.to_string(), "Props".into(), props],
            ) {
                eprintln!("korrid listening: level on node {node} not set: {error}");
            }
        }
        nodes.len()
    }

    fn set_unit_blocking(&self, unit: &str, level: f64) -> bool {
        let started = std::time::Instant::now();
        while started.elapsed() < APPEAR_WITHIN {
            match self.dump() {
                Ok(dump) if self.set_in(&dump, unit, level) > 0 => return true,
                Ok(_) => {}
                Err(error) => {
                    eprintln!("korrid listening: pw-dump failed: {error}");
                    return false;
                }
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        false
    }

    fn set_game_blocking(&self, level: f64) {
        let units = run(
            &self.systemctl,
            &[
                "--system",
                "--no-ask-password",
                "list-units",
                "--plain",
                "--no-legend",
                "--type=service",
                "--state=active",
                "korri-game-*",
            ]
            .map(str::to_owned),
        )
        .map(|output| game_units(&String::from_utf8_lossy(&output)))
        .unwrap_or_default();
        if units.is_empty() {
            return;
        }
        match self.dump() {
            Ok(dump) => {
                for unit in units {
                    self.set_in(&dump, &unit, level);
                }
            }
            Err(error) => eprintln!("korrid listening: pw-dump failed: {error}"),
        }
    }
}

/// The game's units: its session unit and its audio unit, whose own Pulse
/// server is the game's PipeWire client (`game_audio.rs`).
fn game_units(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|unit| unit.starts_with("korri-game-") && unit.ends_with(".service"))
        .map(str::to_owned)
        .collect()
}

/// The processes in `unit`'s cgroup and below it.
fn unit_pids(systemctl: &Path, unit: &str) -> BTreeSet<u32> {
    let Ok(output) = run(
        systemctl,
        &[
            "--system",
            "show",
            "--property=ControlGroup",
            "--value",
            unit,
        ]
        .map(str::to_owned),
    ) else {
        return BTreeSet::new();
    };
    let group = String::from_utf8_lossy(&output).trim().to_owned();
    if group.is_empty() || group.contains("..") {
        return BTreeSet::new();
    }
    let mut pids = BTreeSet::new();
    let mut pending = vec![Path::new(CGROUP_ROOT).join(group.trim_start_matches('/'))];
    while let Some(directory) = pending.pop() {
        if let Ok(text) = std::fs::read_to_string(directory.join("cgroup.procs")) {
            pids.extend(
                text.lines()
                    .filter_map(|line| line.trim().parse::<u32>().ok()),
            );
        }
        if let Ok(entries) = std::fs::read_dir(&directory) {
            pending.extend(
                entries
                    .flatten()
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                    .map(|entry| entry.path()),
            );
        }
    }
    pids
}

/// How many channels a node's volume has; two when the dump does not say.
fn channel_count(dump: &Value, node: u64) -> usize {
    dump.as_array()
        .and_then(|objects| {
            objects
                .iter()
                .find(|object| object["id"].as_u64() == Some(node))
        })
        .and_then(|object| object["info"]["params"]["Props"].as_array())
        .and_then(|props| props.iter().find_map(|p| p["channelVolumes"].as_array()))
        .map(|volumes| volumes.len())
        .filter(|count| *count > 0)
        .unwrap_or(2)
}

impl Mixer for PipewireMixer {
    fn set_unit(&self, unit: String, level: f64) -> BoxFuture<'static, bool> {
        let mixer = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || mixer.set_unit_blocking(&unit, level))
                .await
                .unwrap_or(false)
        })
    }

    fn set_game(&self, level: f64) -> BoxFuture<'static, ()> {
        let mixer = self.clone();
        Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || mixer.set_game_blocking(level)).await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tool_runs_as_the_runtime_user_and_pipes_its_output() {
        let mixer = PipewireMixer {
            systemd_run: "/bin/systemd-run".into(),
            systemctl: "/bin/systemctl".into(),
            uid: 1000,
            gid: 100,
            tools: "/nix/store/abc-pipewire/bin".into(),
            lock: Arc::default(),
        };
        let arguments = mixer.arguments("pw-cli", &["set-param".into(), "42".into()]);
        for expected in [
            "--pipe",
            "--wait",
            "--unit=korri-listening-pipewire.service",
            "--property=User=1000",
            "--setenv=XDG_RUNTIME_DIR=/run/user/1000",
            "--setenv=PIPEWIRE_REMOTE=pipewire-0-manager",
            "--property=BindPaths=/run/user/1000/pipewire-0-manager",
        ] {
            assert!(
                arguments.iter().any(|a| a == expected),
                "{expected}: {arguments:?}"
            );
        }
        assert_eq!(
            &arguments[arguments.len() - 3..],
            ["/nix/store/abc-pipewire/bin/pw-cli", "set-param", "42"]
        );
    }

    #[test]
    fn game_units_and_channel_counts_are_read_from_their_listings() {
        let listing = "korri-game-0123456789abcdef0123456789abcdef.service loaded active running Korri game\n\
            korri-game-audio-0123456789abcdef0123456789abcdef.service loaded active running audio\n\
            korri-shell.service loaded active running shell\n";
        assert_eq!(
            game_units(listing),
            [
                "korri-game-0123456789abcdef0123456789abcdef.service",
                "korri-game-audio-0123456789abcdef0123456789abcdef.service"
            ]
        );
        let dump = json!([{"id": 7, "info": {"params": {"Props": [{"channelVolumes": [1.0]}]}}}, {"id": 8}]);
        assert_eq!(channel_count(&dump, 7), 1);
        assert_eq!(channel_count(&dump, 8), 2);
    }
}
