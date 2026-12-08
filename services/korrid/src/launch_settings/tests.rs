use super::*;
use crate::config::{
    decode_config_documents,
    resolver::ResolvedRoute,
    settings::{self, SettingsError},
};
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    sync::Mutex,
    thread,
};
const RUNNER: &str = "@korri:test/runner";
const FAMILY: &str = "@korri:test";
const DEVICE:&str="host: {cpu: {min: 10, max: 95, governor: schedutil}, gpu: {max: 99}, runners: {'@korri:test/runner': {gpu: {min: 15}}}}\nsystems: {gba: {cpu: {max: 85}}}\n";
const LIBRARY:&str="library:\n  game:\n    title: Game\n    cpu: {min: 20}\n    releases: [{id: gba, system: gba, identity: {kind: provider, value: '@korri:content/one'}, gpu: {max: 80}}]\n    profiles:\n      quiet: {title: Quiet, cpu: {max: 60}}\n    profile: quiet\n";
fn root() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("catalog")).unwrap();
    fs::write(root.path().join("device.yaml"), DEVICE).unwrap();
    fs::write(root.path().join("catalog/library.yaml"), LIBRARY).unwrap();
    root
}
fn unavailable(root: &std::path::Path) -> helper::Client {
    helper::Client {
        socket: root.join("absent.sock"),
    }
}
fn route() -> ResolvedRoute {
    let c = decode_config_documents(DEVICE, LIBRARY).unwrap();
    let mut r = resolution::context(&c, Some("game"));
    r.runner_id = RUNNER.into();
    r.family_id = Some(FAMILY.into());
    r
}
pub(super) fn facts() -> LaunchDeviceFacts {
    serde_json::from_value(json!({"defaults":{"cpu":{"min":0,"max":61},"gpu":{"min":0,"max":100},"governor":"schedutil"},"cpuPolicies":[{"name":"policy0","cpus":[0,1],"cpuinfoMaxFreq":1800000,"availableFrequencies":[408000,1800000],"availableGovernors":["schedutil","performance"]}],"gpuDevfreq":[]})).unwrap()
}
fn req(
    place: LaunchPlace,
    path: LaunchPath,
    value: Option<serde_json::Value>,
    revision: String,
) -> LaunchSetRequest {
    LaunchSetRequest {
        clear: false,
        place,
        path,
        value,
        expected_revision: revision,
        holder: None,
    }
}
fn any(layer: LaunchLayer) -> LaunchPlace {
    LaunchPlace {
        layer,
        scope: LaunchRunnerScope::Any,
    }
}

#[test]
fn shared_settings_fold_at_any_runner_scope_and_launch_wins() {
    let snapshot = decode_config_documents(
        "host: {settings: {video: {render-scale: 2}}}\nsystems: {gba: {settings: {video: {render-scale: 4}}}}\n",
        LIBRARY,
    ).unwrap();
    let resolved = resolve_launch(&snapshot, &route(), None, None).unwrap();
    assert_eq!(
        serde_json::to_value(&resolved.runner.settings).unwrap()["video"]["render-scale"],
        4
    );
    // A shared value of one launch has no runner scope (ADR 0066).
    let one: LaunchOverride =
        serde_json::from_value(json!({"settings": {"video": {"render-scale": 3}}})).unwrap();
    let resolved = resolve_launch(&snapshot, &route(), Some(&one), None).unwrap();
    assert_eq!(
        serde_json::to_value(&resolved.runner.settings).unwrap()["video"]["render-scale"],
        3
    );
    let clear: LaunchOverride =
        serde_json::from_value(json!({"settings": {"video": {"render-scale": null}}})).unwrap();
    let resolved = resolve_launch(&snapshot, &route(), Some(&clear), None).unwrap();
    assert!(
        crate::config::cascade::leaf(&resolved.runner.settings, "video.render-scale").is_none()
    );
}

#[test]
fn native_values_and_clears_in_any_runner_files_are_rejected_at_decode() {
    let mut device = json!({"host":{
        "settings":{"video":{"render-scale":2}},
        "runners":{RUNNER:{"settings":{"plugin":{"quality":1}}}},
        "modifiers":{"@test:modifier/main":{"settings":{"plugin":{"quality":2}}}}
    },"systems":{"gba":{"settings":{"plugin":{"quality":null,"extra":3}}}}});
    assert!(decode_config_documents(&device.to_string(), LIBRARY)
        .unwrap_err()
        .to_string()
        .contains("plugin settings need a runner or family scope"));
    device["systems"]["gba"]["settings"] = json!({"video":{"render-scale":4}});
    let snapshot = decode_config_documents(&device.to_string(), LIBRARY).unwrap();
    let resolved = resolve_launch(&snapshot, &route(), None, None).unwrap();
    let settings = serde_json::to_value(&resolved.runner.settings).unwrap();
    assert_eq!(
        settings,
        json!({"video":{"render-scale":4},"plugin":{"quality":1}})
    );
    assert_eq!(
        serde_json::to_value(&resolved.modifiers["@test:modifier/main"].settings).unwrap(),
        json!({"plugin":{"quality":2}})
    );
    assert!(resolved.notices.is_empty());
}

#[test]
fn shared_setting_can_be_authored_without_any_installed_runner() {
    let root = root();
    let private = tempfile::tempdir().unwrap();
    let revision =
        settings::revision(&fs::read_to_string(root.path().join("device.yaml")).unwrap());
    let request = req(
        any(LaunchLayer::System("gba".into())),
        LaunchPath::Setting {
            key: "video.render-scale".into(),
        },
        Some(json!(4)),
        revision,
    );
    assert!(!store::requires_registry(&request));
    set_with_registry(
        root.path(),
        private.path(),
        &Mutex::new(()),
        &request,
        &unavailable(root.path()),
        None,
    )
    .unwrap();
    let saved: serde_json::Value =
        serde_yaml::from_str(&fs::read_to_string(root.path().join("device.yaml")).unwrap())
            .unwrap();
    assert_eq!(
        saved["systems"]["gba"]["settings"]["video"]["render-scale"],
        4
    );
}

#[test]
fn one_launch_takes_runner_only_settings_only_by_their_runner() {
    let one: LaunchOverride =
        serde_json::from_value(json!({"settings": {"plugin": {"custom": true}}})).unwrap();
    assert!(launch::override_body(&one).is_err());
    // Only Korri's shared settings travel without a runner. The scoped shape
    // this replaced is refused, not read as settings named scope and values.
    for unknown in [
        json!({"settings": {"speed": 2}}),
        json!({"settings": {"scope": {"_tag": "Any"}, "values": {"video": {"render-scale": 3}}}}),
    ] {
        let launch: LaunchOverride = serde_json::from_value(unknown).unwrap();
        assert!(launch::override_body(&launch).is_err());
    }
    let config = decode_config_documents(DEVICE, LIBRARY).unwrap();
    let one: LaunchOverride = serde_json::from_value(json!({
        "settings": {"video": {"render-scale": 2}},
        "plugin": {RUNNER: {"speed": 2}, "@korri:other/runner": {"speed": 9}},
    }))
    .unwrap();
    let resolved = resolve_launch(&config, &route(), Some(&one), None).unwrap();
    // The launch's runner gets its own values and the shared ones. Another
    // runner's values wait for a launch that uses it.
    assert_eq!(
        serde_json::to_value(&resolved.runner.settings).unwrap(),
        json!({"video": {"render-scale": 2}, "plugin": {"speed": 2}})
    );
    assert!(matches!(
        &resolved.values.values["settings.plugin.speed"].source,
        Some(LaunchSource::Place(LaunchPlace {
            layer: LaunchLayer::Launch,
            scope: LaunchRunnerScope::Runner(id),
        })) if id == RUNNER
    ));
    assert!(launch::override_body(
        &serde_json::from_value(json!({"plugin": {"not a runner id": {"speed": 1}}})).unwrap()
    )
    .is_err());
}

