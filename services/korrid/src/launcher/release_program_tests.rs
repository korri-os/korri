//! ADR 0100 (owner, 2026-12-08): a library release names its own program,
//! which runs through `@korri:native/program`.
use super::*;
use crate::{
    config::{
        library::PROGRAM_RUNNER, release_paths::LaunchPaths, resolver::resolve_linux_route,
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
    cwd: input.paths.cwd,
    directories: [input.paths.cache, ...(input.paths.logs ?? [])],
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
        self.root.path().join("bin/game").display().to_string()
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

    fn plan(&self) -> crate::launcher::plugin_launch::PluginLaunchOutput {
        let spec = launch_route(
            self.root.path(),
            &self.snapshot(),
            &self.registry,
            &self.route(),
            None,
            None,
            None,
            PERSON,
        )
        .unwrap();
        crate::launcher::plugin_launch::prepared_plan(&spec.command).unwrap()
    }
}

fn program_lines(root: &std::path::Path) -> String {
    format!(
        "        program: '{}'\n        paths:\n          save: app/memcard\n          states: [app/states, app/states-old]\n          screenshots: app/shots\n          config: app/config\n          logs: app/logs\n          cache: shaders\n          cwd: data\n",
        root.join("bin/game").display()
    )
}

impl Fixture {
    fn with_program(release_lines: &str, game_lines: &str) -> Self {
        let fixture = Self::new(release_lines, game_lines);
        fs::create_dir(fixture.root.path().join("bin")).unwrap();
        fs::write(fixture.program(), b"#!/bin/sh\n").unwrap();
        fs::set_permissions(fixture.program(), fs::Permissions::from_mode(0o755)).unwrap();
        fixture
    }

    fn add_program(&self, lines: &str) {
        let library = self.root.path().join("catalog/library.yaml");
        let text = fs::read_to_string(&library).unwrap();
        fs::write(&library, format!("{text}{lines}")).unwrap();
    }

    fn account_root(&self) -> PathBuf {
        crate::saves::account_root(self.root.path(), PERSON).unwrap()
    }
}

/// The release's program is the default over the core that also plays it,
/// and korrid hands it and the release's paths to the runner: each save-root
/// key as save locations of its kind, logs apart, the cache under the game's
/// cache folder and the working folder under the program's folder.
#[test]
fn a_release_program_runs_through_the_native_runner_with_its_paths() {
    let fixture = Fixture::with_program("", "");
    fixture.add_program(&program_lines(fixture.root.path()));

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
            ("save", SaveKind::Save, save_root.join("app/memcard")),
            ("states", SaveKind::Savestate, save_root.join("app/states")),
            (
                "states:app/states-old",
                SaveKind::Savestate,
                save_root.join("app/states-old")
            ),
            (
                "screenshots",
                SaveKind::Screenshot,
                save_root.join("app/shots")
            ),
            ("config", SaveKind::Save, save_root.join("app/config")),
        ]
    );
    let cache = fixture.account_root().join("cache").join(GAME);
    assert_eq!(
        input.paths,
        Some(LaunchPaths {
            cwd: fixture.root.path().join("bin/data").display().to_string(),
            cache: cache.join("shaders").display().to_string(),
            logs: vec![save_root.join("app/logs").display().to_string()],
        })
    );
    // The plan the runner returns from them; logs are no save location.
    let plan = fixture.plan();
    assert_eq!(plan.cwd, Some(input.paths.unwrap().cwd));
    assert!(!plan.save_locations.iter().any(|l| l.path.ends_with("logs")));
}

/// Without `paths` the program starts in its own folder with the game's
/// cache folder, and korrid names no save location: the runner keeps its own
/// default.
#[test]
fn without_paths_the_working_folder_is_the_programs_and_the_cache_the_games() {
    let fixture = Fixture::with_program("", "");
    fixture.add_program(&format!("        program: '{}'\n", fixture.program()));
    let input = fixture.launch().unwrap();
    assert!(input.save_locations.is_empty());
    assert_eq!(
        input.paths,
        Some(LaunchPaths {
            cwd: fixture.root.path().join("bin").display().to_string(),
            cache: fixture
                .account_root()
                .join("cache")
                .join(GAME)
                .display()
                .to_string(),
            logs: Vec::new(),
        })
    );
}

/// A runner other than the release's program gets no release paths.
#[test]
fn a_game_runner_overrides_the_release_program() {
    let fixture = Fixture::new("", "    runner: '@korri:mgba/mgba'\n");
    fixture.add_program(&program_lines(fixture.root.path()));
    assert_eq!(fixture.route().runner_id, "@korri:mgba/mgba");
}

/// A missing or non-executable program refuses the launch with its reason.
#[test]
fn a_missing_or_plain_program_refuses_with_the_reason() {
    let fixture = Fixture::new("", "");
    fixture.add_program(&program_lines(fixture.root.path()));
    let reason = |fixture: &Fixture| match fixture.launch() {
        Err(LaunchError::RouteUnavailable(message, _)) => message,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(reason(&fixture).contains("is unavailable"));
    fs::create_dir(fixture.root.path().join("bin")).unwrap();
    fs::write(fixture.program(), b"data").unwrap();
    fs::set_permissions(fixture.program(), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(reason(&fixture).contains("is not an executable file"));
    assert!(!fixture.root.path().join("users").exists());
}

/// The library refuses a relative program, paths without a program, an
/// unknown key, the former `{kind, path}` form, an empty list, a path that
/// is absolute or climbs with `..`, a list for `cache` or `cwd`, and two
/// save-root keys that share or nest a folder. The reason names the key.
#[test]
fn the_library_refuses_bad_programs_and_paths_with_the_reason() {
    let program = "        program: /opt/game/run\n";
    for (lines, reason) in [
        ("        program: bin/game\n", "absolute path"),
        ("        paths: {save: memcard}\n", "paths need a program"),
        ("        paths: {saves: memcard}\n", "unknown field `saves`, expected one of `save`, `states`, `screenshots`, `config`, `logs`, `cache`, `cwd`"),
        ("        paths: {save: {kind: save, path: memcard}}\n", "a path relative to its base folder, or a list of such paths"),
        ("        paths: {states: []}\n", "paths.states lists no path"),
        ("        paths: {save: /var/save}\n", "paths.save: `/var/save` must be a path relative to its base folder"),
        ("        paths: {logs: [ok, ../up]}\n", "paths.logs: `../up` must be a path relative to its base folder"),
        ("        paths: {cwd: /opt}\n", "paths.cwd: `/opt`"),
        ("        paths: {cache: ./c}\n", "paths.cache: `./c`"),
        ("        paths: {cwd: [a, b]}\n", "expected a string"),
        ("        paths: {save: data, logs: data/logs}\n", "paths.logs: `data/logs` repeats or nests a folder of paths.save"),
        ("        paths: {states: [s, s/]}\n", "paths.states: `s` repeats or nests a folder of paths.states"),
    ] {
        let lines = if lines.contains("paths:") && !reason.contains("need a program") {
            format!("{program}{lines}")
        } else {
            lines.to_owned()
        };
        let fixture = Fixture::new(&lines, "");
        let state = snapshot::ConfigSnapshotCoordinator::new(fixture.root.path()).reload();
        let diagnostic = format!("{:?}", state.diagnostic);
        assert!(diagnostic.contains(reason), "{lines}: {diagnostic}");
    }
}
