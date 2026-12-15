//! One game, two release programs for the same content (Super Mario 64:
//! Ghostship and Render96ex). The first keeps the game's folders and save
//! history; the later one starts only when chosen, from its own release,
//! with folders of its own that stay on this device.
use super::*;
use crate::{
    config::resolver::{native_release_routes, resolve_linux_release_route},
    game_routes::{resolve_choice, GameRouteSelection},
};
use std::path::Path;

const FIRST: &str = "usa-ghostship-74828c5";
const LATER: &str = "usa-render96ex-f6e9e1b";

/// A release program that records which program ran, in the folders its
/// release hands it.
fn write_program(path: &Path, name: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!(
            "#!/bin/sh\nset -e\nmkdir -p \"$SHIP_HOME\" \"$1\" \"$XDG_CACHE_HOME\"\necho {name} > \"$SHIP_HOME/marker\"\necho {name} > \"$1/marker\"\necho {name} > \"$XDG_CACHE_HOME/marker\"\n"
        ),
    )
    .unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn release(id: &str, program: &Path, flag: &str) -> String {
    format!(
        "      - id: {id}\n        system: gba\n        identity: {{kind: hash, value: '{RELEASE}'}}\n        program: '{}'\n        paths:\n          save: '{{saves}}/save'\n          cache: '{{cache}}/shaders'\n        env:\n          SHIP_HOME: '{{saves}}/ship'\n          XDG_CACHE_HOME: '{{cache}}/shaders'\n        args:\n          append: ['{{saves}}/save', '{flag}']\n",
        program.display()
    )
}

/// The game with Ghostship first and Render96ex second, for the same content.
fn two_programs() -> Fixture {
    let fixture = Fixture::new("", "");
    let root = fixture.root.path();
    let (first, later) = (
        root.join("ghostship/Ghostship"),
        root.join("render96ex/sm64"),
    );
    write_program(&first, "ghostship");
    write_program(&later, "render96ex");
    fs::write(
        root.join("catalog/library.yaml"),
        format!(
            "library:\n  {GAME}:\n    title: Super Mario 64\n    releases:\n{}{}",
            release(FIRST, &first, "--ghostship"),
            release(LATER, &later, "--render96ex"),
        ),
    )
    .unwrap();
    fixture
}

struct Prepared {
    input: PluginLaunchInput,
    composition: LaunchComposition,
    plan: PluginLaunchOutput,
}

fn prepared(fixture: &Fixture, route: &ResolvedRoute) -> Prepared {
    let spec = launch_route(
        fixture.root.path(),
        &fixture.snapshot(),
        &fixture.registry,
        route,
        None,
        None,
        None,
        PERSON,
    )
    .unwrap();
    let input: PluginLaunchInput = serde_json::from_str(&spec.command[3]).unwrap();
    let composition: LaunchComposition = serde_json::from_str(&spec.command[4]).unwrap();
    assert_eq!(
        crate::launcher::plugin_launch::local_saves(&spec.command),
        composition.local_saves
    );
    let mut unwrapped = composition.clone();
    unwrapped.without_bubblewrap = true;
    let plan = prepare(Path::new(&spec.command[2]), &input, &unwrapped).unwrap();
    Prepared {
        input,
        composition,
        plan,
    }
}

/// Run the plan's program as the launch would, without the sandbox.
fn run(plan: &PluginLaunchOutput) {
    let status = std::process::Command::new(&plan.command)
        .args(&plan.args)
        .envs(&plan.env)
        .status()
        .unwrap();
    assert!(status.success());
}