#[test]
fn one_launch_carries_the_governor_and_launch_service_settings() {
    const SERVICE: &str = "@korri:sunshine/sunshine";
    let config = decode_config_documents(DEVICE, LIBRARY).unwrap();
    let device = resolve_launch(&config, &route(), None, Some(&facts())).unwrap();
    assert_eq!(device.limits.governor.as_deref(), Some("schedutil"));
    let one: LaunchOverride = serde_json::from_value(json!({
        "cpu": {"governor": "performance"},
        "services": {SERVICE: {"settings": {"video": {"max-bitrate-kbps": 3000}}}},
    }))
    .unwrap();
    let resolved = resolve_launch(&config, &route(), Some(&one), Some(&facts())).unwrap();
    assert_eq!(resolved.limits.governor.as_deref(), Some("performance"));
    assert_eq!(
        resolved.values.values["cpu.governor"].source,
        Some(LaunchSource::Place(LaunchPlace {
            layer: LaunchLayer::Launch,
            scope: LaunchRunnerScope::Any,
        }))
    );
    assert_eq!(
        serde_json::to_value(&resolved.services[SERVICE].settings).unwrap(),
        json!({"video": {"max-bitrate-kbps": 3000}})
    );
    // The device's limits stay as they were: only the governor is named.
    assert_eq!(resolved.limits.cpu.max.value, device.limits.cpu.max.value);
    // A governor this device does not have is refused, not guessed.
    let unknown: LaunchOverride =
        serde_json::from_value(json!({"cpu": {"governor": "turbo"}})).unwrap();
    assert!(resolve_launch(&config, &route(), Some(&unknown), Some(&facts())).is_err());
    let empty: LaunchOverride = serde_json::from_value(json!({"cpu": {"governor": " "}})).unwrap();
    assert!(launch::override_body(&empty).is_err());
}

