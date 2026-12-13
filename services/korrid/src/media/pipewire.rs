//! The production `Mixer` (ADR 0112 grounding; the spike's `controller.py`
//! and `pwset.sh`): `pw-dump` and `pw-cli set-param` run as the runtime
//! user, whose PipeWire it is, in a short transient unit; korrid itself
//! cannot reach that user's socket. A stream belongs to a unit when its
//! client's `pipewire.sec.pid` is in the unit's cgroup, which korrid reads
//! from `/sys/fs/cgroup` (`level::player_nodes`).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use futures::future::BoxFuture;
use serde_json::Value;

use super::{
    level,
    mixer::{Lookup, Mixer},
};

/// The one helper unit; its runs are serialised by `helper`.
const HELPER_UNIT: &str = "korri-listening-pipewire.service";
/// How long korrid waits for a new player's stream to appear.
const APPEAR_WITHIN: Duration = Duration::from_secs(3);
const CGROUP_ROOT: &str = "/sys/fs/cgroup";
/// The `wanted` key of the game level; a unit's own key is its name.
const GAME: &str = "game";

/// Runs one helper program and hands back its output. Production runs the
/// process; tests answer as `systemd-run`, `systemctl` and PipeWire would.
pub trait Runner: Send + Sync {
    fn run(&self, program: &Path, arguments: &[String]) -> Result<Vec<u8>, String>;
}

pub struct ProcessRunner;

impl Runner for ProcessRunner {
    fn run(&self, program: &Path, arguments: &[String]) -> Result<Vec<u8>, String> {
        super::helper::run(program, arguments)
    }
}

/// One output stream as korrid sets it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    id: u64,
    channels: usize,
}

#[derive(Clone)]
pub struct PipewireMixer {
    inner: Arc<Inner>,
}

struct Inner {
    systemd_run: PathBuf,
    systemctl: PathBuf,
    uid: u32,
    gid: u32,
    /// The directory of `pw-dump` and `pw-cli` (`KORRID_PIPEWIRE_BIN`).
    tools: PathBuf,
    cgroup_root: PathBuf,
    runner: Arc<dyn Runner>,
    /// One helper unit runs at a time: it has one name.
    helper: Mutex<()>,
    /// One level change at a time, so the latest wins.
    apply: Mutex<()>,
    /// Each unit's streams as last found. A set that fails finds them anew.
    nodes: Mutex<BTreeMap<String, Vec<Node>>>,
    /// Each target's latest request: a request that waited behind another
    /// and is no longer the latest is dropped (the newer one applies).
    wanted: Mutex<BTreeMap<String, u64>>,
    tickets: AtomicU64,
}

/// The device's one mixer, shared by listening and watching: its helper
/// unit has one name, so one mixer runs it. `identity` is the runtime
/// user's `(uid, gid)`, read once by the first caller.
pub fn device(identity: impl FnOnce() -> (u32, u32)) -> PipewireMixer {
    static DEVICE: std::sync::OnceLock<PipewireMixer> = std::sync::OnceLock::new();
    DEVICE
        .get_or_init(|| PipewireMixer::for_current_process(identity()))
        .clone()
}

impl PipewireMixer {
    pub fn for_current_process((uid, gid): (u32, u32)) -> Self {
        let path = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .unwrap_or_default()
        };
        Self::with(
            Arc::new(ProcessRunner),
            path("KORRID_SYSTEMD_RUN"),
            path("KORRID_SYSTEMCTL"),
            (uid, gid),
            path("KORRID_PIPEWIRE_BIN"),
            PathBuf::from(CGROUP_ROOT),
        )
    }

    pub(super) fn with(
        runner: Arc<dyn Runner>,
        systemd_run: PathBuf,
        systemctl: PathBuf,
        (uid, gid): (u32, u32),
        tools: PathBuf,
        cgroup_root: PathBuf,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                systemd_run,
                systemctl,
                uid,
                gid,
                tools,
                cgroup_root,
                runner,
                helper: Mutex::default(),
                apply: Mutex::default(),
                nodes: Mutex::default(),
                wanted: Mutex::default(),
                tickets: AtomicU64::new(0),
            }),
        }
    }
}

impl Inner {
    /// `systemd-run` arguments that run one PipeWire tool as the runtime
    /// user and hand back its output.
    fn arguments(&self, tool: &str, arguments: &[String]) -> Vec<String> {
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
        let _held = self.helper.lock().expect("pipewire helper poisoned");
        self.runner
            .run(&self.systemd_run, &self.arguments(tool, arguments))
    }

    fn dump(&self) -> Result<Value, String> {
        let output = self.tool("pw-dump", &[])?;
        serde_json::from_slice(&output).map_err(|error| error.to_string())
    }

    /// The next ticket for `target`: its request is now the latest.
    fn ticket(&self, target: &str) -> u64 {
        let ticket = self.tickets.fetch_add(1, Ordering::SeqCst) + 1;
        self.wanted
            .lock()
            .expect("pipewire wanted poisoned")
            .insert(target.to_owned(), ticket);
        ticket
    }

