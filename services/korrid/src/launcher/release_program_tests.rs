//! ADR 0100 (owner, 2026-12-08): a library release names its own program,
//! which runs through `@korri:native/program`.
use super::*;
use crate::{
    config::{
        library::PROGRAM_RUNNER, release_paths::ProgramPaths, resolver::resolve_linux_route,
        snapshot,
    },
    launcher::plugin_launch::{prepare, PluginLaunchOutput},
    plugin_installation::EnabledPackage,
    saves::types::SaveKind,
};
use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::PathBuf};

#[path = "game_dir_tests.rs"]
mod game_dir;
#[path = "release_choice_tests.rs"]
mod release_choice;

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
        Self::with_runner(release_lines, game_lines, NATIVE)
    }

    /// As `new`, with this source as `@korri:native`.
    fn with_runner(release_lines: &str, game_lines: &str, native: &str) -> Self {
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
        fs::write(package.join("plugin.ts"), native).unwrap();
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
        "        program: '{}'\n        paths:\n          save: '{{saves}}/app/memcard'\n          states: '{{saves}}/app/states'\n",
        root.join("game").display()
    )
}

/// A fixture whose release names an executable program and these `paths`
/// lines, indented under `paths:`.
fn with_paths(paths: &str) -> Fixture {
    with_paths_through(NATIVE, paths)
}

