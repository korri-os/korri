//! One game, two release programs for the same content (Super Mario 64:
//! Ghostship and Render96ex). The first keeps the game's folders and save
//! history; the later one starts only when chosen, from its own release,
//! with folders of its own that stay on this device.
use super::*;
use crate::{
    config::resolver::{resolve_linux_release_route, resolve_linux_route},
    game_routes::{resolve_choice, GameRouteSelection},
};
use std::path::Path;

const FIRST: &str = "usa-ghostship-74828c5";
const LATER: &str = "usa-render96ex-f6e9e1b";
/// Super Mario 64 (USA), the ROM both programs read.
const SM64: &str = "sha256:17ce077343c6133f8c9f2d6d6d9a4ab62c8cd2aa57c40aea1f490b4c8bb21d91";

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
        "      - id: {id}\n        system: n64\n        identity: {{kind: hash, value: '{SM64}'}}\n        program: '{}'\n        paths:\n          save: '{{saves}}/save'\n          cache: '{{cache}}/shaders'\n        env:\n          SHIP_HOME: '{{saves}}/ship'\n          XDG_CACHE_HOME: '{{cache}}/shaders'\n        args:\n          append: ['{{saves}}/save', '{flag}']\n",
        program.display()
    )
}

/// Super Mario 64 with Ghostship first and Render96ex second.
fn two_programs() -> Fixture {
    let fixture = Fixture::new("", "");
    let root = fixture.root.path();
    write_program(&root.join("ghostship/Ghostship"), "ghostship");
    write_program(&root.join("render96ex/Render96ex"), "render96ex");
    fs::write(
        root.join("device.yaml"),
        format!("locations:\n  '{SM64}':\n    - storage: roms\n      path: sm64.z64\n"),
    )
    .unwrap();
    fs::write(root.join("roms/sm64.z64"), b"rom").unwrap();
    write_library(&fixture, &[FIRST, LATER]);
    fixture
}