    fn latest(&self, target: &str, ticket: u64) -> bool {
        self.wanted
            .lock()
            .expect("pipewire wanted poisoned")
            .get(target)
            == Some(&ticket)
    }

    /// One `pw-cli set-param` per stream. False when one failed: its node
    /// is gone, or the helper could not run.
    fn set_nodes(&self, nodes: &[Node], level: f64) -> bool {
        let volume = level::channel_volume(level);
        nodes.iter().all(|node| {
            let props = format!(
                "{{ channelVolumes: [ {} ] }}",
                vec![volume.to_string(); node.channels].join(", ")
            );
            let arguments = [
                "set-param".into(),
                node.id.to_string(),
                "Props".into(),
                props,
            ];
            match self.tool("pw-cli", &arguments) {
                // pw-cli reports a missing node on its output.
                Ok(output)
                    if !String::from_utf8_lossy(&output)
                        .to_lowercase()
                        .contains("error") =>
                {
                    true
                }
                Ok(output) => {
                    eprintln!(
                        "korrid listening: node {}: {}",
                        node.id,
                        String::from_utf8_lossy(&output).trim()
                    );
                    false
                }
                Err(error) => {
                    eprintln!(
                        "korrid listening: level on node {} not set: {error}",
                        node.id
                    );
                    false
                }
            }
        })
    }

    fn remembered(&self, unit: &str) -> Option<Vec<Node>> {
        self.nodes
            .lock()
            .expect("pipewire nodes poisoned")
            .get(unit)
            .cloned()
    }

    /// Find `unit`'s streams in `dump`, remember them and set them.
    fn find_and_set(&self, dump: &Value, unit: &str, level: f64) -> usize {
        let pids = unit_pids(
            self.runner.as_ref(),
            &self.systemctl,
            &self.cgroup_root,
            unit,
        );
        let cgroup = format!("0::/{unit}");
        let nodes: Vec<Node> = level::player_nodes(dump, unit, |pid| {
            pids.contains(&pid).then(|| cgroup.clone())
        })
        .into_iter()
        .map(|id| Node {
            id,
            channels: channel_count(dump, id),
        })
        .collect();
        let mut remembered = self.nodes.lock().expect("pipewire nodes poisoned");
        if nodes.is_empty() {
            remembered.remove(unit);
        } else {
            remembered.insert(unit.to_owned(), nodes.clone());
        }
        drop(remembered);
        self.set_nodes(&nodes, level);
        nodes.len()
    }

    fn set_unit(&self, unit: &str, level: f64, lookup: Lookup) -> bool {
        if lookup == Lookup::Anew {
            self.nodes
                .lock()
                .expect("pipewire nodes poisoned")
                .remove(unit);
        }
        let ticket = self.ticket(unit);
        let _applying = self.apply.lock().expect("pipewire apply poisoned");
        if !self.latest(unit, ticket) {
            return true;
        }
        if let Some(nodes) = self.remembered(unit) {
            if self.set_nodes(&nodes, level) {
                return true;
            }
        }
        let started = std::time::Instant::now();
        while started.elapsed() < APPEAR_WITHIN {
            match self.dump() {
                Ok(dump) if self.find_and_set(&dump, unit, level) > 0 => return true,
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

    fn set_game(&self, level: f64, lookup: Lookup) {
        let ticket = self.ticket(GAME);
        let _applying = self.apply.lock().expect("pipewire apply poisoned");
        if !self.latest(GAME, ticket) {
            return;
        }
        let units = self
            .runner
            .run(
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
        // A game that ended leaves nothing remembered.
        self.nodes
            .lock()
            .expect("pipewire nodes poisoned")
            .retain(|unit, _| !unit.starts_with("korri-game-") || units.contains(unit));
        let mut dump = None;
        for unit in units {
            if lookup == Lookup::Remembered {
                if let Some(nodes) = self.remembered(&unit) {
                    if self.set_nodes(&nodes, level) {
                        continue;
                    }
                }
            }
            if dump.is_none() {
                match self.dump() {
                    Ok(value) => dump = Some(value),
                    Err(error) => {
                        eprintln!("korrid listening: pw-dump failed: {error}");
                        return;
                    }
                }
            }
            if let Some(dump) = &dump {
                self.find_and_set(dump, &unit, level);
            }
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
fn unit_pids(
    runner: &dyn Runner,
    systemctl: &Path,
    cgroup_root: &Path,
    unit: &str,
) -> BTreeSet<u32> {
    let Ok(output) = runner.run(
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
    let mut pending = vec![cgroup_root.join(group.trim_start_matches('/'))];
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
    fn set_unit(&self, unit: String, level: f64, lookup: Lookup) -> BoxFuture<'static, bool> {
        let inner = self.inner.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || inner.set_unit(&unit, level, lookup))
                .await
                .unwrap_or(false)
        })
    }

    fn set_game(&self, level: f64, lookup: Lookup) -> BoxFuture<'static, ()> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || inner.set_game(level, lookup)).await;
        })
    }
}

#[cfg(test)]
#[path = "pipewire_tests.rs"]
mod tests;