/// As `with_paths`, with this source as `@korri:native`.
fn with_paths_through(native: &str, paths: &str) -> Fixture {
    let fixture = Fixture::with_runner("", "", native);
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
        "          save: '{saves}/app/memcard'\n          states: '{saves}/app/states'\n          screenshots: '{saves}/shots'\n          config: '{saves}/app/config'\n          cache: '{cache}/shaders'\n          logs: '{saves}/app/logs'\n          cwd: '{program-dir}/bin'\n",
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
        "          save: ['{saves}/b/two', '{saves}/a/one']\n          config: ['{saves}/settings']\n          logs: ['{saves}/log', '{saves}/crash']\n",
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
    let fixture = with_paths("          config: '{saves}/app/config.toml'\n");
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
/// unknown key, a bare relative path, an unknown token, a bad path, a list
/// where one path belongs, and each containment rule it can judge without a
/// device. Each refusal says why.
#[test]
fn the_library_refuses_bad_paths() {
    let reason = |lines: &str| {
        let fixture = Fixture::new(lines, "");
        let state = snapshot::ConfigSnapshotCoordinator::new(fixture.root.path()).reload();
        state.diagnostic.map(|d| d.message)
    };
    let refused = |lines: &str, why: &str| {
        let message = reason(lines).unwrap_or_else(|| panic!("accepted: {lines}"));
        assert!(message.contains(why), "{lines}: {message}");
    };
    refused("        program: bin/game\n", "absolute path");
    refused(
        "        paths:\n          save: '{saves}/m'\n",
        "paths need a program",
    );
    // The old shape is gone.
    refused(
        "        program: /bin/game\n        saves:\n          save: {kind: save, path: memcard}\n",
        "saves",
    );
    for (paths, why) in [
        ("unknown: x", "unknown"),
        ("saves: x", "saves"),
        // A bare relative path has an invisible base: refused in every key.
        ("save: memcard", "has no base folder"),
        ("cache: shaders", "has no base folder"),
        ("cwd: bin", "has no base folder"),
        ("logs: [log]", "has no base folder"),
        ("save: '{save}/m'", "unknown token {save}"),
        ("save: '{saveRoot}/m'", "unknown token {saveRoot}"),
        ("cwd: '{content}'", "{content}, the game's file"),
        // The game's own files never sync: only cwd may name their folder.
        ("save: '{content-dir}/s'", "only cwd may name it"),
        ("states: ['{content-dir}/s']", "only cwd may name it"),
        ("screenshots: '{content-dir}'", "only cwd may name it"),
        ("config: '{content-dir}/c'", "only cwd may name it"),
        ("logs: '{content-dir}/logs'", "only cwd may name it"),
        ("cache: '{content-dir}/cache'", "only cwd may name it"),
        ("cwd: '{content-dir}/../up'", "after {content-dir}"),
        ("save: '{game-dir}/s'", "only cwd may name it"),
        ("states: ['{game-dir}/s']", "only cwd may name it"),
        ("logs: '{game-dir}/logs'", "only cwd may name it"),
        ("cache: '{game-dir}/cache'", "only cwd may name it"),
        ("cwd: '{game-dir}/../up'", "after {game-dir}"),
        ("save: '{saves'", "without closing"),
        ("save: '{saves}m'", "after {saves}"),
        ("save: '{saves}/../up'", "after {saves}"),
        ("save: '/a/../b'", "must not have `..`"),
        ("save: /", "root folder"),
        ("save: ''", "has no base folder"),
        ("save: []", "names no path"),
        ("cache: ['{cache}']", "expected a string"),
        ("cwd: ['{program-dir}']", "expected a string"),
        // save, states, screenshots, config: inside the game's save folder.
        ("save: '{saves}'", "inside the game's save folder"),
        ("states: '{cache}/s'", "inside the game's save folder"),
        (
            "screenshots: '{account}/shots'",
            "inside the game's save folder",
        ),
        (
            "config: '{account}/saves/other-game/c'",
            "inside the game's save folder",
        ),
        // cache: inside the account, not inside any saves.
        (
            "cache: '{account}'",
            "inside the account folder and not inside the saves",
        ),
        (
            "cache: '{saves}/c'",
            "inside the account folder and not inside the saves",
        ),
        (
            "cache: '{account}/saves/other-game'",
            "inside the account folder",
        ),
        // logs: never inside a synced folder.
        (
            "logs: '{account}/saves/other-game/logs'",
            "another game's saves",
        ),
        (
            "save: '{saves}/a'\n          logs: '{saves}/a/logs'",
            "one inside the other",
        ),
        ("logs: '{saves}/save'", "one inside the other"),
        (
            "save: '{saves}/a'\n          states: '{saves}/a'",
            "one inside the other",
        ),
        (
            "states: ['{saves}/a/b', '{saves}/a']",
            "one inside the other",
        ),
        ("save: ~", "explicit null"),
    ] {
        refused(
            &format!("        program: /bin/game\n        paths:\n          {paths}\n"),
            why,
        );
    }
    for paths in [
        "save: '{saves}/a'\n          states: '{saves}/ab'\n          logs: '{saves}/save'",
        "cache: '{account}/shader-cache'\n          cwd: '{program-dir}/bin'",
        "logs: '{account}/logs/game'\n          cwd: /opt/game",
        "cwd: '{content-dir}/Data'",
        "cwd: '{game-dir}/Data'",
        // Absolute paths and {program-dir} wait for the launch.
        "save: /anywhere/save\n          logs: '{program-dir}/logs'",
    ] {
        let lines = format!("        program: /bin/game\n        paths:\n          {paths}\n");
        assert_eq!(reason(&lines), None, "{lines}");
    }
}

/// An absolute path works as a token path does, and the rules hold for it on
/// the device, through symlinks too.
#[test]
fn absolute_paths_resolve_and_follow_the_same_rules_through_symlinks() {
    // A fixture whose `paths` lines name folders in its own account.
    let in_account = |lines: &dyn Fn(&std::path::Path) -> String| {
        let fixture = with_paths("");
        let account = PathBuf::from(fixture.launch().unwrap().account_root);
        let library = fixture.root.path().join("catalog/library.yaml");
        let text = fs::read_to_string(&library).unwrap();
        fs::write(
            &library,
            format!("{text}        paths:\n{}", lines(&account)),
        )
        .unwrap();
        (fixture, account)
    };
    let (fixture, account) = in_account(&|account| {
        format!(
            "          save: '{}'\n          cache: '{}'\n          cwd: /opt/game\n",
            account.join("saves").join(GAME).join("memcard").display(),
            account.join("shaders").display()
        )
    });
    let saves = account.join("saves").join(GAME);
    let input = fixture.launch().unwrap();
    assert_eq!(
        locations(&input),
        [("save".into(), SaveKind::Save, saves.join("memcard"))]
    );
    let paths = input.paths.unwrap();
    assert_eq!(PathBuf::from(paths.cache), account.join("shaders"));
    assert_eq!(paths.cwd, "/opt/game");

    let refusal = |fixture: &Fixture| match fixture.launch() {
        Err(LaunchError::RouteUnavailable(message, _)) => message,
        other => panic!("expected a refusal, got {other:?}"),
    };
    let outside = with_paths("          save: /var/tmp/memcard\n");
    assert!(refusal(&outside).contains("inside the game's save folder"));
    let cache = with_paths("          cache: /var/tmp/cache\n");
    assert!(refusal(&cache).contains("inside the account folder"));
    let (logs, _) = in_account(&|account| {
        format!(
            "          logs: '{}'\n",
            account.join("saves/other-game/logs").display()
        )
    });
    assert!(refusal(&logs).contains("another game's saves"));

    // A token path through a symlink that leaves the save folder.
    let linked = with_paths("          save: '{saves}/link/memcard'\n");
    let saves = PathBuf::from(linked.launch().unwrap().save_root);
    fs::create_dir_all(&saves).unwrap();
    let elsewhere = linked.root.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, saves.join("link")).unwrap();
    assert!(refusal(&linked).contains("inside the game's save folder"));
}

