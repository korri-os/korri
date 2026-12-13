//! The mixer against a runner that answers as `systemd-run`, `systemctl`,
//! `pw-dump` and `pw-cli` would, with the time each takes on a device.
use std::time::Instant;

use serde_json::json;

use super::*;

const PLAYER: &str = "korri-listening-player.service";
const GAME_AUDIO: &str = "korri-game-audio-0123456789abcdef0123456789abcdef.service";
const SYSTEMD_RUN: &str = "/run/test/systemd-run";
const SYSTEMCTL: &str = "/run/test/systemctl";

/// What the runner was asked, and when each call ended.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    Dump,
    Set { node: u64, props: String },
}

struct ScriptedRunner {
    /// The streams in the dump: (node id, the unit whose process owns it).
    streams: Mutex<Vec<(u64, &'static str)>>,
    dump_takes: Duration,
    set_takes: Duration,
    calls: Mutex<Vec<(Call, Instant)>>,
}

impl ScriptedRunner {
    fn new(streams: Vec<(u64, &'static str)>) -> Arc<Self> {
        Arc::new(Self {
            streams: Mutex::new(streams),
            // Rough costs of one helper unit: a 217 KB dump, one set-param.
            dump_takes: Duration::from_millis(300),
            set_takes: Duration::from_millis(60),
            calls: Mutex::default(),
        })
    }

    /// The pid of each unit's process, as its cgroup lists it.
    fn pid(unit: &str) -> u32 {
        if unit == PLAYER {
            4242
        } else {
            5151
        }
    }

    fn dump(&self) -> Value {
        let mut objects = Vec::new();
        for (node, unit) in self.streams.lock().unwrap().iter() {
            let client = node + 1000;
            objects.push(json!({"id": client, "type": "PipeWire:Interface:Client",
                "info": {"props": {"pipewire.sec.pid": Self::pid(unit)}}}));
            objects.push(json!({"id": node, "type": "PipeWire:Interface:Node",
                "info": {"props": {"media.class": "Stream/Output/Audio", "client.id": client},
                         "params": {"Props": [{"channelVolumes": [1.0, 1.0]}]}}}));
        }
        Value::Array(objects)
    }

    fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(call, _)| call.clone())
            .collect()
    }

    fn sets(&self) -> Vec<(u64, String)> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Set { node, props } => Some((node, props)),
                Call::Dump => None,
            })
            .collect()
    }
}

impl Runner for ScriptedRunner {
    fn run(&self, program: &Path, arguments: &[String]) -> Result<Vec<u8>, String> {
        if program == Path::new(SYSTEMCTL) {
            if arguments.iter().any(|a| a == "list-units") {
                return Ok(format!("{GAME_AUDIO} loaded active running audio\n").into_bytes());
            }
            let unit = arguments.last().unwrap();
            return Ok(format!("/system.slice/{unit}\n").into_bytes());
        }
        let tool = &arguments[arguments.iter().position(|a| a == "--").unwrap() + 1];
        if tool.ends_with("pw-dump") {
            std::thread::sleep(self.dump_takes);
            let dump = self.dump();
            self.calls
                .lock()
                .unwrap()
                .push((Call::Dump, Instant::now()));
            return Ok(serde_json::to_vec(&dump).unwrap());
        }
        std::thread::sleep(self.set_takes);
        let at = arguments.iter().position(|a| a == "set-param").unwrap();
        let node: u64 = arguments[at + 1].parse().unwrap();
        let known = self
            .streams
            .lock()
            .unwrap()
            .iter()
            .any(|(id, _)| *id == node);
        self.calls.lock().unwrap().push((
            Call::Set {
                node,
                props: arguments[at + 3].clone(),
            },
            Instant::now(),
        ));
        // pw-cli names a node that is gone on its output.
        Ok(if known {
            Vec::new()
        } else {
            format!("Error: \"set-param\": unknown global {node}").into_bytes()
        })
    }
}

/// A mixer over `runner`, with a cgroup tree that places 4242 in the
/// player's unit and 5151 in the game's audio unit.
fn mixer(runner: Arc<ScriptedRunner>) -> (tempfile::TempDir, PipewireMixer) {
    let root = tempfile::tempdir().unwrap();
    for unit in [PLAYER, GAME_AUDIO] {
        let group = root.path().join("system.slice").join(unit);
        std::fs::create_dir_all(&group).unwrap();
        std::fs::write(
            group.join("cgroup.procs"),
            format!("{}\n", ScriptedRunner::pid(unit)),
        )
        .unwrap();
    }
    let mixer = PipewireMixer::with(
        runner,
        SYSTEMD_RUN.into(),
        SYSTEMCTL.into(),
        (1000, 100),
        "/nix/store/abc-pipewire/bin".into(),
        root.path().to_owned(),
    );
    (root, mixer)
}

fn volume(level: f64) -> String {
    let v = level::channel_volume(level).to_string();
    format!("{{ channelVolumes: [ {v}, {v} ] }}")
}

