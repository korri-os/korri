//! Run the shipped Steam source through the same QuickJS harness as PPSSPP.
use korrid::{
    plugin::{load_plugin_source, PluginRegistry},
    script::{call_plugin_operation_ts, LAUNCH_PREPARE},
};

const STEAM_PLUGIN: &str = include_str!("fixtures/first-party/steam/plugin.ts");

fn input() -> serde_json::Value {
    serde_json::json!({
        "runnerId": "@korri:steam/steam",
        "program": "/nix/store/exact-steam/bin/steam-session",
        "ref": "401710",
        "accountRoot": "/storage/korri/users/f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        "cacheRoot": "/storage/korri/cache",
        "files": {
            "steam/steam-session": "/nix/store/exact-steam/bin/steam-session",
            "@korri:fex/fex/config": "/nix/store/exact-fex-config/share/fex-emu",
        },
        "artifacts": {
            "@korri:fex/rootfs": "/storage/korri/cache/fex/rootfs/archlinux-2026-01-08-mesa-26.1.2",
            "@korri:proton/cachyos": "/storage/korri/cache/proton/cachyos/11.0-20260601-slr-arm64",
        },
        "overrides": {"settings": {}},
    })
}

#[test]
fn steam_declares_only_its_system_and_native_session_runner() {
    let plugin = load_plugin_source("@korri", STEAM_PLUGIN).unwrap();
    let registry = PluginRegistry::new(
        vec![
            plugin,
            load_plugin_source("@korri", include_str!("fixtures/first-party/fex/plugin.ts"))
                .unwrap(),
            load_plugin_source(
                "@korri",
                include_str!("fixtures/first-party/proton/plugin.ts"),
            )
            .unwrap(),
        ],
        [
            "@korri:steam".into(),
            "@korri:fex".into(),
            "@korri:proton".into(),
        ],
    )
    .unwrap();
    let runner = &registry.runners()["@korri:steam/steam"];
    assert_eq!(runner.program.as_deref(), Some("steam/steam-session"));
    assert_eq!(
        runner.systems.as_deref(),
        Some(["steam".to_string()].as_slice())
    );
    assert_eq!(
        runner.artifacts,
        ["@korri:fex/rootfs", "@korri:proton/cachyos"]
    );
    assert!(runner.family.is_none());
    assert!(runner.core.is_none());
    assert_eq!(registry.systems().len(), 1);
    assert!(
        registry
            .content_rules("steam")
            .unwrap()
            .extensions
            .is_empty(),
        "no discovery extensions"
    );
    assert!(registry.session_controls().is_empty());
}

#[test]
fn steam_prepares_the_session_command_ref_and_account_home_without_a_file() {
    let result =
        call_plugin_operation_ts(STEAM_PLUGIN, LAUNCH_PREPARE, &input().to_string()).unwrap();
    let plan: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(
        plan,
        serde_json::json!({
            "command": "/nix/store/exact-steam/bin/steam-session",
            "args": ["401710"],
            "env": {
                "STEAM_HOME": "/storage/korri/users/f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9/steam",
                "KORRI_FEX_ROOTFS": "/storage/korri/cache/fex/rootfs/archlinux-2026-01-08-mesa-26.1.2",
                "KORRI_FEX_CONFIG": "/nix/store/exact-fex-config/share/fex-emu",
                "KORRI_PROTON_CACHYOS": "/storage/korri/cache/proton/cachyos/11.0-20260601-slr-arm64",
            },
            "directories": ["/storage/korri/users/f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9/steam"],
            "envUnset": [],
        })
    );
}

#[test]
fn steam_refuses_a_missing_or_empty_provider_ref() {
    for reference in [None, Some(serde_json::json!(""))] {
        let mut input = input();
        input.as_object_mut().unwrap().remove("ref");
        if let Some(reference) = reference {
            input["ref"] = reference;
        }
        assert!(
            call_plugin_operation_ts(STEAM_PLUGIN, LAUNCH_PREPARE, &input.to_string()).is_err()
        );
    }
}

#[test]
fn steam_refuses_without_ready_artifacts_or_the_required_configuration_file() {
    // Without the FEX rootfs (an x86_64 device, ADR 0052) the session needs
    // no FEX: only the config beside a supplied rootfs and Proton are required.
    for (map, key) in [
        ("files", "@korri:fex/fex/config"),
        ("artifacts", "@korri:proton/cachyos"),
    ] {
        let mut input = input();
        input[map].as_object_mut().unwrap().remove(key);
        assert!(
            call_plugin_operation_ts(STEAM_PLUGIN, LAUNCH_PREPARE, &input.to_string()).is_err(),
            "{key}"
        );
    }
}

#[test]
fn steam_refuses_settings_and_raw_config_it_cannot_apply() {
    // korrid skips settings that settings.validate refused (ADR 0037); a raw
    // config override is refused here.
    for overrides in [
        serde_json::json!({"config": {"append": "anything"}}),
        serde_json::json!({"config": {}}),
    ] {
        let mut input = input();
        input["overrides"] = overrides;
        assert!(
            call_plugin_operation_ts(STEAM_PLUGIN, LAUNCH_PREPARE, &input.to_string()).is_err()
        );
    }
}