/// A release program whose release block also has these lines (`args`,
/// `env`), indented as release keys.
fn with_values(lines: &str) -> Fixture {
    let fixture = with_paths("");
    let library = fixture.root.path().join("catalog/library.yaml");
    let text = fs::read_to_string(&library).unwrap();
    fs::write(&library, format!("{text}{lines}")).unwrap();
    fixture
}

impl Fixture {
    /// The launch's input and the runner's plan after korrid merges the
    /// place values, as the prepared unit gets it (bubblewrap left out).
    fn plan(
        &self,
        display: Option<PluginDisplay>,
    ) -> Result<(PluginLaunchInput, PluginLaunchOutput), LaunchError> {
        let spec = launch_route(
            self.root.path(),
            &self.snapshot(),
            &self.registry,
            &self.route(),
            None,
            display,
            None,
            PERSON,
        )?;
        let input: PluginLaunchInput = serde_json::from_str(&spec.command[3]).unwrap();
        let mut composition: LaunchComposition = serde_json::from_str(&spec.command[4]).unwrap();
        composition.without_bubblewrap = true;
        let plan = prepare(Path::new(&spec.command[2]), &input, &composition).unwrap();
        Ok((input, plan))
    }
}

/// ADR 0100 (brief B2, B3): a release program's `args` and `env` name the
/// game's folders and the display size. Link's Awakening's launcher takes
/// the game file and then its save folder.
#[test]
fn a_release_programs_args_and_env_expand_their_tokens() {
    let fixture = with_values(
        "        args:\n          append: ['{content}', '{saves}/save', '{display-width}x{display-height}']\n        env:\n          PS3_GAMEDATA_ROOT: '{saves}/gamedata'\n          SHADERS: '--dir={cache}/mesa'\n          DATA: '{program-dir}/Data'\n",
    );
    let display = PluginDisplay {
        width: 1920,
        height: 1080,
    };
    let (input, plan) = fixture.plan(Some(display)).unwrap();
    let saves = PathBuf::from(&input.save_root);
    let account = PathBuf::from(&input.account_root);
    let rom = fixture.root.path().join("roms/wl4.gba");
    assert_eq!(
        plan.args,
        [
            rom.display().to_string(),
            saves.join("save").display().to_string(),
            "1920x1080".into()
        ]
    );
    let env = |key: &str| plan.env.get(key).cloned().unwrap_or_default();
    assert_eq!(
        env("PS3_GAMEDATA_ROOT"),
        saves.join("gamedata").display().to_string()
    );
    assert_eq!(
        env("SHADERS"),
        format!(
            "--dir={}",
            account.join("caches").join(GAME).join("mesa").display()
        )
    );
    assert_eq!(
        env("DATA"),
        fixture.root.path().join("Data").display().to_string()
    );
}