#[test]
fn a_launch_governor_holds_for_the_session_and_the_devices_own_comes_back_after() {
    let root = root();
    let ok = json!({"_tag":"Ok","payload":{}});
    let describe = json!({"_tag":"Ok","payload":facts()});
    let (client, handle) = server(
        root.path(),
        vec![
            describe.clone(),
            ok.clone(),
            ok.clone(),
            ok.clone(),
            ok,
            describe,
        ],
    );
    let governor = session::SessionGovernor::for_launch(root.path(), &client, Some("performance"))
        .unwrap()
        .expect("the launch names another governor than the device's");
    let limits = session::SessionLimits {
        cpu: LaunchPercentRange { min: 0, max: 40 },
        gpu: LaunchPercentRange { min: 20, max: 80 },
        governor: Some(governor),
        runner_id: RUNNER.into(),
        build: "build".into(),
    };
    let id = "fedcba9876543210fedcba9876543210";
    assert!(limits.apply(&client, id).is_none());
    session::end(&client, id);
    // The device's own governor needs no device call at all.
    assert!(
        session::SessionGovernor::for_launch(root.path(), &client, Some("schedutil"))
            .unwrap()
            .is_none()
    );
    assert!(
        session::SessionGovernor::for_launch(root.path(), &unavailable(root.path()), None)
            .unwrap()
            .is_none()
    );
    let requests = handle.join().unwrap();
    let sent: Vec<(&str, Option<&str>)> = requests
        .iter()
        .map(|request| {
            (
                request["_tag"].as_str().unwrap(),
                request["payload"]["governor"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        sent,
        [
            ("Describe", None),
            ("ApplyDevice", Some("performance")),
            ("ApplySession", None),
            ("EndSession", None),
            ("ApplyDevice", Some("schedutil")),
            ("Describe", None),
        ]
    );
    // The device's limits travel with the governor, unchanged.
    assert_eq!(requests[1]["payload"]["cpu"], json!({"min": 10, "max": 95}));
    assert_eq!(requests[4]["payload"]["cpu"], json!({"min": 10, "max": 95}));
}

#[test]
fn one_order_table_covers_every_place_for_every_kind() {
    fn body(n: u8) -> serde_json::Value {
        json!({"cpu":{"min":n},"gpu":{"min":n},"env":{"ORDER":n.to_string()},"args":{"prepend":[n.to_string()],"append":[n.to_string()]},"hooks":{"before":[{"run":n.to_string()}],"after":[{"run":n.to_string()}]},"modifiers":{"@korri:test.foo/wrapper":{"enabled":true,"settings":{"order":n}}}})
    }
    fn layer(start: u8) -> serde_json::Value {
        let mut v = body(start);
        let mut family = body(start + 1);
        family["settings"] = json!({"order":start+1});
        let mut runner = body(start + 2);
        runner["settings"] = json!({"order":start+2});
        v["families"] = json!({FAMILY:family});
        v["runners"] = json!({RUNNER:runner});
        v
    }
    let mut host = layer(1);
    host["families"][FAMILY] = body(3);
    host["runners"][RUNNER] = body(4);
    let mut system = layer(2);
    system["families"][FAMILY] = body(5);
    system["runners"][RUNNER] = body(6);
    let mut game = layer(7);
    let mut release = layer(10);
    release["id"] = json!("gba");
    release["system"] = json!("gba");
    release["identity"] = json!({"kind":"provider","value":"@korri:content/one"});
    game["releases"] = json!([release]);
    let mut profile = layer(13);
    profile["title"] = json!("Quiet");
    game["profiles"] = json!({"quiet":profile});
    game["profile"] = json!("quiet");
    let snapshot = decode_config_documents(
        &json!({"host":host,"systems":{"gba":system}}).to_string(),
        &json!({"library":{"game":game}}).to_string(),
    )
    .unwrap();
    let one: crate::config::place::PlaceBody = serde_json::from_value(layer(16)).unwrap();
    let route = route();
    let cells = launch::cells(&snapshot, &route, Some(&one));
    assert_eq!(cells.len(), 18);
    assert_eq!(
        cells
            .iter()
            .map(|v| v.values.env["ORDER"].clone().unwrap())
            .collect::<Vec<_>>(),
        (1..=18).map(|n| n.to_string()).collect::<Vec<_>>()
    );
    let resolved = resolve_launch(&snapshot, &route, None, None).unwrap();
    assert_eq!(resolved.env["ORDER"].as_deref(), Some("15"));
    assert_eq!(
        resolved.args.prepend,
        (1..=15).map(|n| n.to_string()).collect::<Vec<_>>()
    );
    assert_eq!(resolved.args.prepend, resolved.args.append);
    assert_eq!(
        resolved
            .hooks
            .before
            .iter()
            .map(|s| s.run.0.clone())
            .collect::<Vec<_>>(),
        resolved.args.prepend
    );
    assert_eq!(
        resolved
            .hooks
            .after
            .iter()
            .map(|s| s.run.0.clone())
            .collect::<Vec<_>>(),
        resolved.args.prepend
    );
    assert_eq!(resolved.limits.cpu.min.value, 15);
    assert_eq!(resolved.limits.gpu.min.value, 15);
    assert_eq!(
        serde_json::to_value(&resolved.runner.settings["order"]).unwrap(),
        15
    );
    let value = &resolved.values.values["modifiers.@korri:test.foo/wrapper.settings.order"];
    assert!(
        matches!(&value.path,LaunchValuePath::Editable(LaunchPath::ModifierSetting{id,key}) if id=="@korri:test.foo/wrapper" && key=="order")
    );
    assert!(
        matches!(&value.source,Some(LaunchSource::Place(LaunchPlace {layer:LaunchLayer::Profile{..},scope:LaunchRunnerScope::Runner(id)})) if id==RUNNER)
    );
}
#[test]
fn routines_expand_before_inline_steps_and_each_kind_keeps_its_merge_rule() {
    let device=json!({"routines":{"setup":{"before":[{"run":"routine"}],"after":[{"run":"cleanup"}]}},"host":{"env":{"KEEP":"yes","REMOVE":"old"},"hooks":{"use":["setup"],"before":[{"run":"inline"}]},"runners":{RUNNER:{"settings":{"a":1,"b":2},"config":{"prepend":"first","append":"first"},"modifiers":{"@korri:test.foo/wrapper":{"enabled":true,"settings":{"a":1,"b":2},"config":{"append":"first"}}}}}}}).to_string();
    let mut library: serde_json::Value = serde_yaml::from_str(LIBRARY).unwrap();
    let game = &mut library["library"]["game"];
    game["env"] = json!({"REMOVE":null,"ADD":"final"});
    game["runners"] = json!({RUNNER:{"settings":{"b":3},"config":{"append":"last"},"modifiers":{"@korri:test.foo/wrapper":{"enabled":false,"settings":{"b":4},"config":{"append":"last"}}}}});
    let library = library.to_string();
    let snapshot = decode_config_documents(&device, &library).unwrap();
    let r = resolve_launch(&snapshot, &route(), None, None).unwrap();
    assert_eq!(r.env["REMOVE"], None);
    assert_eq!(r.env["KEEP"].as_deref(), Some("yes"));
    assert_eq!(
        serde_json::to_value(&r.runner.settings).unwrap(),
        json!({"a":1,"b":3})
    );
    assert_eq!(
        r.runner.config.as_ref().unwrap().prepend.as_deref(),
        Some("first")
    );
    assert_eq!(
        r.runner.config.as_ref().unwrap().append.as_deref(),
        Some("last")
    );
    let m = &r.modifiers["@korri:test.foo/wrapper"];
    assert_eq!(m.enabled, Some(false));
    assert_eq!(
        serde_json::to_value(&m.settings).unwrap(),
        json!({"a":1,"b":4})
    );
    assert_eq!(m.config.as_ref().unwrap().append.as_deref(), Some("last"));
    assert_eq!(
        r.hooks
            .before
            .iter()
            .map(|v| v.run.0.as_str())
            .collect::<Vec<_>>(),
        ["routine", "inline"]
    );
    assert_eq!(r.hooks.after[0].run.0, "cleanup");
}
#[test]
fn runner_choice_falls_back_and_skips_unselected_scope_values() {
    let device=format!("host: {{runner: '{RUNNER}', runners: {{'@korri:missing/main': {{env: {{BAD: wrong}}}}, '{RUNNER}': {{env: {{GOOD: selected}}}}}}}}\nsystems: {{gba: {{runner: '@korri:missing/system'}}}}");
    let library = LIBRARY.replace(
        "    title: Game",
        "    title: Game\n    runner: '@korri:missing/game'",
    );
    let snapshot = decode_config_documents(&device, &library).unwrap();
    let route = route();
    let (selected, notices) = launch::choose_runner(&snapshot, std::slice::from_ref(&route), None);
    assert_eq!(selected.as_deref(), Some(RUNNER));
    assert_eq!(notices.len(), 2);
    assert!(
        matches!(&notices[0],LaunchNotice::RunnerUnavailable {runner_id,place} if runner_id=="@korri:missing/game" && matches!(place.layer,LaunchLayer::Game(_)))
    );
    let resolved = resolve_launch(&snapshot, &route, None, None).unwrap();
    assert!(!resolved.env.contains_key("BAD"));
    assert_eq!(resolved.env["GOOD"].as_deref(), Some("selected"));
    let mut other = route.clone();
    other.runner_id = "@korri:other/main".into();
    let empty = decode_config_documents("{}", LIBRARY).unwrap();
    assert!(launch::choose_runner(&empty, &[route, other], None)
        .0
        .is_none());
}
#[test]
fn cpu_device_any_is_cpufreq_but_device_runner_is_session_and_gpu_inherits_device() {
    let library = LIBRARY
        .replace("cpu: {min: 20}", "cpu: {}")
        .replace("cpu: {max: 60}", "cpu: {}")
        .replace("gpu: {max: 80}", "gpu: {}");
    let config =
        decode_config_documents("host: {cpu: {max: 65}, gpu: {max: 80}}", &library).unwrap();
    let limits =
        session::SessionLimits::for_route(&config, &route(), "build".into(), None).unwrap();
    assert_eq!(limits.cpu.max, 100);
    assert_eq!(limits.gpu.max, 80);
    let config = decode_config_documents(
        &format!("host: {{cpu: {{max: 65}}, runners: {{'{RUNNER}': {{cpu: {{max: 40}}}}}}}}"),
        &library,
    )
    .unwrap();
    let limits =
        session::SessionLimits::for_route(&config, &route(), "build".into(), None).unwrap();
    assert_eq!(limits.cpu.max, 40);
    let config = decode_config_documents("{}", &library).unwrap();
    let mut facts = facts();
    facts.defaults.gpu.max = 55;
    let limits =
        session::SessionLimits::for_route(&config, &route(), "build".into(), Some(&facts)).unwrap();
    assert_eq!(limits.gpu.max, 55);
    assert_eq!(limits.cpu.max, 100);
}
#[test]
fn across_place_range_conflicts_move_only_the_less_specific_side() {
    for (min, max, profile, expected, adjusted) in [
        (80, 90, "max: 40", 40, "cpu.min"),
        (10, 40, "min: 80", 80, "cpu.max"),
    ] {
        let device = format!("host: {{cpu: {{min: {min}, max: {max}}}}}");
        let library = LIBRARY
            .replace("cpu: {min: 20}", "cpu: {}")
            .replace("max: 60", profile);
        let config = decode_config_documents(&device, &library).unwrap();
        let values = resolve_launch(&config, &route(), None, None)
            .unwrap()
            .values
            .values;
        assert_eq!(values["cpu.min"].value, expected);
        assert_eq!(values["cpu.max"].value, expected);
        assert!(values[adjusted].adjusted);
    }
}
#[test]
fn schema_rejects_removed_shapes_bad_ranges_unknown_routines_and_nonhost_governor() {
    for device in [
        "runners: {}",
        "families: {}",
        "modifiers: {}",
        "hooks: {}",
        "host: {argsAppend: []}",
        "host: {hooks: {trust-removable: true}}",
        "host: {preferences: {playerCount: 2}}",
        "host: {gpu: {governor: schedutil}}",
        "systems: {gba: {cpu: {governor: schedutil}}}",
        "host: {hooks: {use: [missing]}}",
        "host: {cpu: {max: 0}}",
        "host: {cpu: {min: 101}}",
        "host: {cpu: {min: 1.5}}",
        "host: {cpu: {min: null}}",
        "host: {cpu: {min: 90, max: 80}}",
        "host: {runners: {'@korri:test/runner': {runner: nope}}}",
    ] {
        assert!(
            decode_config_documents(device, LIBRARY).is_err(),
            "{device}"
        );
    }
    for library in [
        LIBRARY.replace("cpu: {min: 20}", "cpu: {governor: schedutil}"),
        LIBRARY.replace("profile: quiet", "profile: absent"),
    ] {
        assert!(decode_config_documents(DEVICE, &library).is_err());
    }
}
#[test]
fn atomic_set_clears_to_inherit_and_rejects_conflicts_without_mutation() {
    let root = root();
    let private = tempfile::tempdir().unwrap();
    let lock = Mutex::new(());
    let client = unavailable(root.path());
    let before = settings::runner_choice_revisions(root.path()).unwrap();
    let bytes = fs::read(root.path().join("catalog/library.yaml")).unwrap();
    let mut request = req(
        any(LaunchLayer::Game("game".into())),
        LaunchPath::CpuMax,
        Some(json!(10)),
        before.games.clone(),
    );
    assert!(matches!(
        set(root.path(), private.path(), &lock, &request, &client),
        Err(SettingsError::Invalid(_))
    ));
    assert_eq!(
        fs::read(root.path().join("catalog/library.yaml")).unwrap(),
        bytes
    );
    request.value = Some(json!(70));
    let after = set(root.path(), private.path(), &lock, &request, &client).unwrap();
    assert_eq!(before.device, after.device);
    assert_ne!(before.games, after.games);
    assert!(matches!(
        set(root.path(), private.path(), &lock, &request, &client),
        Err(SettingsError::Conflict)
    ));
    request.expected_revision = after.games;
    request.value = None;
    set(root.path(), private.path(), &lock, &request, &client).unwrap();
    assert!(settings::runner_choice_snapshot(root.path())
        .unwrap()
        .0
        .library["game"]
        .cpu
        .as_ref()
        .unwrap()
        .max
        .is_none());
}
#[test]
fn setters_write_every_layer_and_runner_place_to_the_correct_document() {
    let root = root();
    let private = tempfile::tempdir().unwrap();
    let lock = Mutex::new(());
    let client = unavailable(root.path());
    for layer in [
        LaunchLayer::Device,
        LaunchLayer::System("gba".into()),
        LaunchLayer::Game("game".into()),
        LaunchLayer::Release {
            game_id: "game".into(),
            release_id: "gba".into(),
        },
        LaunchLayer::Profile {
            game_id: "game".into(),
            profile_id: "quiet".into(),
        },
    ] {
        for scope in [
            LaunchRunnerScope::Any,
            LaunchRunnerScope::Family(FAMILY.into()),
            LaunchRunnerScope::Runner(RUNNER.into()),
        ] {
            let before = settings::runner_choice_revisions(root.path()).unwrap();
            let device = matches!(layer, LaunchLayer::Device | LaunchLayer::System(_));
            let revision = if device {
                before.device.clone()
            } else {
                before.games.clone()
            };
            let after = set(
                root.path(),
                private.path(),
                &lock,
                &req(
                    LaunchPlace {
                        layer: layer.clone(),
                        scope,
                    },
                    LaunchPath::GpuMin,
                    Some(json!(22)),
                    revision,
                ),
                &client,
            )
            .unwrap();
            assert_eq!(after.device == before.device, !device);
            assert_eq!(after.games == before.games, device);
        }
    }
    let snapshot = settings::runner_choice_snapshot(root.path()).unwrap().0;
    assert!(launch::cells(&snapshot, &route(), None).iter().all(|v| v
        .values
        .gpu
        .as_ref()
        .unwrap()
        .min
        == Some(22)));
}
#[test]
fn override_and_set_wire_refuse_every_file_only_kind_and_removed_rpc() {
    for key in [
        "env", "args", "cwd", "hooks", "routines", "config", "runner", "unknown",
    ] {
        assert!(
            serde_json::from_value::<LaunchOverride>(json!({key:{}})).is_err(),
            "{key}"
        );
    }
    for path in ["Env", "Args", "Cwd", "Hooks", "Config"] {
        assert!(serde_json::from_value::<LaunchSetRequest>(json!({"place":{"layer":{"_tag":"Device"},"scope":{"_tag":"Any"}},"path":{"_tag":path},"value":{},"expectedRevision":"rev"})).is_err());
    }
    assert!(serde_json::from_value::<crate::RpcRequest>(
        json!({"_tag":"app.local-games.runner.set","payload":{}})
    )
    .is_err());
    assert!(serde_json::from_value::<crate::SessionStartRequest>(
        json!({"gameId":"game","expectedLaunchId":"id","overrides":{}})
    )
    .is_err());
    let config = decode_config_documents(DEVICE, LIBRARY).unwrap();
    let one: LaunchOverride =
        serde_json::from_value(json!({"cpu":{"max":45},"plugin":{RUNNER:{"speed":2}}})).unwrap();
    let resolved = resolve_launch(&config, &route(), Some(&one), None).unwrap();
    assert_eq!(resolved.limits.cpu.max.value, 45);
    assert_eq!(
        serde_json::to_value(&resolved.runner.settings["plugin"]).unwrap(),
        json!({"speed": 2})
    );
    // A prepare may carry the same values (ADR 0066); nothing else is added.
    assert!(serde_json::from_value::<crate::SessionPrepareRequest>(
        json!({"gameId":"game","launch":{"cpu":{"max":45}}})
    )
    .is_ok());
}
#[test]
fn runner_property_validation_uses_schema_type_enum_and_range() {
    let schema = json!({"type":"integer","minimum":1,"maximum":4});
    assert!(store::validate_property(&schema, &json!(2)).is_ok());
    for v in [json!(0), json!(5), json!(1.5), json!("2")] {
        assert!(store::validate_property(&schema, &v).is_err());
    }
    assert!(
        store::validate_property(&json!({"type":"string","enum":["a","b"]}), &json!("c")).is_err()
    );
}
pub(super) fn server(
    root: &std::path::Path,
    replies: Vec<serde_json::Value>,
) -> (helper::Client, thread::JoinHandle<Vec<serde_json::Value>>) {
    let socket = root.join("limits.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let handle = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                stream.write_all(format!("{reply}\n").as_bytes()).unwrap();
                serde_json::from_str(&line).unwrap()
            })
            .collect()
    });
    (helper::Client { socket }, handle)
}
#[test]
fn defaults_are_not_authored_and_apply_device_does_not_use_session_cpu() {
    let root = tempfile::tempdir().unwrap();
    settings::runner_choice_snapshot(root.path()).unwrap();
    let describe = json!({"_tag":"Ok","payload":facts()});
    let (client, handle) = server(
        root.path(),
        vec![
            describe.clone(),
            describe,
            json!({"_tag":"Ok","payload":{}}),
        ],
    );
    let snapshot = snapshot(root.path(), None, None, &client).unwrap();
    assert_eq!(snapshot.resolved.values["cpu.max"].value, 61);
    assert!(matches!(
        snapshot.resolved.values["cpu.max"].source,
        Some(LaunchSource::DeviceDefault)
    ));
    assert!(snapshot.places[0].body.get("cpu").is_none());
    resolution::apply_device(root.path(), &client).unwrap();
    let requests = handle.join().unwrap();
    assert_eq!(
        requests[2],
        json!({"_tag":"ApplyDevice","payload":{"cpu":{"min":0,"max":61},"gpu":{"min":0,"max":100},"governor":"schedutil"}})
    );
    let snapshot = super::snapshot(root.path(), None, None, &unavailable(root.path())).unwrap();
    assert!(snapshot.device_facts.is_none());
    assert_eq!(snapshot.resolved.values["cpu.max"].value, 100);
}
#[test]
fn helper_apply_end_and_warning_use_the_actual_socket_protocol() {
    let root = tempfile::tempdir().unwrap();
    let (client, handle) = server(
        root.path(),
        vec![
            json!({"_tag":"Ok","payload":{}}),
            json!({"_tag":"Ok","payload":{}}),
            json!({"_tag":"Err","payload":{"message":"write refused"}}),
        ],
    );
    let limits = session::SessionLimits {
        cpu: LaunchPercentRange { min: 0, max: 40 },
        gpu: LaunchPercentRange { min: 20, max: 80 },
        governor: None,
        runner_id: RUNNER.into(),
        build: "build".into(),
    };
    let id = "0123456789abcdef0123456789abcdef";
    assert!(limits.apply(&client, id).is_none());
    client.end_session(&session::unit(id)).unwrap();
    assert!(limits
        .apply(&client, id)
        .unwrap()
        .message
        .contains("write refused"));
    let requests = handle.join().unwrap();
    assert_eq!(requests[0]["_tag"], "ApplySession");
    assert_eq!(requests[0]["payload"]["cpu"]["max"], 40);
    assert_eq!(requests[1]["_tag"], "EndSession");
    assert!(limits.apply(&unavailable(root.path()), id).is_some());
}
#[test]
fn shell_and_owner_authority_cover_set_and_profile_rpcs() {
    use crate::{
        authorization::{self, AuthorizationContext, Principal},
        RpcRequest,
    };
    for (tag, payload) in [
        ("app.launch-settings.snapshot", json!({})),
        (
            "app.launch-settings.set",
            json!({"place":{"layer":{"_tag":"Device"},"scope":{"_tag":"Any"}},"path":{"_tag":"CpuMax"},"value":60,"expectedRevision":"rev"}),
        ),
        (
            "app.launch-settings.profile.save",
            json!({"gameId":"game","title":"Quiet","expectedRevision":"rev"}),
        ),
        (
            "app.launch-settings.profile.remove",
            json!({"gameId":"game","profileId":"quiet","expectedRevision":"rev"}),
        ),
        (
            "app.launch-settings.profile.select",
            json!({"gameId":"game","expectedRevision":"rev"}),
        ),
    ] {
        let request: RpcRequest =
            serde_json::from_value(json!({"_tag":tag,"payload":payload})).unwrap();
        assert_eq!(
            authorization::policy_for(&request),
            authorization::PeerPolicy::OwnerDeviceOnly
        );
        assert!(
            authorization::authorize(&AuthorizationContext::LocalSurfaceHost, &request).is_ok()
        );
        assert!(authorization::authorize(
            &AuthorizationContext::Peer(Principal::Unknown {
                device_public_key: "peer".into()
            }),
            &request
        )
        .is_err());
        assert_eq!(
            authorization::is_security_mutation(&request),
            tag != "app.launch-settings.snapshot"
        );
    }
}