fn marker(folder: &Path) -> String {
    fs::read_to_string(folder.join("marker"))
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn play_starts_the_first_release_program_in_the_games_folders() {
    let fixture = two_programs();
    let route = fixture.route();
    assert_eq!(route.runner_id, PROGRAM_RUNNER);
    assert_eq!(route.catalog_release_id, FIRST);
    let launch = prepared(&fixture, &route);
    let account = PathBuf::from(&launch.input.account_root);
    let saves = account.join("saves").join(GAME);
    let cache = account.join("caches").join(GAME).join("shaders");
    assert_eq!(PathBuf::from(&launch.input.save_root), saves);
    assert_eq!(
        launch.input.program,
        fixture
            .root
            .path()
            .join("ghostship/Ghostship")
            .display()
            .to_string()
    );
    assert!(
        !launch.composition.local_saves,
        "the game's history keeps it"
    );
    assert_eq!(
        launch.plan.env["SHIP_HOME"],
        saves.join("ship").display().to_string()
    );
    assert_eq!(
        launch.plan.env["XDG_CACHE_HOME"],
        cache.display().to_string()
    );
    assert_eq!(
        launch.plan.args,
        [
            saves.join("save").display().to_string(),
            "--ghostship".into()
        ]
    );
    assert_eq!(
        locations(&launch.input),
        [("save".into(), SaveKind::Save, saves.join("save"))]
    );
    assert_eq!(
        launch.input.paths.unwrap().cache,
        cache.display().to_string()
    );
    run(&launch.plan);
    assert_eq!(marker(&saves.join("ship")), "ghostship");
    assert_eq!(marker(&saves.join("save")), "ghostship");
    assert_eq!(marker(&cache), "ghostship");
}

#[test]
fn a_chosen_later_release_runs_its_own_program_in_its_own_folders() {
    let fixture = two_programs();
    let snapshot = fixture.snapshot();
    let route = resolve_choice(
        fixture.root.path(),
        &snapshot,
        &fixture.registry,
        GAME,
        Some(PROGRAM_RUNNER),
        Some(LATER),
    )
    .unwrap();
    assert_eq!(route.runner_id, PROGRAM_RUNNER, "the integration stays");
    assert_eq!(route.release_id, RELEASE, "the content stays");
    assert_eq!(route.catalog_release_id, LATER);
    let launch = prepared(&fixture, &route);
    let account = PathBuf::from(&launch.input.account_root);
    let saves = account.join("saves/.releases").join(GAME).join(LATER);
    let cache = account
        .join("caches/.releases")
        .join(GAME)
        .join(LATER)
        .join("shaders");
    assert_eq!(PathBuf::from(&launch.input.save_root), saves);
    assert_eq!(
        launch.input.program,
        fixture
            .root
            .path()
            .join("render96ex/sm64")
            .display()
            .to_string()
    );
    assert!(launch.composition.local_saves, "no save history");
    assert_eq!(
        launch.plan.env["SHIP_HOME"],
        saves.join("ship").display().to_string()
    );
    assert_eq!(
        launch.plan.env["XDG_CACHE_HOME"],
        cache.display().to_string()
    );
    assert_eq!(
        launch.plan.args,
        [
            saves.join("save").display().to_string(),
            "--render96ex".into()
        ]
    );
    assert_eq!(
        locations(&launch.input),
        [("save".into(), SaveKind::Save, saves.join("save"))]
    );

    // Both programs write; neither touches the other's folders.
    let first = prepared(&fixture, &fixture.route());
    run(&first.plan);
    run(&launch.plan);
    let game = account.join("saves").join(GAME);
    assert_eq!(marker(&game.join("ship")), "ghostship");
    assert_eq!(marker(&game.join("save")), "ghostship");
    assert_eq!(marker(&saves.join("ship")), "render96ex");
    assert_eq!(marker(&saves.join("save")), "render96ex");
    assert_eq!(marker(&cache), "render96ex");
    assert_eq!(
        marker(&account.join("caches").join(GAME).join("shaders")),
        "ghostship"
    );
}

/// A chosen release that is gone, or a release choice with another runner,
/// is unavailable. The
/// launch never starts the first release program instead.
#[test]
fn a_stale_release_choice_is_unavailable_not_the_first_program() {
    let fixture = two_programs();
    let snapshot = fixture.snapshot();
    for (runner, release) in [
        (Some(PROGRAM_RUNNER), "usa-removed"),
        (None, "usa-removed"),
        (Some("@korri:mgba/mgba"), LATER),
    ] {
        let failure = resolve_choice(
            fixture.root.path(),
            &snapshot,
            &fixture.registry,
            GAME,
            runner,
            Some(release),
        )
        .unwrap_err();
        assert_eq!(failure.code, "LocalRouteUnavailable", "{release}");
        assert_eq!(
            failure.cause,
            Some(crate::FailureCause::RunnerUnavailable),
            "{release}"
        );
    }
    // The later release's program is missing: it is unavailable too.
    fs::remove_file(fixture.root.path().join("render96ex/sm64")).unwrap();
    let route = resolve_linux_release_route(
        fixture.root.path(),
        &snapshot,
        &fixture.registry,
        GAME,
        LATER,
    )
    .unwrap();
    assert!(matches!(
        launch_route(
            fixture.root.path(),
            &snapshot,
            &fixture.registry,
            &route,
            None,
            None,
            None,
            PERSON,
        ),
        Err(LaunchError::RouteUnavailable(..))
    ));
}

/// The routes list offers each release program once, by its release; every
/// other runner keeps its one route, and the selection is unchanged.
#[test]
fn the_game_lists_one_route_per_release_program() {
    let fixture = two_programs();
    let snapshot = fixture.snapshot();
    let releases: Vec<_> =
        native_release_routes(fixture.root.path(), &snapshot, &fixture.registry, GAME)
            .into_iter()
            .map(|route| route.catalog_release_id)
            .collect();
    assert_eq!(releases, [FIRST, LATER]);
    let list = crate::game_routes::list(fixture.root.path(), &fixture.registry, GAME, Some(PERSON))
        .unwrap();
    let routes: Vec<_> = list
        .routes
        .iter()
        .map(|route| (route.runner_id.as_str(), route.release_id.as_deref()))
        .collect();
    assert!(
        routes.contains(&(PROGRAM_RUNNER, Some(FIRST))),
        "{routes:?}"
    );
    assert!(
        routes.contains(&(PROGRAM_RUNNER, Some(LATER))),
        "{routes:?}"
    );
    assert_eq!(
        routes
            .iter()
            .filter(|(_, release)| release.is_some())
            .count(),
        2
    );
    assert!(routes
        .iter()
        .filter(|(runner, _)| *runner != PROGRAM_RUNNER)
        .all(|(_, release)| release.is_none()));
    assert!(matches!(
        list.selection,
        GameRouteSelection::Selected(ref id) if id == PROGRAM_RUNNER
    ));
}

/// A game with one release program keeps one route and its own folders.
#[test]
fn a_single_release_program_is_unchanged() {
    let fixture = with_paths("          save: '{saves}/save'\n");
    let list = crate::game_routes::list(fixture.root.path(), &fixture.registry, GAME, Some(PERSON))
        .unwrap();
    let native: Vec<_> = list
        .routes
        .iter()
        .filter(|route| route.runner_id == PROGRAM_RUNNER)
        .map(|route| route.release_id.clone())
        .collect();
    assert_eq!(native, [Some("gba".to_owned())]);
    let launch = prepared(&fixture, &fixture.route());
    let account = PathBuf::from(&launch.input.account_root);
    assert_eq!(
        PathBuf::from(&launch.input.save_root),
        account.join("saves").join(GAME)
    );
    assert!(!launch.composition.local_saves);
}