/// An argument that names `{content}` places the game file where it stands;
/// korrid adds no other game file argument (owner decision 2026-12-11).
#[test]
fn an_argument_naming_content_places_the_game_file() {
    let fixture = with_values(
        "        args:\n          prepend: ['--rom={content}']\n          append: ['{saves}/save']\n",
    );
    let (input, plan) = fixture.plan(None).unwrap();
    let rom = fixture.root.path().join("roms/wl4.gba");
    assert_eq!(
        plan.args,
        [
            format!("--rom={}", rom.display()),
            PathBuf::from(&input.save_root)
                .join("save")
                .display()
                .to_string()
        ]
    );
}

/// The library refuses an unknown token or `..` in a release program's
/// `args` and `env`, with the key and the reason; a launch refuses a token
/// it has no fact for, and a path that a symlink takes into another game's
/// saves.
#[test]
fn bad_tokens_in_args_and_env_are_refused() {
    let reason = |lines: &str| {
        let fixture = Fixture::new(&format!("        program: /bin/game\n{lines}"), "");
        let state = snapshot::ConfigSnapshotCoordinator::new(fixture.root.path()).reload();
        state.diagnostic.map(|d| d.message)
    };
    for (lines, why) in [
        (
            "        args: {append: ['{save}/x']}\n",
            "args.append[0] `{save}/x` uses the unknown token {save}",
        ),
        (
            "        args: {prepend: [a, '{saves}/../b']}\n",
            "args.prepend[1] `{saves}/../b` must have `/` and a path without `..`",
        ),
        (
            "        env: {SAVE: '{account}/saves/other/s'}\n",
            "env.SAVE `{account}/saves/other/s` must not name another game's saves",
        ),
    ] {
        let message = reason(lines).unwrap_or_else(|| panic!("accepted: {lines}"));
        assert!(message.contains(why), "{lines}: {message}");
    }
    assert_eq!(
        reason("        args: {append: ['{saves}/save', '{\"a\":1}']}\n"),
        None
    );

    let refusal = |fixture: &Fixture| match fixture.plan(None) {
        Err(LaunchError::RouteUnavailable(message, _)) => message,
        other => panic!(
            "expected a refusal, got {:?}",
            other.map(|(_, plan)| plan.args)
        ),
    };
    let sized = with_values("        args: {append: ['{display-width}']}\n");
    assert!(refusal(&sized).contains("display size"));
    let linked = with_values("        env: {SAVE: '{saves}/link/s'}\n");
    let saves = PathBuf::from(linked.launch().unwrap().save_root);
    fs::create_dir_all(&saves).unwrap();
    let other = saves.parent().unwrap().join("other-game");
    fs::create_dir_all(&other).unwrap();
    std::os::unix::fs::symlink(&other, saves.join("link")).unwrap();
    assert!(
        refusal(&linked).contains("env.SAVE `{saves}/link/s` must not name another game's saves")
    );
}