#[test]
fn launch_settings_profile_create_rename_select_remove_and_remembered_pick() {
    let root = root();
    let private = tempfile::tempdir().unwrap();
    let lock = Mutex::new(());
    let mut revision = settings::runner_choice_revisions(root.path())
        .unwrap()
        .games;
    for _ in 0..2 {
        revision = save_profile(
            root.path(),
            private.path(),
            &lock,
            &LaunchProfileSaveRequest {
                game_id: "game".into(),
                profile_id: None,
                title: "  My Quiet  ".into(),
                expected_revision: revision,
                holder: None,
            },
        )
        .unwrap()
        .games;
    }
    let snap = settings::runner_choice_snapshot(root.path()).unwrap().0;
    assert!(snap.library["game"].profiles.contains_key("my-quiet"));
    assert!(snap.library["game"].profiles.contains_key("my-quiet-2"));
    revision = select_profile(
        root.path(),
        private.path(),
        &lock,
        &LaunchProfileSelectRequest {
            game_id: "game".into(),
            profile_id: Some("my-quiet".into()),
            expected_revision: revision,
            holder: None,
        },
    )
    .unwrap()
    .games;
    revision = save_profile(
        root.path(),
        private.path(),
        &lock,
        &LaunchProfileSaveRequest {
            game_id: "game".into(),
            profile_id: Some("my-quiet".into()),
            title: "Renamed".into(),
            expected_revision: revision,
            holder: None,
        },
    )
    .unwrap()
    .games;
    let snap = settings::runner_choice_snapshot(root.path()).unwrap().0;
    assert_eq!(snap.library["game"].profile.as_ref().unwrap().0, "my-quiet");
    assert_eq!(snap.library["game"].profiles["my-quiet"].title.0, "Renamed");
    let req = LaunchProfileRemoveRequest {
        game_id: "game".into(),
        profile_id: "my-quiet".into(),
        expected_revision: revision,
        holder: None,
    };
    revision = remove_profile(root.path(), private.path(), &lock, &req)
        .unwrap()
        .games;
    assert!(matches!(
        remove_profile(root.path(), private.path(), &lock, &req),
        Err(SettingsError::Conflict)
    ));
    let snap = settings::runner_choice_snapshot(root.path()).unwrap().0;
    assert!(snap.library["game"].profile.is_none());
    assert!(!snap.library["game"].profiles.contains_key("my-quiet"));
    assert!(select_profile(
        root.path(),
        private.path(),
        &lock,
        &LaunchProfileSelectRequest {
            game_id: "game".into(),
            profile_id: Some("absent".into()),
            expected_revision: revision.clone(),
            holder: None
        }
    )
    .is_err());
    select_profile(
        root.path(),
        private.path(),
        &lock,
        &LaunchProfileSelectRequest {
            game_id: "game".into(),
            profile_id: None,
            expected_revision: revision,
            holder: None,
        },
    )
    .unwrap();
}