#[test]
fn a_tool_runs_as_the_runtime_user_and_pipes_its_output() {
    let (_root, mixer) = mixer(ScriptedRunner::new(Vec::new()));
    let arguments = mixer
        .inner
        .arguments("pw-cli", &["set-param".into(), "42".into()]);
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
    let listing =
        "korri-game-0123456789abcdef0123456789abcdef.service loaded active running Korri game\n\
        korri-game-audio-0123456789abcdef0123456789abcdef.service loaded active running audio\n\
        korri-shell.service loaded active running shell\n";
    assert_eq!(
        game_units(listing),
        [
            "korri-game-0123456789abcdef0123456789abcdef.service",
            "korri-game-audio-0123456789abcdef0123456789abcdef.service"
        ]
    );
    let dump =
        json!([{"id": 7, "info": {"params": {"Props": [{"channelVolumes": [1.0]}]}}}, {"id": 8}]);
    assert_eq!(channel_count(&dump, 7), 1);
    assert_eq!(channel_count(&dump, 8), 2);
}

#[tokio::test]
async fn a_level_change_is_one_set_param_once_the_players_stream_is_known() {
    let runner = ScriptedRunner::new(vec![(77, PLAYER)]);
    let (_root, mixer) = mixer(runner.clone());
    // A new player: korrid finds its stream (one dump), then sets it.
    let asked = Instant::now();
    assert!(mixer.set_unit(PLAYER.into(), 50.0, Lookup::Anew).await);
    let first = runner.calls.lock().unwrap().last().unwrap().1 - asked;
    assert_eq!(
        runner.calls(),
        [
            Call::Dump,
            Call::Set {
                node: 77,
                props: volume(50.0)
            }
        ]
    );
    // A person moves the level: one set-param on the node korrid knows.
    let asked = Instant::now();
    assert!(
        mixer
            .set_unit(PLAYER.into(), 30.0, Lookup::Remembered)
            .await
    );
    let moved = runner.calls.lock().unwrap().last().unwrap().1 - asked;
    assert_eq!(
        runner.calls().len(),
        3,
        "no second dump: {:?}",
        runner.calls()
    );
    assert_eq!(runner.sets()[1], (77, volume(30.0)));
    eprintln!("SetLevel to pw-cli exit: new player {first:?}, a level change {moved:?}");
    assert!(moved < runner.dump_takes, "{moved:?}");
    assert!(moved < runner.set_takes * 2, "{moved:?}");
}

#[tokio::test]
async fn a_set_on_a_node_that_went_away_finds_the_stream_again() {
    let runner = ScriptedRunner::new(vec![(77, PLAYER)]);
    let (_root, mixer) = mixer(runner.clone());
    assert!(mixer.set_unit(PLAYER.into(), 50.0, Lookup::Anew).await);
    *runner.streams.lock().unwrap() = vec![(78, PLAYER)];
    assert!(
        mixer
            .set_unit(PLAYER.into(), 40.0, Lookup::Remembered)
            .await
    );
    assert_eq!(
        runner.calls()[2..],
        [
            Call::Set {
                node: 77,
                props: volume(40.0)
            },
            Call::Dump,
            Call::Set {
                node: 78,
                props: volume(40.0)
            },
        ]
    );
    // A new player forgets the old node even when setting it would work.
    *runner.streams.lock().unwrap() = vec![(77, PLAYER), (79, PLAYER)];
    assert!(mixer.set_unit(PLAYER.into(), 40.0, Lookup::Anew).await);
    assert_eq!(runner.calls()[5], Call::Dump);
}

#[test]
fn level_changes_that_wait_collapse_to_the_latest() {
    let runner = ScriptedRunner::new(vec![(77, PLAYER)]);
    let (_root, mixer) = mixer(runner.clone());
    assert!(mixer.inner.set_unit(PLAYER, 50.0, Lookup::Anew));
    // Ten steps of a slider while the first set-param runs.
    let asked = Instant::now();
    let mut handles = Vec::new();
    for step in 0..10 {
        let inner = mixer.inner.clone();
        handles.push(std::thread::spawn(move || {
            inner.set_unit(PLAYER, 55.0 + 5.0 * step as f64, Lookup::Remembered)
        }));
        std::thread::sleep(Duration::from_millis(2));
    }
    for handle in handles {
        assert!(handle.join().unwrap());
    }
    let settled = Instant::now() - asked;
    let sets = runner.sets();
    // The first step and the last: the eight between were never applied.
    assert_eq!(sets.len(), 1 + 2, "{sets:?}");
    assert_eq!(sets.last().unwrap(), &(77, volume(100.0)));
    eprintln!("ten level steps settled in {settled:?}");
    assert!(settled < runner.set_takes * 4, "{settled:?}");
}

#[tokio::test]
async fn the_game_level_remembers_the_games_streams_until_the_game_changes() {
    let runner = ScriptedRunner::new(vec![(90, GAME_AUDIO)]);
    let (_root, mixer) = mixer(runner.clone());
    mixer.set_game(80.0, Lookup::Anew).await;
    assert_eq!(
        runner.calls(),
        [
            Call::Dump,
            Call::Set {
                node: 90,
                props: volume(80.0)
            }
        ]
    );
    mixer.set_game(60.0, Lookup::Remembered).await;
    assert_eq!(
        runner.calls()[2],
        Call::Set {
            node: 90,
            props: volume(60.0)
        }
    );
    assert_eq!(runner.calls().len(), 3);
    // The game changed: its streams are found anew.
    mixer.set_game(60.0, Lookup::Anew).await;
    assert_eq!(runner.calls()[3], Call::Dump);
}
