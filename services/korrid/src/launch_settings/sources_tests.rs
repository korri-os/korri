//! A source plugin's settings: listed for the device editor, written at the
//! device place into the runner bucket, refused elsewhere, and read back as
//! the handlers' `settings.plugin`.
use super::*;
use crate::config::settings;
use serde_json::json;
use std::{fs, sync::Mutex};

const PLUGIN: &str = "export const name = 'jellyfin';
    export const watching = {'@dev:jellyfin': {title: 'Jellyfin'}};
    const none = () => null;
    export const handlers = {'movies.list': none, 'resume.list': none,
      'release.resolve-stream': none, 'playback.report': none, 'played.set': none, search: none,
      'settings.describe': () => ({revision: '1', schema: {type: 'object', properties: {
        address: {type: 'string', title: 'Server address', 'x-korri-scope': 'device'}}}})};";

fn registry(dir: &std::path::Path) -> PluginRegistry {
    fs::write(dir.join("plugin.ts"), PLUGIN).unwrap();
    PluginRegistry::from_installed(vec![crate::plugin_installation::EnabledPackage {
        id: "@dev:jellyfin".into(),
        package: dir.to_owned(),
        files: Default::default(),
        entry: "plugin.ts".into(),
        sources: vec!["plugin.ts".into()],
        requires: Vec::new(),
    }])
    .unwrap()
}

fn root() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("catalog")).unwrap();
    fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
    fs::write(root.path().join("catalog/library.yaml"), "library: {}\n").unwrap();
    root
}

#[test]
fn a_source_plugin_is_set_at_the_device_place_and_read_as_settings_plugin() {
    let (package, root, private) = (
        tempfile::tempdir().unwrap(),
        root(),
        tempfile::tempdir().unwrap(),
    );
    let registry = registry(package.path());
    let client = helper::Client {
        socket: root.path().join("absent.sock"),
    };
    let snapshot = resolution::snapshot(root.path(), Some(&registry), None, &client).unwrap();
    let entry = snapshot
        .runners
        .iter()
        .find(|runner| runner.id == "@dev:jellyfin/default")
        .unwrap();
    assert!(entry.source && !entry.choosable);
    assert!(!entry.title.is_empty());
    assert!(entry.schema["properties"]["plugin"]["properties"]["address"].is_object());
    let wire = serde_json::to_value(&snapshot.runners).unwrap();
    assert_eq!(wire[0]["source"], true);

    let lock = Mutex::new(());
    let write = |layer: LaunchLayer, key: &str, value: serde_json::Value| {
        let revisions = settings::runner_choice_revisions(root.path()).unwrap();
        let revision = match layer {
            LaunchLayer::Device | LaunchLayer::System(_) => revisions.device,
            _ => revisions.games,
        };
        let request = LaunchSetRequest {
            place: LaunchPlace {
                layer,
                scope: LaunchRunnerScope::Runner("@dev:jellyfin/default".into()),
            },
            path: LaunchPath::Setting { key: key.into() },
            value: Some(value),
            clear: false,
            expected_revision: revision,
            holder: None,
        };
        store::set_with_registry(
            root.path(),
            private.path(),
            &lock,
            &request,
            &client,
            Some(&registry),
        )
    };
    write(
        LaunchLayer::Device,
        "plugin.address",
        json!("http://jellyfin.example:8096"),
    )
    .unwrap();
    let device: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(root.path().join("device.yaml")).unwrap())
            .unwrap();
    assert_eq!(
        device["host"]["runners"]["@dev:jellyfin"]["settings"]["plugin"]["address"],
        "http://jellyfin.example:8096"
    );
    assert_eq!(
        sources::device_values(root.path(), "@dev:jellyfin"),
        json!({"address": "http://jellyfin.example:8096"})
    );
    assert_eq!(sources::device_values(root.path(), "@dev:other"), json!({}));
    // Not a declared setting, not a string, or not the device place: refused.
    assert!(write(LaunchLayer::Device, "plugin.port", json!(1)).is_err());
    assert!(write(LaunchLayer::Device, "plugin.address", json!(1)).is_err());
    let elsewhere = write(
        LaunchLayer::System("gba".into()),
        "plugin.address",
        json!("http://x"),
    )
    .unwrap_err();
    assert!(
        format!("{elsewhere:?}").contains("device place"),
        "{elsewhere:?}"
    );
}