#[test]
fn launch_settings_pending_publication_blocks_every_mutation_without_rewriting_files() {
    let root = root();
    let private = tempfile::tempdir().unwrap();
    let lock = Mutex::new(());
    let client = unavailable(root.path());
    let before = settings::runner_choice_revisions(root.path()).unwrap();
    let device = fs::read_to_string(root.path().join("device.yaml")).unwrap();
    let library = fs::read_to_string(root.path().join("catalog/library.yaml")).unwrap();
    let journal = private.path().join("game-discovery");
    fs::create_dir(&journal).unwrap();
    fs::write(journal.join("repair.json"),json!({"pending_write":{"expected":{"device":device,"library":library},"candidate":{"device":"{}","library":"{}"},"ownership":{}}}).to_string()).unwrap();
    assert!(matches!(
        set(
            root.path(),
            private.path(),
            &lock,
            &LaunchSetRequest {
                clear: false,
                place: any(LaunchLayer::Game("game".into())),
                path: LaunchPath::CpuMax,
                value: Some(json!(50)),
                expected_revision: before.games.clone(),
                holder: None
            },
            &client
        ),
        Err(SettingsError::Conflict)
    ));
    assert!(matches!(
        save_profile(
            root.path(),
            private.path(),
            &lock,
            &LaunchProfileSaveRequest {
                game_id: "game".into(),
                profile_id: None,
                title: "Quiet 2".into(),
                expected_revision: before.games.clone(),
                holder: None
            }
        ),
        Err(SettingsError::Conflict)
    ));
    assert!(matches!(
        remove_profile(
            root.path(),
            private.path(),
            &lock,
            &LaunchProfileRemoveRequest {
                game_id: "game".into(),
                profile_id: "quiet".into(),
                expected_revision: before.games.clone(),
                holder: None
            }
        ),
        Err(SettingsError::Conflict)
    ));
    assert!(matches!(
        select_profile(
            root.path(),
            private.path(),
            &lock,
            &LaunchProfileSelectRequest {
                game_id: "game".into(),
                profile_id: None,
                expected_revision: before.games,
                holder: None
            }
        ),
        Err(SettingsError::Conflict)
    ));
    assert_eq!(
        fs::read_to_string(root.path().join("device.yaml")).unwrap(),
        device
    );
    assert_eq!(
        fs::read_to_string(root.path().join("catalog/library.yaml")).unwrap(),
        library
    );
}

