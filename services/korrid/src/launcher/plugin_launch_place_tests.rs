//! Place `args` and `env` merged into a runner's plan.
use super::*;
use serde_json::json;
#[test]
fn layer_environment_and_arguments_merge_once_and_the_plugin_keeps_its_cwd() {
    let mut plan:PluginLaunchOutput=serde_json::from_value(json!({"command":"/bin/true","args":["plugin"],"env":{"KEEP":"plugin","CHANGE":"plugin","REMOVE":"plugin"},"envUnset":["SET"],"cwd":"/plugin"})).unwrap();
    let layer = json!({"modifiers":[],"env":{"CHANGE":"layer","REMOVE":null,"SET":"layer"},"args":{"prepend":["before"],"append":["after"]}});
    let composition: LaunchComposition = serde_json::from_value(layer).unwrap();
    merge_place_values(&mut plan, &composition);
    assert_eq!(plan.args, ["before", "plugin", "after"]);
    assert_eq!(plan.cwd.as_deref(), Some("/plugin"));
    assert_eq!(
        plan.env,
        HashMap::from([
            ("KEEP".into(), "plugin".into()),
            ("CHANGE".into(), "layer".into()),
            ("SET".into(), "layer".into())
        ])
    );
    assert_eq!(plan.env_unset, ["REMOVE"]);
}

/// ADR 0100: when an entry's `args` name `{content}`, they are the whole
/// argument list and the runner's own (the game file) goes.
#[test]
fn replace_args_drops_the_runners_own_arguments() {
    let mut plan: PluginLaunchOutput =
        serde_json::from_value(json!({"command":"/bin/true","args":["/roms/game"]})).unwrap();
    let layer = json!({"modifiers":[],"replaceArgs":true,"args":{"prepend":["--rom=/roms/game"],"append":["/saves/save"]}});
    let composition: LaunchComposition = serde_json::from_value(layer).unwrap();
    merge_place_values(&mut plan, &composition);
    assert_eq!(plan.args, ["--rom=/roms/game", "/saves/save"]);
}

#[test]
fn native_wayland_default_can_be_overridden_before_compose() {
    let mut plan = serde_json::from_value(json!({"command":"/bin/true","args":[],"env":{"SDL_VIDEO_DRIVER":"wayland,x11","SDL_VIDEODRIVER":"x11"}})).unwrap();
    let composition =
        serde_json::from_value(json!({"modifiers":[],"env":{"SDL_VIDEO_DRIVER":"x11"}})).unwrap();
    merge_place_values(&mut plan, &composition);
    assert_eq!(plan.env["SDL_VIDEO_DRIVER"], "x11");
    assert_eq!(plan.env["SDL_VIDEODRIVER"], "x11");
}