/// The library with the two release programs in this order.
fn write_library(fixture: &Fixture, order: &[&str]) {
    let root = fixture.root.path();
    let release_of = |id: &str| match id {
        FIRST => release(FIRST, &root.join("ghostship/Ghostship"), "--ghostship"),
        _ => release(LATER, &root.join("render96ex/Render96ex"), "--render96ex"),
    };
    fs::write(
        root.join("catalog/library.yaml"),
        format!(
            "library:\n  {GAME}:\n    title: Super Mario 64\n    releases:\n{}",
            order.iter().map(|id| release_of(id)).collect::<String>()
        ),
    )
    .unwrap();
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
    assert_eq!(route.release_id, SM64, "the content stays");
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
            .join("render96ex/Render96ex")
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
    fs::remove_file(fixture.root.path().join("render96ex/Render96ex")).unwrap();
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

/// The routes list offers each release program once, by its release; only
/// the later one keeps its saves on this device, and the selection is
/// unchanged.
#[test]
fn the_game_lists_one_route_per_release_program() {
    let fixture = two_programs();
    let list = crate::game_routes::list(fixture.root.path(), &fixture.registry, GAME, Some(PERSON))
        .unwrap();
    let routes: Vec<_> = list
        .routes
        .iter()
        .map(|route| {
            (
                route.runner_id.as_str(),
                route.release_id.as_deref(),
                route.local_saves,
                route.unavailable.is_some(),
            )
        })
        .collect();
    assert_eq!(
        routes,
        [
            (PROGRAM_RUNNER, Some(FIRST), false, false),
            (PROGRAM_RUNNER, Some(LATER), true, false),
        ]
    );
    assert!(matches!(
        list.selection,
        GameRouteSelection::Selected(ref id) if id == PROGRAM_RUNNER
    ));
}

/// When the first release program cannot run here, Play reports the game
/// unavailable: the later one is never promoted to the default, and each
/// keeps its own row.
#[test]
fn an_unavailable_first_release_program_is_never_replaced() {
    let fixture = two_programs();
    let root = fixture.root.path();
    // Ghostship's release names no content here.
    let library = root.join("catalog/library.yaml");
    let text = fs::read_to_string(&library).unwrap();
    let first = format!(
        "        identity: {{kind: hash, value: '{SM64}'}}\n        program: '{}'",
        root.join("ghostship/Ghostship").display()
    );
    assert!(text.contains(&first));
    fs::write(
        &library,
        text.replacen(
            &first,
            &format!(
                "        program: '{}'",
                root.join("ghostship/Ghostship").display()
            ),
            1,
        ),
    )
    .unwrap();
    let snapshot = fixture.snapshot();
    assert!(resolve_linux_route(root, &snapshot, &fixture.registry, GAME, None).is_err());
    assert!(resolve_linux_route(
        root,
        &snapshot,
        &fixture.registry,
        GAME,
        Some(PROGRAM_RUNNER)
    )
    .is_err());
    let list = crate::game_routes::list(root, &fixture.registry, GAME, Some(PERSON)).unwrap();
    let routes: Vec<_> = list
        .routes
        .iter()
        .map(|route| {
            (
                route.release_id.as_deref(),
                route.local_saves,
                route.unavailable.is_some(),
            )
        })
        .collect();
    assert_eq!(
        routes,
        [(Some(FIRST), false, true), (Some(LATER), true, false)]
    );
}

/// A save declaration read for the later release program says its saves
/// stay on this device, so background save work leaves it out.
#[test]
fn a_later_release_programs_declaration_keeps_its_saves_local() {
    let fixture = two_programs();
    let snapshot = fixture.snapshot();
    let read = |release: &str| {
        let route = resolve_linux_release_route(
            fixture.root.path(),
            &snapshot,
            &fixture.registry,
            GAME,
            release,
        )
        .unwrap();
        let spec = read_route(
            fixture.root.path(),
            &snapshot,
            &fixture.registry,
            &route,
            PERSON,
        )
        .unwrap();
        crate::launcher::plugin_launch::local_saves(&spec.command)
    };
    assert!(!read(FIRST));
    assert!(read(LATER));
}

/// The game's folders belong to the first release program. After the later
/// one has run, putting it first would hand it the game's saves: korrid
/// refuses both programs until the order is restored.
#[test]
fn a_release_order_that_would_move_the_games_saves_is_refused() {
    let fixture = two_programs();
    let root = fixture.root.path();
    let later = |fixture: &Fixture| {
        let snapshot = fixture.snapshot();
        let route =
            resolve_linux_release_route(root, &snapshot, &fixture.registry, GAME, LATER).unwrap();
        launch_route(
            root,
            &snapshot,
            &fixture.registry,
            &route,
            None,
            None,
            None,
            PERSON,
        )
    };
    let first = |fixture: &Fixture| {
        let snapshot = fixture.snapshot();
        let route =
            resolve_linux_release_route(root, &snapshot, &fixture.registry, GAME, FIRST).unwrap();
        launch_route(
            root,
            &snapshot,
            &fixture.registry,
            &route,
            None,
            None,
            None,
            PERSON,
        )
    };
    // Before Render96ex has its own folders, either order is a first launch.
    assert!(later(&fixture).is_ok());
    run(&prepared(
        &fixture,
        &resolve_linux_release_route(root, &fixture.snapshot(), &fixture.registry, GAME, LATER)
            .unwrap(),
    )
    .plan);
    write_library(&fixture, &[LATER, FIRST]);
    for launch in [later(&fixture), first(&fixture)] {
        match launch {
            Err(LaunchError::RouteUnavailable(message, _)) => {
                assert!(message.contains("restore the release order"), "{message}")
            }
            other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
        }
    }
    write_library(&fixture, &[FIRST, LATER]);
    assert!(first(&fixture).is_ok());
    assert!(later(&fixture).is_ok());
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