#[test]
fn every_flattened_record_and_routine_step_rejects_and_names_unknown_keys() {
    let records = [
        (
            "host: {cpu-maxx: 3}".to_string(),
            LIBRARY.to_string(),
            "cpu-maxx",
        ),
        (
            "systems: {gba: {runer: bad}}".to_string(),
            LIBRARY.to_string(),
            "runer",
        ),
        (
            "{}".into(),
            LIBRARY.replace("title: Game", "title: Game\n    runer: bad"),
            "runer",
        ),
        (
            "{}".into(),
            LIBRARY.replace("id: gba,", "id: gba, cpu-maxx: 3,"),
            "cpu-maxx",
        ),
        (
            "{}".into(),
            LIBRARY.replace("title: Quiet,", "title: Quiet, runer: bad,"),
            "runer",
        ),
        (
            format!("host: {{families: {{'{FAMILY}': {{cpu-maxx: 3}}}}}}"),
            LIBRARY.into(),
            "cpu-maxx",
        ),
        (
            format!("host: {{runners: {{'{RUNNER}': {{runer: bad}}}}}}"),
            LIBRARY.into(),
            "runer",
        ),
        (
            "routines: {check: {before: [{run: 'true', runer: bad}]}}".into(),
            LIBRARY.into(),
            "runer",
        ),
    ];
    for (device, library, key) in records {
        let error = decode_config_documents(&device, &library)
            .unwrap_err()
            .to_string();
        assert!(error.contains(key), "{device} {library}: {error}");
    }
    // Every flattened kind also accepts a real value, not just unknown-key errors.
    decode_config_documents(DEVICE, LIBRARY).unwrap();
}

#[test]
fn every_record_accepts_all_approved_place_fields_including_the_host_hook_fixture() {
    let body = json!({"cpu":{"min":25,"max":75},"gpu":{"min":10,"max":80},"env":{"LAYER":"plan-value","SHARED":"plan-wins","REMOVED":null,"KORRI_PROFILE_ID":"forged"},"args":{"prepend":["--before"],"append":["--after"]},"hooks":{"before":[{"run":"true","name":"before","timeout":4,"on-failure":"warn"}],"after":[{"run":"true","name":"after","timeout":5}]},"modifiers":{"@korri:test.foo/wrapper":{"enabled":true,"settings":{"pluginCamelCase":true},"config":{"append":"native"}}}});
    for kind in [
        "host", "system", "game", "release", "profile", "family", "runner",
    ] {
        let mut device = json!({});
        let mut library: serde_json::Value = serde_yaml::from_str(LIBRARY).unwrap();
        let target = match kind {
            "host" => &mut device["host"],
            "system" => &mut device["systems"]["gba"],
            "game" => &mut library["library"]["game"],
            "release" => &mut library["library"]["game"]["releases"][0],
            "profile" => &mut library["library"]["game"]["profiles"]["quiet"],
            "family" => &mut device["host"]["families"][FAMILY],
            _ => &mut device["host"]["runners"][RUNNER],
        };
        if !target.is_object() {
            *target = json!({});
        }
        target
            .as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());
        if kind == "family" || kind == "runner" {
            target["settings"] = json!({"pluginOwnedKey":true});
            target["config"] = json!({"prepend":"native","append":"native","replace":"native"});
        }
        decode_config_documents(&device.to_string(), &library.to_string())
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
    }
    decode_config_documents("routines: {check: {before: [{run: 'true', name: before, timeout: 4, on-failure: warn}], after: [{run: 'true', name: after, timeout: 5}]}}",LIBRARY).unwrap();
}

/// ADR 0100 amendment (2026-12-08): the working folder is a release
/// program's `paths.cwd`; no place of the cascade sets it.
#[test]
fn no_place_of_the_cascade_takes_a_working_folder() {
    for kind in [
        "host", "system", "game", "release", "profile", "family", "runner",
    ] {
        let mut device = json!({});
        let mut library: serde_json::Value = serde_yaml::from_str(LIBRARY).unwrap();
        let target = match kind {
            "host" => &mut device["host"],
            "system" => &mut device["systems"]["gba"],
            "game" => &mut library["library"]["game"],
            "release" => &mut library["library"]["game"]["releases"][0],
            "profile" => &mut library["library"]["game"]["profiles"]["quiet"],
            "family" => &mut device["host"]["families"][FAMILY],
            _ => &mut device["host"]["runners"][RUNNER],
        };
        if !target.is_object() {
            *target = json!({});
        }
        target["cwd"] = json!("/tmp");
        let error = decode_config_documents(&device.to_string(), &library.to_string())
            .expect_err(kind)
            .to_string();
        assert!(error.contains("cwd"), "{kind}: {error}");
    }
}

#[test]
fn concatenated_values_preserve_each_place_and_routine_part_without_an_overall_source() {
    let device="routines: {setup: {before: [{run: routine-before}], after: [{run: routine-after}]}}\nhost: {args: {prepend: [device], append: [device-end]}, hooks: {use: [setup], before: [{run: inline-before}], after: [{run: inline-after}]}}";
    let library=LIBRARY.replace("    title: Game","    title: Game\n    args: {prepend: [game], append: [game-end]}\n    hooks: {use: [setup], before: [{run: game-before}], after: [{run: game-after}]}");
    let config = decode_config_documents(device, &library).unwrap();
    let resolved = resolve_launch(&config, &route(), None, None).unwrap();
    for key in ["args.prepend", "args.append", "hooks.before", "hooks.after"] {
        let value = &resolved.values.values[key];
        assert!(value.source.is_none(), "{key}");
        let contributions = value.contributions.as_ref().unwrap();
        let flattened: Vec<_> = contributions
            .iter()
            .flat_map(|c| c.value.as_array().unwrap().clone())
            .collect();
        assert_eq!(serde_json::Value::Array(flattened), value.value);
        let wire = serde_json::to_value(value).unwrap();
        assert!(wire.get("source").is_none());
    }
    let args = resolved.values.values["args.prepend"]
        .contributions
        .as_ref()
        .unwrap();
    assert_eq!(args.len(), 2);
    assert_eq!(args[0].value, json!(["device"]));
    assert_eq!(args[1].value, json!(["game"]));
    assert!(args.iter().all(|c| c.routine.is_none()));
    for key in ["hooks.before", "hooks.after"] {
        let parts = resolved.values.values[key].contributions.as_ref().unwrap();
        assert_eq!(parts.len(), 4);
        assert_eq!(
            parts
                .iter()
                .map(|c| c.routine.as_deref())
                .collect::<Vec<_>>(),
            [Some("setup"), None, Some("setup"), None]
        );
        assert!(matches!(
            &parts[0].source,
            LaunchSource::Place(LaunchPlace {
                layer: LaunchLayer::Device,
                scope: LaunchRunnerScope::Any
            })
        ));
        assert!(
            matches!(&parts[2].source,LaunchSource::Place(LaunchPlace {layer:LaunchLayer::Game(id),scope:LaunchRunnerScope::Any}) if id=="game")
        );
    }
    assert!(resolved.values.values["cpu.max"].source.is_some());
    assert!(resolved.values.values["cpu.max"].contributions.is_none());
}

