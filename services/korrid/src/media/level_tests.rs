use super::*;
use serde_json::json;

const UNIT: &str = "korri-listening-player.service";

// A fake registry with the shapes the spike saw on aka: the player (native,
// pid 41), a spoof that copies the player's properties (pid 52), and a game
// through the pulse socket, whose client pid is PipeWire's own (pid 7).
fn dump() -> Value {
    json!([
        {"id": 30, "type": "PipeWire:Interface:Client", "info": {"props": {"pipewire.sec.pid": 41}}},
        {"id": 31, "type": "PipeWire:Interface:Client", "info": {"props": {"pipewire.sec.pid": 52}}},
        {"id": 32, "type": "PipeWire:Interface:Client", "info": {"props": {"pipewire.sec.pid": 7}}},
        {"id": 62, "type": "PipeWire:Interface:Node",
         "info": {"props": {"media.class": "Stream/Output/Audio", "client.id": 30, "korri.stream": "player"}}},
        {"id": 63, "type": "PipeWire:Interface:Node",
         "info": {"props": {"media.class": "Stream/Output/Audio", "client.id": 31, "korri.stream": "player"}}},
        {"id": 64, "type": "PipeWire:Interface:Node",
         "info": {"props": {"media.class": "Stream/Output/Audio", "client.id": 32, "application.process.id": 41}}},
        {"id": 70, "type": "PipeWire:Interface:Node",
         "info": {"props": {"media.class": "Audio/Sink", "client.id": 30}}}
    ])
}

fn cgroups(pid: u32) -> Option<String> {
    match pid {
        41 => Some(format!(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/{UNIT}\n"
        )),
        52 => Some(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/spoof.service\n".into(),
        ),
        7 => Some(
            "0::/user.slice/user-1000.slice/user@1000.service/session.slice/pipewire.service\n"
                .into(),
        ),
        _ => None,
    }
}

#[test]
fn only_the_units_own_stream_is_found() {
    assert_eq!(player_nodes(&dump(), UNIT, cgroups), vec![62]);
}

#[test]
fn a_node_the_player_did_not_make_yet_finds_nothing() {
    let dump = json!([{"id": 30, "type": "PipeWire:Interface:Client", "info": {"props": {"pipewire.sec.pid": 41}}}]);
    assert!(player_nodes(&dump, UNIT, cgroups).is_empty());
}

#[test]
fn a_unit_name_must_match_a_whole_path_part() {
    assert!(in_unit(&format!("0::/a/{UNIT}"), UNIT));
    assert!(!in_unit("0::/a/x-korri-listening-player.service", UNIT));
}

#[test]
fn levels_are_cubic_as_wpctl_stores_them() {
    assert!((channel_volume(30.0) - 0.027).abs() < 1e-9);
    assert_eq!(channel_volume(150.0), 1.0);
    assert_eq!(channel_volume(-5.0), 0.0);
}
