//! A save read starts nothing, so it needs no display fact (issue #718).
//! ADR 0100 lets a release program's place value name `{display-width}` and
//! `{display-height}`; `korri play`'s save check and the save baseline
//! refused every such game on aka until a read stopped requiring them.
use super::*;
use crate::plugin_installation::EnabledPackage;
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt};

const RELEASE: &str = "sha256:d16c7bf6e62bb84049fff1b387108fbd1e6e2cd38ca994ab5310dd9cbf9ba414";

/// The first-party runner's shape: a runner with no program of its own.
const NATIVE: &str = r#"
export const name = "native"
export const runners = { program: {} }
export const handlers = {
  "launch.prepare": (input) => ({
    command: input.program,
    args: [input.contentPath],
    saveLocations: input.saveLocations ?? [],
  }),
}
"#;

/// A host whose library holds one release program that passes the display
/// size in its environment. The sandbox is off: the test's folders may sit
/// in the home folder, which the layer refuses to hold saves.
fn host(root: &Path) -> HostRuntime {
    fs::write(
        root.join("device.yaml"),
        format!("locations:\n  '{RELEASE}':\n    - storage: roms\n      path: wl4.gba\n"),
    )
    .unwrap();
    fs::create_dir_all(root.join("catalog")).unwrap();
    fs::create_dir(root.join("roms")).unwrap();
    fs::write(root.join("roms/wl4.gba"), b"rom").unwrap();
    // The program's folder is layered, so it must not hold the saves.
    fs::create_dir(root.join("program")).unwrap();
    let program = root.join("program/game");
    fs::write(&program, b"#!/bin/sh\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        root.join("catalog/library.yaml"),
        format!(
            "library:\n  wario-land-4:\n    title: Wario Land 4\n    modifiers: {{'@korri:sandbox/default': {{enabled: false}}}}\n    releases:\n      - id: gba\n        system: gba\n        identity: {{kind: hash, value: '{RELEASE}'}}\n        program: '{}'\n        paths: {{save: '{{saves}}/save'}}\n        env: {{SIZE: '{{display-width}}x{{display-height}}'}}\n",
            program.display()
        ),
    )
    .unwrap();
    let package = root.join("plugin-native");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("plugin.ts"), NATIVE).unwrap();
    fs::write(
        package.join("manifest.json"),
        r#"{"entry":"plugin.ts","sources":["plugin.ts"]}"#,
    )
    .unwrap();
    let registry = crate::plugin_test_fixtures::installed_with_arts(
        root,
        vec![EnabledPackage {
            id: "@korri:native".into(),
            package,
            files: BTreeMap::new(),
            entry: "plugin.ts".into(),
            sources: vec!["plugin.ts".into()],
            requires: Vec::new(),
        }],
    );
    let config = root.join("host.toml");
    fs::write(&config, "label = \"display\"\ngames = []\n").unwrap();
    let host = HostRuntime::from_paths_with_backend(
        &config,
        Some(root.to_owned()),
        root.join("private"),
        Arc::new(super::systemd_unit::InMemoryLaunchUnitBackend::default()),
    )
    .with_route_registry(root.into(), registry);
    host.claim_save_owner();
    host
}

#[test]
fn a_save_read_of_a_release_program_needs_no_display_fact() {
    let root = tempfile::tempdir().unwrap();
    let host = host(root.path());
    let routes = host.save_routes();
    let (input, prepared) = host
        .save_declaration_in(&routes, "wario-land-4", None)
        .unwrap_or_else(|error| panic!("declaration refused: {error:?}"))
        .expect("a plugin launch");
    assert_eq!(input.display, None);
    let saves = std::path::PathBuf::from(&input.save_root);
    assert_eq!(prepared.plan.save_locations.len(), 1);
    assert_eq!(
        std::path::PathBuf::from(&prepared.plan.save_locations[0].path),
        saves.join("save")
    );
}