#[test]
fn system_places_without_game_match_the_existing_system_write_boundary() {
    let root = root();
    let private = tempfile::tempdir().unwrap();
    // gba is both authored and referenced; nes is only authored; snes is only referenced.
    fs::write(
        root.path().join("device.yaml"),
        DEVICE.replace("systems: {gba:", "systems: {nes: {gpu: {max: 80}}, gba:"),
    )
    .unwrap();
    fs::write(
        root.path().join("catalog/library.yaml"),
        format!("{LIBRARY}  other:\n    releases: [{{id: snes, system: snes}}]\n"),
    )
    .unwrap();
    let client = unavailable(root.path());
    let before = snapshot(root.path(), None, None, &client).unwrap();
    let systems: Vec<_> = before
        .places
        .iter()
        .filter_map(|p| match &p.place.layer {
            LaunchLayer::System(id) => Some((id.as_str(), &p.body)),
            _ => None,
        })
        .collect();
    assert_eq!(systems.len(), 3);
    assert_eq!(systems[0].0, "gba");
    assert_eq!(systems[0].1["cpu"]["max"], 85);
    assert_eq!(systems[1].0, "nes");
    assert_eq!(systems[1].1["gpu"]["max"], 80);
    assert_eq!(systems[2].0, "snes");
    assert!(systems[2].1.get("cpu").is_none());
    assert!(before
        .places
        .iter()
        .all(|p| matches!(p.place.layer, LaunchLayer::Device | LaunchLayer::System(_))));
    // No representative game or hypothetical system route changes resolution.
    assert_eq!(before.resolved.values["cpu.max"].value, 95);
    let lock = Mutex::new(());
    let change = req(
        any(LaunchLayer::System("snes".into())),
        LaunchPath::CpuMax,
        Some(json!(70)),
        before.revisions.device,
    );
    set(root.path(), private.path(), &lock, &change, &client).unwrap();
    let after = snapshot(root.path(), None, None, &client).unwrap();
    let place = after
        .places
        .iter()
        .find(|p| p.place == change.place)
        .unwrap();
    assert_eq!(place.body["cpu"]["max"], 70);
    assert_eq!(after.resolved.values["cpu.max"].value, 95);
}

#[test]
fn nested_settings_fold_per_leaf_clear_lower_values_and_skip_dotted_names() {
    let device = json!({"host":{"families":{FAMILY:{"settings":{"video":{"fps":60,"codec":"h264","resolution":{"width":640,"height":480}}}}},"runners":{RUNNER:{"settings":{"video":{"fps":30,"bad.name":4}}}},"services":{resolution::SUNSHINE:{"settings":{"video":{"max-bitrate-kbps":3000}}}}},"systems":{"gba":{"runners":{RUNNER:{"settings":{"video":{"codec":null}}}},"services":{resolution::SUNSHINE:{"settings":{"logging":{"level":"info"}}}}}}});
    let library = json!({"library":{"game":{"releases":[{"id":"gba","system":"gba","identity":{"kind":"provider","value":"@korri:content/one"}}],"runners":{RUNNER:{"settings":{"video":{"fps":null,"resolution":{"width":854}}}}},"profiles":{"quiet":{"title":"Quiet","services":{resolution::SUNSHINE:{"settings":{"video":{"max-bitrate-kbps":5000}}}}}},"profile":"quiet"}}});
    let snapshot = decode_config_documents(&device.to_string(), &library.to_string()).unwrap();
    let resolved = resolve_launch(&snapshot, &route(), None, None).unwrap();
    assert_eq!(
        serde_json::to_value(resolved.runner.settings).unwrap(),
        json!({"video":{"resolution":{"width":854,"height":480}}})
    );
    assert!(!resolved.values.values.contains_key("settings.video.fps"));
    assert!(!resolved.values.values.contains_key("settings.video.codec"));
    assert_eq!(
        serde_json::to_value(&resolved.services[resolution::SUNSHINE].settings).unwrap(),
        json!({"video":{"max-bitrate-kbps":5000},"logging":{"level":"info"}})
    );
    assert!(
        matches!(&resolved.notices[0], LaunchNotice::SettingSkipped {path: LaunchPath::Setting {key}, ..} if key=="video.bad.name")
    );
    let mut override_body: crate::config::place::PlaceBody =
        serde_json::from_value(json!({"runners":{RUNNER:{"settings":{"video":null}}}})).unwrap();
    let mut config = snapshot;
    config.library.get_mut("game").unwrap().runners = std::mem::take(&mut override_body.runners);
    let resolved = resolve_launch(&config, &route(), None, None).unwrap();
    assert!(resolved.notices.iter().any(|n|matches!(n,LaunchNotice::SettingSkipped {message,..} if message.contains("only a setting leaf"))));
    assert_eq!(
        serde_json::to_value(resolved.runner.settings).unwrap()["video"]["fps"],
        30
    );
}

#[test]
fn invalid_yaml_setting_leaves_load_and_never_reach_plugins_in_any_place_kind() {
    for value in ["[1, 2]", ".nan", "{[bad, key]: value}"] {
        let service = resolution::SUNSHINE;
        let device = format!("host:\n  runners:\n    '{RUNNER}':\n      settings:\n        video:\n          bad: {value}\n          fps: 30\n      modifiers:\n        '@korri:test/wrapper':\n          settings:\n            video:\n              bad: {value}\n  services:\n    '{service}':\n      settings:\n        video:\n          bad: {value}\n");
        let config = decode_config_documents(&device, LIBRARY).unwrap();
        let resolved = resolve_launch(&config, &route(), None, None).unwrap();
        assert_eq!(resolved.notices.len(), 3, "{value}");
        assert!(resolved.notices.iter().all(|n|matches!(n,LaunchNotice::SettingSkipped {path:LaunchPath::Setting {key},runner_id:Some(id),..} if key=="video.bad" && id==RUNNER) || matches!(n,LaunchNotice::SettingSkipped {path:LaunchPath::ModifierSetting {key,..} | LaunchPath::ServiceSetting {key,..}, runner_id:None,..} if key=="video.bad")));
        assert_eq!(
            serde_json::to_value(&resolved.runner.settings).unwrap(),
            json!({"video":{"fps":30}})
        );
        assert!(resolved.modifiers["@korri:test/wrapper"]
            .settings
            .is_empty());
        assert!(resolved.services[resolution::SUNSHINE].settings.is_empty());
        serde_json::to_value(&config).unwrap();
    }
}

