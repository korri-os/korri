//! ADR 0100 (owner, 2026-12-08): a library release names its own program,
//! which runs through `@korri:native/program`.
use super::*;
use crate::{
    config::{library::PROGRAM_RUNNER, resolver::resolve_linux_route, snapshot},
    plugin_installation::EnabledPackage,
};
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::PathBuf};

const PERSON: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";
const GAME: &str = "wario-land-4";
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

struct Fixture {
    root: tempfile::TempDir,
    registry: PluginRegistry,
}

impl Fixture {
    /// The GBA game with both the mGBA core and a release `program`.
    fn new(release_lines: &str, game_lines: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::write(
            path.join("device.yaml"),
            format!("locations:\n  '{RELEASE}':\n    - storage: roms\n      path: wl4.gba\n"),
        )
        .unwrap();
        fs::create_dir_all(path.join("catalog")).unwrap();
        fs::write(
            path.join("catalog/library.yaml"),
            format!(
                "library:\n  {GAME}:\n    title: Wario Land 4\n{game_lines}    releases:\n      - id: gba\n        system: gba\n        identity: {{kind: hash, value: '{RELEASE}'}}\n{release_lines}"
            ),
        )
        .unwrap();
        fs::create_dir(path.join("roms")).unwrap();
        fs::write(path.join("roms/wl4.gba"), b"rom").unwrap();
        for file in ["retroarch", "mgba.so"] {
            fs::write(path.join(file), b"binary").unwrap();
        }
        let package = path.join("plugin-native");
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("plugin.ts"), NATIVE).unwrap();
        fs::write(
            package.join("manifest.json"),
            r#"{"entry":"plugin.ts","sources":["plugin.ts"]}"#,
        )
        .unwrap();
        let registry = crate::plugin_test_fixtures::installed_with_arts(
            path,
            vec![EnabledPackage {
                id: "@korri:native".into(),
                package,
                files: BTreeMap::new(),
                entry: "plugin.ts".into(),
                sources: vec!["plugin.ts".into()],
                requires: Vec::new(),
                hosts: vec![],
                credential_host: None,
                credential_token_url: None,
            }],
        );
        Self { root, registry }
    }

    fn program(&self) -> String {
        self.root.path().join("game").display().to_string()
    }

    fn snapshot(&self) -> ConfigSnapshot {
        let state = snapshot::ConfigSnapshotCoordinator::new(self.root.path()).reload();
        assert!(state.diagnostic.is_none(), "{:?}", state.diagnostic);
        (*state.snapshot).clone()
    }

    fn route(&self) -> ResolvedRoute {
        resolve_linux_route(
            self.root.path(),
            &self.snapshot(),
            &self.registry,
            GAME,
            None,
        )
        .unwrap()
    }

    fn launch(&self) -> Result<PluginLaunchInput, LaunchError> {
        let spec = launch_route(
            self.root.path(),
            &self.snapshot(),
            &self.registry,
            &self.route(),
            None,
            None,
            None,
            PERSON,
        )?;
        Ok(serde_json::from_str(&spec.command[3]).unwrap())
    }
}

fn program_lines(root: &std::path::Path) -> String {
    format!(
        "        program: '{}'\n        saves:\n          save: {{kind: save, path: app/memcard}}\n          states: {{kind: savestate, path: app/states}}\n",
        root.join("game").display()
    )
}

/// The release's program is the default over the core that also plays it,
/// and korrid hands it and the release's saves to the runner.
#[test]
fn a_release_program_runs_through_the_native_runner_with_its_saves() {
    let fixture = Fixture::new("", "");
    let lines = program_lines(fixture.root.path());
    let library = fixture.root.path().join("catalog/library.yaml");
    let text = fs::read_to_string(&library).unwrap();
    fs::write(&library, format!("{text}{lines}")).unwrap();
    fs::write(fixture.program(), b"#!/bin/sh\n").unwrap();
    fs::set_permissions(fixture.program(), fs::Permissions::from_mode(0o755)).unwrap();

    let route = fixture.route();
    assert_eq!(route.runner_id, PROGRAM_RUNNER);
    assert_eq!(
        route.linux_runner.as_ref().unwrap().program,
        fixture.program()
    );

    let input = fixture.launch().unwrap();
    assert_eq!(input.program, fixture.program());
    let save_root = PathBuf::from(&input.save_root);
    assert_eq!(
        input
            .save_locations
            .iter()
            .map(|l| (l.key.as_str(), l.kind.clone(), PathBuf::from(&l.path)))
            .collect::<Vec<_>>(),
        [
            (
                "save",
                crate::saves::types::SaveKind::Save,
                save_root.join("app/memcard")
            ),
            (
                "states",
                crate::saves::types::SaveKind::Savestate,
                save_root.join("app/states")
            ),
        ]
    );
}

/// A game-level runner overrides the program a release implies.
#[test]
fn a_game_runner_overrides_the_release_program() {
    let fixture = Fixture::new("", "    runner: '@korri:mgba/mgba'\n");
    let library = fixture.root.path().join("catalog/library.yaml");
    let text = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        format!("{text}{}", program_lines(fixture.root.path())),
    )
    .unwrap();
    assert_eq!(fixture.route().runner_id, "@korri:mgba/mgba");
}

/// A missing or non-executable program refuses the launch with its reason.
#[test]
fn a_missing_or_plain_program_refuses_with_the_reason() {
    let fixture = Fixture::new("", "");
    let library = fixture.root.path().join("catalog/library.yaml");
    let text = fs::read_to_string(&library).unwrap();
    fs::write(
        &library,
        format!("{text}{}", program_lines(fixture.root.path())),
    )
    .unwrap();
    let reason = |fixture: &Fixture| match fixture.launch() {
        Err(LaunchError::RouteUnavailable(message, _)) => message,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(reason(&fixture).contains("is unavailable"));
    fs::write(fixture.program(), b"data").unwrap();
    fs::set_permissions(fixture.program(), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(reason(&fixture).contains("is not an executable file"));
    assert!(!fixture.root.path().join("users").exists());
}

/// The library refuses a relative program and saves without a program.
#[test]
fn the_library_refuses_a_relative_program_and_saves_without_one() {
    for lines in [
        "        program: bin/game\n",
        "        saves:\n          save: {kind: save, path: memcard}\n",
    ] {
        let fixture = Fixture::new(lines, "");
        let state = snapshot::ConfigSnapshotCoordinator::new(fixture.root.path()).reload();
        assert!(state.diagnostic.is_some(), "{lines}");
    }
}