/// Issue #718: the route preflight (`GameRoutes`) and a save read start
/// nothing, so they need no display fact. A display token stays as written
/// there; only a launch refuses a value it has no display for.
#[test]
fn a_route_preflight_and_a_read_need_no_display_fact() {
    let fixture = with_paths("          save: '{saves}/app/memcard'\n");
    let library = fixture.root.path().join("catalog/library.yaml");
    let text = fs::read_to_string(&library).unwrap();
    let env = "        env: {BB_MONITOR_SIZE: '{display-width}x{display-height}'}\n";
    fs::write(&library, format!("{text}{env}")).unwrap();
    let (root, snapshot, route) = (fixture.root.path(), fixture.snapshot(), fixture.route());
    preflight_route(root, &snapshot, &fixture.registry, &route, Some(PERSON))
        .unwrap_or_else(|error| panic!("preflight refused: {error}"));

    let spec = read_route(root, &snapshot, &fixture.registry, &route, PERSON)
        .unwrap_or_else(|error| panic!("read refused: {error}"));
    let input: PluginLaunchInput = serde_json::from_str(&spec.command[3]).unwrap();
    let composition: LaunchComposition = serde_json::from_str(&spec.command[4]).unwrap();
    assert_eq!(input.display, None);
    assert_eq!(
        composition
            .env
            .get("BB_MONITOR_SIZE")
            .cloned()
            .flatten()
            .as_deref(),
        Some("{display-width}x{display-height}")
    );
    let saves = PathBuf::from(&input.save_root);
    assert_eq!(
        locations(&input),
        [("save".into(), SaveKind::Save, saves.join("app/memcard"))]
    );

    match fixture.plan(None) {
        Err(LaunchError::RouteUnavailable(message, _)) => {
            assert!(message.contains("display size"), "{message}")
        }
        other => panic!(
            "a launch with no display started: {:?}",
            other.map(|(_, p)| p.env)
        ),
    }
}

/// A plugin runner's place values stay word for word: tokens are an entry's,
/// and a plugin already gets every fact from its input.
#[test]
fn a_plugin_runner_gets_place_values_word_for_word() {
    let fixture = Fixture::new("        args: {append: ['{saves}/save']}\n", "");
    assert_eq!(fixture.route().runner_id, "@korri:mgba/mgba");
    let spec = launch_route(
        fixture.root.path(),
        &fixture.snapshot(),
        &fixture.registry,
        &fixture.route(),
        None,
        None,
        None,
        PERSON,
    )
    .unwrap();
    let composition: LaunchComposition = serde_json::from_str(&spec.command[4]).unwrap();
    assert_eq!(composition.args.append, ["{saves}/save"]);
    assert!(!composition.replace_args);
}

/// The owner's `{content-dir}` (2026-12-08): the folder that holds the game
/// file, in `args`, `env` and `paths.cwd`. An argument that names it says
/// where the game is (owner decision 2026-12-09), so korrid adds no game file
/// argument.
#[test]
fn content_dir_names_the_game_files_folder_in_args_env_and_cwd() {
    let fixture = with_values(
        "        paths:\n          cwd: '{content-dir}/Data'\n        args:\n          append: ['{content-dir}', '--data={content-dir}/Data']\n        env:\n          GAME_DIR: '{content-dir}'\n",
    );
    let (input, plan) = fixture.plan(None).unwrap();
    let roms = fixture.root.path().join("roms");
    let text = |path: &Path| path.display().to_string();
    assert_eq!(input.paths.unwrap().cwd, text(&roms.join("Data")));
    assert_eq!(
        plan.args,
        [
            text(&roms),
            format!("--data={}", roms.join("Data").display())
        ]
    );
    assert_eq!(plan.env.get("GAME_DIR"), Some(&text(&roms)));
    assert!(
        serde_json::from_str::<LaunchComposition>(
            &launch_route(
                fixture.root.path(),
                &fixture.snapshot(),
                &fixture.registry,
                &fixture.route(),
                None,
                None,
                None,
                PERSON,
            )
            .unwrap()
            .command[4]
        )
        .unwrap()
        .replace_args
    );

    // `korri library paths` shows the folder cwd names on this device.
    let account = PathBuf::from(&input.account_root);
    let shown = crate::library_paths::on_device(
        fixture.root.path(),
        &fixture.snapshot(),
        &fixture.registry,
        &account,
        GAME,
    )
    .unwrap();
    let release = &shown.releases[0];
    assert_eq!(release.problem, None);
    let cwd = release.paths.iter().find(|p| p.key == "cwd").unwrap();
    assert_eq!(
        (cwd.written.as_str(), cwd.default, cwd.resolved.as_str()),
        (
            "{content-dir}/Data",
            false,
            text(&roms.join("Data")).as_str()
        )
    );
}

