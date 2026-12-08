//! ADR 0100 (owner, 2026-12-08): a library release names its own program,
//! which runs through `@korri:native/program`.
use super::*;
use crate::{
    config::{
        library::PROGRAM_RUNNER, release_paths::ProgramPaths, resolver::resolve_linux_route,
        snapshot,
    },
    plugin_installation::EnabledPackage,
    saves::types::SaveKind,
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
        "        program: '{}'\n        paths:\n          save: app/memcard\n          states: app/states\n",
        root.join("game").display()
    )
}

/// A fixture whose release names an executable program and these `paths`
/// lines, indented under `paths:`.
fn with_paths(paths: &str) -> Fixture {
    let fixture = Fixture::new("", "");
    let library = fixture.root.path().join("catalog/library.yaml");
    let text = fs::read_to_string(&library).unwrap();
    let program = format!("        program: '{}'\n", fixture.program());
    let paths = if paths.is_empty() {
        String::new()
    } else {
        format!("        paths:\n{paths}")
    };
    fs::write(&library, format!("{text}{program}{paths}")).unwrap();
    fs::write(fixture.program(), b"#!/bin/sh\n").unwrap();
    fs::set_permissions(fixture.program(), fs::Permissions::from_mode(0o755)).unwrap();
    fixture
}

fn locations(input: &PluginLaunchInput) -> Vec<(String, SaveKind, PathBuf)> {
    input
        .save_locations
        .iter()
        .map(|l| (l.key.clone(), l.kind.clone(), PathBuf::from(&l.path)))
        .collect()
}

/// The release's program is the default over the core that also plays it,
/// and korrid hands it and the release's folders to the runner. A single
/// path keeps its bare key, so ICO's history (`save`, `states`) lines up.
#[test]
fn a_release_program_runs_through_the_native_runner_with_its_paths() {
    let fixture = with_paths(
        "          save: app/memcard\n          states: app/states\n          screenshots: shots\n          config: app/config\n          cache: shaders\n          logs: app/logs\n          cwd: bin\n",
    );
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
        locations(&input),
        [
            ("save".into(), SaveKind::Save, save_root.join("app/memcard")),
            (
                "states".into(),
                SaveKind::Savestate,
                save_root.join("app/states")
            ),
            (
                "screenshots".into(),
                SaveKind::Screenshot,
                save_root.join("shots")
            ),
            (
                "config".into(),
                SaveKind::Save,
                save_root.join("app/config")
            ),
        ]
    );
    let account = PathBuf::from(&input.account_root);
    let cache = account.join("caches").join(GAME);
    assert_eq!(
        input.paths.unwrap(),
        ProgramPaths {
            cache: cache.join("shaders").display().to_string(),
            logs: vec![save_root.join("app/logs").display().to_string()],
            cwd: fixture.root.path().join("bin").display().to_string(),
        }
    );
}

/// Without `paths` the program runs in its own folder with the game's own
/// cache folder, and the runner gives it its one default location.
#[test]
fn without_paths_the_cwd_is_the_programs_folder_and_the_cache_is_the_games() {
    let input = with_paths("").launch().unwrap();
    assert!(input.save_locations.is_empty());
    let paths = input.paths.unwrap();
    let account = PathBuf::from(&input.account_root);
    let folder = std::path::Path::new(&input.program).parent().unwrap();
    assert_eq!(PathBuf::from(paths.cwd), folder);
    assert_eq!(
        PathBuf::from(paths.cache),
        account.join("caches").join(GAME)
    );
    assert!(paths.logs.is_empty());
}

/// Every entry of a list takes `<key>:<path>`, so reordering never moves
/// history.
#[test]
fn every_path_of_a_list_keys_its_location_with_its_path() {
    let fixture = with_paths(
        "          save: [b/two, a/one]\n          config: [settings]\n          logs: [log, crash]\n",
    );
    let input = fixture.launch().unwrap();
    let save_root = PathBuf::from(&input.save_root);
    assert_eq!(
        locations(&input),
        [
            ("save:b/two".into(), SaveKind::Save, save_root.join("b/two")),
            ("save:a/one".into(), SaveKind::Save, save_root.join("a/one")),
            (
                "config:settings".into(),
                SaveKind::Save,
                save_root.join("settings")
            ),
        ]
    );
    assert_eq!(
        input.paths.unwrap().logs,
        [save_root.join("log"), save_root.join("crash")].map(|p| p.display().to_string())
    );
}

/// A save location is a whole folder: `config` naming a settings file is
/// refused with the reason, before anything is made.
#[test]
fn a_config_path_that_is_a_file_is_refused() {
    let fixture = with_paths("          config: app/config.toml\n");
    let save_root = PathBuf::from(fixture.launch().unwrap().save_root);
    fs::create_dir_all(save_root.join("app")).unwrap();
    fs::write(save_root.join("app/config.toml"), b"x = 1").unwrap();
    match fixture.launch() {
        Err(LaunchError::RouteUnavailable(message, _)) => {
            assert!(message.contains("config must name a folder"), "{message}")
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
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

/// The library refuses a relative program, paths without a program, an
/// unknown key, a bad path, a list where one path belongs, and two folders
/// under the save root that are the same or one inside the other.
#[test]
fn the_library_refuses_bad_paths() {
    let refused = |lines: &str| {
        let fixture = Fixture::new(lines, "");
        let state = snapshot::ConfigSnapshotCoordinator::new(fixture.root.path()).reload();
        assert!(state.diagnostic.is_some(), "{lines}");
    };
    refused("        program: bin/game\n");
    refused("        paths:\n          save: memcard\n");
    // The old shape is gone.
    refused(
        "        program: /bin/game\n        saves:\n          save: {kind: save, path: memcard}\n",
    );
    for paths in [
        "unknown: x",
        "saves: x",
        "save: /abs",
        "save: ../up",
        "save: a/../b",
        "save: ''",
        "save: .",
        "save: []",
        "states: [a, a]",
        "cache: [a]",
        "cwd: [a]",
        "cwd: ../up",
        "cache: /abs",
        "logs: /var/log",
        "save: a\n          states: a",
        "save: a\n          states: a/b",
        "states: [a/b, a]",
        "config: a\n          logs: a/logs",
        // Without a synced key the default `save` location is taken.
        "logs: save",
        "save: ~",
    ] {
        refused(&format!(
            "        program: /bin/game\n        paths:\n          {paths}\n"
        ));
    }
    let fixture = Fixture::new("        program: /bin/game\n        paths:\n          save: a\n          states: ab\n          logs: save\n", "");
    let state = snapshot::ConfigSnapshotCoordinator::new(fixture.root.path()).reload();
    assert!(state.diagnostic.is_none(), "{:?}", state.diagnostic);
}