#[test]
fn the_sandbox_modifier_is_the_bubblewrap_switch_and_the_most_specific_place_wins() {
    // ADR 0015, owner decision 2026-12-08: the switch is `@korri:sandbox`'s
    // `enabled`, at any place and runner scope. The `bubblewrap` key is gone.
    let none = decode_config_documents(DEVICE, LIBRARY).unwrap();
    let resolved = resolve_launch(&none, &route(), None, None).unwrap();
    assert_eq!(resolved.bubblewrap, None);

    let device = format!(
        "host: {{modifiers: {{'@korri:sandbox': {{enabled: false}}}}, runners: {{'{RUNNER}': {{modifiers: {{'@korri:sandbox/default': {{enabled: true}}}}}}}}}}\nsystems: {{gba: {{modifiers: {{'@korri:sandbox': {{enabled: false}}}}}}}}\n"
    );
    let snapshot = decode_config_documents(&device, LIBRARY).unwrap();
    let resolved = resolve_launch(&snapshot, &route(), None, None).unwrap();
    // The device's runner scope is more specific than the system's any scope.
    assert_eq!(resolved.bubblewrap, Some(true));
    let value = &resolved.values.values["modifiers.@korri:sandbox/default.enabled"];
    assert_eq!(value.value, json!(true));
    assert!(
        matches!(&value.source, Some(LaunchSource::Place(LaunchPlace {layer: LaunchLayer::Device, scope: LaunchRunnerScope::Runner(id)})) if id == RUNNER)
    );

    let mut library: serde_json::Value = serde_yaml::from_str(LIBRARY).unwrap();
    let game = &mut library["library"]["game"];
    game["families"] = json!({FAMILY: {"modifiers": {"@korri:sandbox": {"enabled": true}}}});
    game["releases"][0]["modifiers"] = json!({"@korri:sandbox": {"enabled": true}});
    game["profiles"]["quiet"]["modifiers"] = json!({"@korri:sandbox": {"enabled": false}});
    let snapshot = decode_config_documents(&device, &library.to_string()).unwrap();
    let resolved = resolve_launch(&snapshot, &route(), None, None).unwrap();
    assert_eq!(resolved.bubblewrap, Some(false));

    for bad in [
        "host: {bubblewrap: {enabled: false}}\n",
        "host: {runners: {'@korri:test/runner': {bubblewrap: {enabled: false}}}}\n",
        "host: {modifiers: {'@korri:sandbox': {enabled: 1}}}\n",
        // One contribution, two keys.
        "host: {modifiers: {'@korri:sandbox': {}, '@korri:sandbox/default': {}}}\n",
    ] {
        assert!(decode_config_documents(bad, LIBRARY).is_err(), "{bad}");
    }
}

/// Owner decision 2026-12-08: a game in catalog/library.yaml sets a modifier
/// directly. The cascade is device < device runner < game < game runner.
#[test]
fn a_game_sets_a_modifier_between_the_device_runner_and_the_game_runner() {
    let enabled = |device: &str, game: &str| {
        let library = format!("library:\n  game:\n    title: Game\n{game}    releases: [{{id: gba, system: gba, identity: {{kind: provider, value: '@korri:content/one'}}}}]\n");
        let snapshot = decode_config_documents(device, &library).unwrap();
        let resolved = resolve_launch(&snapshot, &route(), None, None).unwrap();
        resolved.modifiers["@korri:gamescope/default"].enabled
    };
    let device = format!("host: {{modifiers: {{'@korri:gamescope': {{enabled: true}}}}, runners: {{'{RUNNER}': {{modifiers: {{'@korri:gamescope': {{enabled: false}}}}}}}}}}\n");
    assert_eq!(enabled(&device, ""), Some(false));
    let game = "    modifiers: {'@korri:gamescope': {enabled: true}}\n";
    assert_eq!(enabled(&device, game), Some(true));
    let game_runner = format!("{game}    runners: {{'{RUNNER}': {{modifiers: {{'@korri:gamescope/default': {{enabled: false}}}}}}}}\n");
    assert_eq!(enabled(&device, &game_runner), Some(false));
}

/// Owner decision 2026-12-08: the bare plugin id names the `default` runner
/// in a runner scope and in a runner choice.
#[test]
fn a_bare_plugin_id_names_the_default_runner() {
    let library = "library:\n  game:\n    title: Game\n    runner: '@korri:test'\n    runners: {'@korri:test': {env: {SCOPED: 'yes'}}}\n    releases: [{id: gba, system: gba, identity: {kind: provider, value: '@korri:content/one'}}]\n";
    let snapshot = decode_config_documents("{}\n", library).unwrap();
    let game = &snapshot.library["game"].place;
    assert_eq!(game.runner.as_ref().unwrap().0, "@korri:test/default");
    let mut route = route();
    route.runner_id = "@korri:test/default".into();
    let resolved = resolve_launch(&snapshot, &route, None, None).unwrap();
    assert_eq!(resolved.env["SCOPED"].as_deref(), Some("yes"));
    assert!(decode_config_documents(
        "host: {runners: {'@korri:test': {}, '@korri:test/default': {}}}\n",
        library
    )
    .is_err());
}

/// Owner decision 2026-12-08: korrid writes a `default` contribution by its
/// bare plugin id, and keeps a key the file already has in either spelling.
#[test]
fn a_write_names_the_default_contribution_by_its_plugin_id() {
    let root = root();
    let private = tempfile::tempdir().unwrap();
    let lock = Mutex::new(());
    let client = unavailable(root.path());
    let write = |place: LaunchPlace, path: LaunchPath, value: serde_json::Value| {
        let revisions = settings::runner_choice_revisions(root.path()).unwrap();
        let revision = match place.layer {
            LaunchLayer::Device => revisions.device,
            _ => revisions.games,
        };
        let request = req(place, path, Some(value), revision);
        store::set_with_registry(root.path(), private.path(), &lock, &request, &client, None)
            .unwrap();
    };
    let gamescope = || LaunchPath::ModifierEnabled {
        id: "@korri:gamescope/default".into(),
    };
    write(any(LaunchLayer::Device), gamescope(), json!(true));
    let scoped = LaunchPlace {
        layer: LaunchLayer::Game("game".into()),
        scope: LaunchRunnerScope::Runner("@korri:test/default".into()),
    };
    write(scoped, gamescope(), json!(false));
    write(
        any(LaunchLayer::Game("game".into())),
        LaunchPath::Runner,
        json!("@korri:test/default"),
    );
    let device: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(root.path().join("device.yaml")).unwrap())
            .unwrap();
    assert_eq!(
        device["host"]["modifiers"]["@korri:gamescope"]["enabled"],
        true
    );
    let library: serde_yaml::Value = serde_yaml::from_str(
        &fs::read_to_string(root.path().join("catalog/library.yaml")).unwrap(),
    )
    .unwrap();
    let game = &library["library"]["game"];
    assert_eq!(game["runner"], "@korri:test");
    assert_eq!(
        game["runners"]["@korri:test"]["modifiers"]["@korri:gamescope"]["enabled"],
        false
    );

    // A key already spelled in full stays the record's one key.
    fs::write(
        root.path().join("device.yaml"),
        "host: {modifiers: {'@korri:gamescope/default': {enabled: true}}}\n",
    )
    .unwrap();
    write(any(LaunchLayer::Device), gamescope(), json!(false));
    let device = fs::read_to_string(root.path().join("device.yaml")).unwrap();
    let snapshot = decode_config_documents(&device, LIBRARY).unwrap();
    let host = snapshot.host.unwrap();
    assert_eq!(host.place.modifiers.len(), 1, "{device}");
    assert_eq!(
        host.place.modifiers["@korri:gamescope/default"].enabled,
        Some(false)
    );
}