/// A launch with no game file (a provider reference) refuses a
/// `{content-dir}` in `paths.cwd`, `args` or `env`, with the key and reason.
#[test]
fn content_dir_without_a_game_file_refuses_the_launch() {
    for (lines, refusal) in [
        (
            "        paths:\n          cwd: '{content-dir}'\n",
            "paths.cwd `{content-dir}` names {content-dir}, but this launch has no game file",
        ),
        (
            "        args: {append: ['--data={content-dir}/Data']}\n",
            "args.append[0] `--data={content-dir}/Data` names {content-dir}, but this launch has no game file",
        ),
        (
            "        env: {GAME_DIR: '{content-dir}'}\n",
            "env.GAME_DIR `{content-dir}` names {content-dir}, but this launch has no game file",
        ),
    ] {
        let fixture = with_values(lines);
        let mut route = fixture.route();
        route.file_target = None;
        route.provider_target = Some(crate::GameProviderIdentity {
            provider: "@korri:native".into(),
            provider_ref: "wl4".into(),
        });
        match launch_route(
            fixture.root.path(),
            &fixture.snapshot(),
            &fixture.registry,
            &route,
            None,
            None,
            None,
            PERSON,
        ) {
            Err(LaunchError::RouteUnavailable(message, _)) => assert_eq!(message, refusal),
            other => panic!("{lines}: expected a refusal, got {:?}", other.map(|_| ())),
        }
    }
}

/// `@korri:native`'s folder rule (korri-os/plugins `plugins/native`): the
/// XDG folders are the save folder once the release names a save location,
/// and `{saves}/save`, its default location, before.
const NATIVE_XDG: &str = r#"
export const name = "native"
export const runners = { program: {} }
export const handlers = {
  "launch.prepare": (input) => {
    const declared = input.saveLocations ?? []
    const data = declared.length > 0 ? input.saveRoot : `${input.saveRoot}/save`
    return {
      command: input.program,
      args: [input.contentPath],
      env: { XDG_DATA_HOME: data, XDG_CONFIG_HOME: data },
      saveLocations: declared.length > 0 ? declared : [{ key: "save", kind: "save", path: data }],
    }
  },
}
"#;

/// ADR 0122 (owner, 2026-12-10): accepting a save location on a release
/// that named none keeps the folder the game writes to, and the location
/// takes its list key, so the default `save` history is never restored
/// into it.
#[test]
fn an_accepted_location_keeps_the_games_write_folder_and_takes_its_list_key() {
    let fixture = with_paths_through(NATIVE_XDG, "");
    let (input, plan) = fixture.plan(None).unwrap();
    let saves = PathBuf::from(&input.save_root);
    let folder = saves.join("save").display().to_string();
    assert_eq!(plan.env["XDG_DATA_HOME"], folder);

    let library = fixture.root.path().join("catalog/library.yaml");
    let mut document: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(&library).unwrap()).unwrap();
    let release = document["library"][GAME]["releases"][0]
        .as_mapping_mut()
        .unwrap();
    crate::save_detection::review::add_path(release, "save", "{saves}/save/sdt/saves").unwrap();
    fs::write(&library, serde_yaml::to_string(&document).unwrap()).unwrap();

    let (input, plan) = fixture.plan(None).unwrap();
    assert_eq!(plan.env["XDG_DATA_HOME"], folder);
    assert_eq!(plan.env["XDG_CONFIG_HOME"], folder);
    assert_eq!(
        locations(&input),
        [(
            "save:save/sdt/saves".into(),
            SaveKind::Save,
            saves.join("save/sdt/saves")
        )]
    );
    assert_eq!(plan.save_locations, input.save_locations);
}
