//! Exercise catalog, runner choice, and launch through the real host RPC router.
use super::{control::InMemoryLaunchUnitBackend, HostRuntime};
use axum::{body::Body, http::Request, Router};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::Arc};
use tower::ServiceExt;

const GAME: &str = crate::plugin_test_fixtures::GBA_ID;
const RUNNER: &str = "@korri:mgba/mgba";

fn library(root: &Path, pair: bool) -> Router {
    crate::plugin_test_fixtures::write_gba_library(root);
    fs::create_dir(root.join("roms")).unwrap();
    fs::write(root.join("roms/wl4.gba"), b"rom").unwrap();
    let registry = if pair {
        crate::plugin_test_fixtures::installed_pair(root)
    } else {
        crate::plugin_test_fixtures::installed(root)
    };
    library_router(root, registry)
}

fn library_router(root: &Path, registry: crate::plugin::PluginRegistry) -> Router {
    let config = root.join("host.toml");
    fs::write(&config, "label = \"rpminiv2\"\n").unwrap();
    let runtime = HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.join("private"),
        Arc::new(InMemoryLaunchUnitBackend::default()),
    )
    .with_route_registry(root.into(), registry);
    runtime.claim_save_owner();
    // The router's library discovery starts a rescan in its own thread. A
    // test's own discovery write that overlaps it ends in Conflict (seen in
    // CI under load), so the router is returned only once that scan is idle.
    let runtime = runtime.with_library_discovery();
    let discovery = runtime.library_discovery().expect("a route root");
    let snapshot = discovery.wait_until_idle(std::time::Duration::from_secs(60));
    assert!(
        !matches!(
            snapshot.state,
            crate::discovery::DiscoveryPhase::Scanning
                | crate::discovery::DiscoveryPhase::Enriching
        ),
        "the startup scan did not finish: {snapshot:?}"
    );
    crate::plain_host_routers_for_tests(runtime).0
}

async fn rpc(app: &Router, method: &str, payload: Value) -> Value {
    let response = app
        .clone()
        .oneshot(
            Request::post("/rpc")
                .extension(axum::extract::ConnectInfo(
                    "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
                ))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"_tag": method, "payload": payload}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice::<Value>(&bytes).unwrap()["outcome"].clone()
}

fn save_runner(root: &Path, runner: &str) {
    let path = root.join("catalog/library.yaml");
    let mut games: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    games["library"][GAME]["runner"] = runner.into();
    fs::write(path, serde_yaml::to_string(&games).unwrap()).unwrap();
}

#[tokio::test]
async fn catalog_keeps_a_game_needing_runner_choice_without_a_startup_failure() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), true);
    let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
    assert_eq!(catalog["_tag"], "Ok", "{catalog}");
    assert_eq!(catalog["payload"]["games"][0]["id"], GAME);
    assert_eq!(
        catalog["payload"]["games"][0]["supportsRunnerSelection"],
        true
    );
    assert!(catalog["payload"]["failures"].is_null(), "{catalog}");
    let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
    assert_eq!(routes["_tag"], "Ok", "{routes}");
    assert_eq!(routes["payload"]["selection"]["_tag"], "Choose");
    assert_eq!(routes["payload"]["routes"].as_array().unwrap().len(), 2);
    assert!(
        !root.path().join("users").exists(),
        "catalog must not perform launch effects"
    );
}

#[tokio::test]
async fn sole_and_saved_runners_resolve_to_selected_without_catalog_failures() {
    for pair in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let app = library(root.path(), pair);
        if pair {
            save_runner(root.path(), RUNNER);
        }
        let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
        assert_eq!(routes["_tag"], "Ok", "{routes}");
        assert_eq!(
            routes["payload"]["selection"],
            json!({"_tag": "Selected", "runnerId": RUNNER})
        );
        let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
        assert!(catalog["payload"]["failures"].is_null(), "{catalog}");
    }
}

#[tokio::test]
async fn valid_system_preferences_on_multiple_releases_require_an_explicit_choice() {
    const OTHER_RUNNER: &str = "@korri:beetle-gba/beetle-gba";
    const OTHER_RELEASE: &str =
        "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    for chosen_runner in [RUNNER, OTHER_RUNNER] {
        let root = tempfile::tempdir().unwrap();
        crate::plugin_test_fixtures::write_gba_library(root.path());
        fs::create_dir(root.path().join("roms")).unwrap();
        fs::write(root.path().join("roms/wl4.gba"), b"gba rom").unwrap();
        fs::write(root.path().join("roms/wl4.sfc"), b"snes rom").unwrap();
        let pair = crate::plugin_test_fixtures::installed_pair(root.path());
        let packages =
            [RUNNER, OTHER_RUNNER].map(|runner| pair.installed_package(runner).unwrap().clone());
        let other_source = packages[1].package.join("plugin.ts");
        let source = fs::read_to_string(&other_source).unwrap();
        fs::write(
            &other_source,
            source
                .replace("\"gba\"", "\"snes\"")
                .replace("gba-files", "snes-files")
                .replace("Game Boy Advance", "Super Nintendo"),
        )
        .unwrap();
        let path = root.path().join("catalog/library.yaml");
        let mut library: serde_yaml::Value =
            serde_yaml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let mut other = library["library"][GAME]["releases"][0].clone();
        other["id"] = "snes".into();
        other["system"] = "snes".into();
        other["identity"]["value"] = OTHER_RELEASE.into();
        library["library"][GAME]["releases"]
            .as_sequence_mut()
            .unwrap()
            .push(other);
        fs::write(path, serde_yaml::to_string(&library).unwrap()).unwrap();
        let path = root.path().join("device.yaml");
        let mut device: serde_yaml::Value =
            serde_yaml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let mut location = device["locations"]
            .as_mapping()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .clone();
        location[0]["path"] = "wl4.sfc".into();
        device["locations"][OTHER_RELEASE] = location;
        fs::write(path, serde_yaml::to_string(&device).unwrap()).unwrap();
        let registry = crate::plugin::PluginRegistry::from_installed(packages.into()).unwrap();
        let app = library_router(root.path(), registry);
        let idle = rpc(&app, "app.session.status", json!({})).await;
        let initial = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
        assert_eq!(initial["_tag"], "Ok", "{initial}");
        let mut revisions = initial["payload"]["revisions"].clone();
        for (system, runner) in [("gba", RUNNER), ("snes", OTHER_RUNNER)] {
            let saved = rpc(
                &app,
                "app.launch-settings.set",
                json!({
                    "place": {"layer": {"_tag": "System", "id": system}, "scope": {"_tag": "Any"}},
                    "path": {"_tag": "Runner"},
                    "value": runner,
                    "expectedRevision": revisions["device"],
                }),
            )
            .await;
            assert_eq!(saved["_tag"], "Ok", "{saved}");
            revisions = saved["payload"].clone();
        }
        let device_preferences = fs::read(root.path().join("device.yaml")).unwrap();
        let game_preferences = fs::read(root.path().join("catalog/library.yaml")).unwrap();
        let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
        assert_eq!(routes["_tag"], "Ok", "{routes}");
        assert_eq!(routes["payload"]["selection"], json!({"_tag": "Choose"}));
        assert!(routes["payload"]["gameRunner"].is_null());
        assert_eq!(
            routes["payload"]["systemRunners"],
            json!({"gba": RUNNER, "snes": OTHER_RUNNER})
        );
        assert_eq!(routes["payload"]["revisions"], revisions);
        assert_eq!(routes["payload"]["routes"].as_array().unwrap().len(), 2);
        for (system, runner) in [("gba", RUNNER), ("snes", OTHER_RUNNER)] {
            assert!(routes["payload"]["routes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|route| route["systemId"] == system && route["runnerId"] == runner));
        }
        let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
        assert_eq!(catalog["_tag"], "Ok", "{catalog}");
        assert_eq!(catalog["payload"]["games"][0]["id"], GAME);
        assert!(catalog["payload"]["failures"].is_null(), "{catalog}");
        assert_eq!(rpc(&app, "app.session.status", json!({})).await, idle);
        assert!(!root.path().join("users").exists());
        let ordinary = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
        assert_eq!(ordinary["_tag"], "Err", "{ordinary}");
        assert_eq!(ordinary["payload"]["code"], "LocalRouteUnavailable");
        assert_eq!(
            ordinary["payload"]["cause"],
            json!({"_tag": "RunnerChoiceNeeded"})
        );
        assert!(ordinary["payload"]["message"]
            .as_str()
            .unwrap()
            .contains("choose a runner"));
        assert_eq!(rpc(&app, "app.session.status", json!({})).await, idle);
        let launched = rpc(
            &app,
            "app.local-games.launch.selected",
            json!({"gameId": GAME, "runnerId": chosen_runner}),
        )
        .await;
        assert_eq!(launched["_tag"], "Ok", "{launched}");
        assert_eq!(launched["payload"]["session"]["gameId"], GAME);
        assert_eq!(
            fs::read(root.path().join("device.yaml")).unwrap(),
            device_preferences
        );
        assert_eq!(
            fs::read(root.path().join("catalog/library.yaml")).unwrap(),
            game_preferences
        );
        let unchanged = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
        assert_eq!(unchanged, routes);
    }
}

#[tokio::test]
async fn a_missing_saved_runner_is_reported_as_a_notice_while_multiple_routes_still_need_choice() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), true);
    save_runner(root.path(), "@korri:removed/core");
    let saved_preferences = fs::read(root.path().join("catalog/library.yaml")).unwrap();
    let idle = rpc(&app, "app.session.status", json!({})).await;
    let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
    assert_eq!(routes["_tag"], "Ok", "{routes}");
    assert_eq!(routes["payload"]["selection"], json!({"_tag": "Choose"}));
    assert_eq!(routes["payload"]["gameRunner"], "@korri:removed/core");
    assert_eq!(routes["payload"]["routes"].as_array().unwrap().len(), 2);
    assert!(routes["payload"]["revisions"]["games"].is_string());
    assert!(routes["payload"]["revisions"]["device"].is_string());
    assert_eq!(rpc(&app, "app.session.status", json!({})).await, idle);
    let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
    assert_eq!(catalog["payload"]["games"][0]["id"], GAME);
    assert!(catalog["payload"]["failures"].is_null(), "{catalog}");
    let settings = rpc(
        &app,
        "app.launch-settings.snapshot",
        json!({"gameId": GAME}),
    )
    .await;
    assert_eq!(
        settings["payload"]["notices"][0]["_tag"], "RunnerUnavailable",
        "{settings}"
    );
    assert_eq!(
        settings["payload"]["notices"][0]["payload"]["runnerId"],
        "@korri:removed/core"
    );
    let launch = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
    assert_eq!(launch["_tag"], "Err", "{launch}");
    assert_eq!(launch["payload"]["code"], "LocalRouteUnavailable");
    assert_eq!(rpc(&app, "app.session.status", json!({})).await, idle);
    assert_eq!(
        fs::read(root.path().join("catalog/library.yaml")).unwrap(),
        saved_preferences
    );
}

#[tokio::test]
async fn stale_runner_clear_and_replace_use_current_revisions_without_auto_launch() {
    for (scope, revision_key) in [
        (json!({"_tag": "Game", "id": GAME}), "games"),
        (json!({"_tag": "System", "id": "gba"}), "device"),
    ] {
        for replacement in [None, Some(RUNNER)] {
            let root = tempfile::tempdir().unwrap();
            let app = library(root.path(), true);
            let idle = rpc(&app, "app.session.status", json!({})).await;
            let original = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
            let stale = rpc(
                &app,
                "app.launch-settings.set",
                json!({
                    "place": {"layer": scope, "scope": {"_tag": "Any"}},
                    "path": {"_tag": "Runner"},
                    "value": "@korri:removed/core",
                    "expectedRevision": original["payload"]["revisions"][revision_key],
                }),
            )
            .await;
            assert_eq!(stale["_tag"], "Ok", "{stale}");
            let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
            assert_eq!(routes["_tag"], "Ok", "{routes}");
            assert_eq!(routes["payload"]["selection"], json!({"_tag": "Choose"}));
            assert_eq!(routes["payload"]["revisions"], stale["payload"]);
            let saved_id = if revision_key == "games" {
                &routes["payload"]["gameRunner"]
            } else {
                &routes["payload"]["systemRunners"]["gba"]
            };
            assert_eq!(saved_id, "@korri:removed/core");
            let saved = rpc(
                &app,
                "app.launch-settings.set",
                json!({
                    "place": {"layer": scope, "scope": {"_tag": "Any"}},
                    "path": {"_tag": "Runner"},
                    "value": replacement,
                    "expectedRevision": routes["payload"]["revisions"][revision_key],
                }),
            )
            .await;
            assert_eq!(saved["_tag"], "Ok", "{saved}");
            assert_eq!(rpc(&app, "app.session.status", json!({})).await, idle);
            let corrected = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
            assert_eq!(corrected["_tag"], "Ok", "{corrected}");
            assert_eq!(corrected["payload"]["revisions"], saved["payload"]);
            let expected = replacement.map_or(
                json!({"_tag": "Choose"}),
                |id| json!({"_tag": "Selected", "runnerId": id}),
            );
            assert_eq!(corrected["payload"]["selection"], expected);
            let saved_id = if revision_key == "games" {
                &corrected["payload"]["gameRunner"]
            } else {
                &corrected["payload"]["systemRunners"]["gba"]
            };
            assert_eq!(saved_id, &json!(replacement));
            let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
            assert!(catalog["payload"]["failures"].is_null(), "{catalog}");
            assert_eq!(rpc(&app, "app.session.status", json!({})).await, idle);
            let prepared = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
            assert_eq!(
                prepared["_tag"],
                if replacement.is_some() { "Ok" } else { "Err" },
                "{prepared}"
            );
            if replacement.is_none() {
                assert_eq!(prepared["payload"]["code"], "LocalRouteUnavailable");
                assert_eq!(rpc(&app, "app.session.status", json!({})).await, idle);
            }
        }
    }
}

#[tokio::test]
async fn missing_runtime_remains_a_catalog_and_route_failure() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), false);
    let source_path = root.path().join("plugin-mgba/retroarch.ts");
    let source = fs::read_to_string(&source_path).unwrap();
    fs::write(&source_path, source.replace("export const handlers = {", "export const handlers = {\n  'runtime.resolve': () => ({ ready: false, missing: ['runtime is absent'] }),")).unwrap();
    let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
    assert_eq!(
        catalog["payload"]["failures"][0]["code"], "LocalRouteUnavailable",
        "{catalog}"
    );
    assert!(catalog["payload"]["failures"][0]["message"]
        .as_str()
        .unwrap()
        .contains("runtime is absent"));
    save_runner(root.path(), "@korri:removed/core");
    let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
    assert_eq!(routes["_tag"], "Err", "{routes}");
    assert!(routes["payload"]["message"]
        .as_str()
        .unwrap()
        .contains("runtime is absent"));
}

#[tokio::test]
async fn selected_launch_revalidates_content_after_the_route_read() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), false);
    let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
    assert_eq!(routes["_tag"], "Ok", "{routes}");
    fs::remove_file(root.path().join("roms/wl4.gba")).unwrap();
    let launch = rpc(
        &app,
        "app.local-games.launch.selected",
        json!({"gameId": GAME, "runnerId": RUNNER}),
    )
    .await;
    assert_eq!(launch["_tag"], "Err", "{launch}");
    assert_eq!(launch["payload"]["code"], "LocalRomMissing");
    let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
    assert_eq!(catalog["payload"]["failures"][0]["code"], "LocalRomMissing");
}

#[tokio::test]
async fn ordinary_prepare_returns_to_the_exact_live_session_after_content_disappears() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), false);
    let started = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
    assert_eq!(started["_tag"], "Ok", "{started}");
    fs::remove_file(root.path().join("roms/wl4.gba")).unwrap();
    let returned = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
    assert_eq!(returned["_tag"], "Ok", "{returned}");
    assert_eq!(
        returned["payload"]["session"]["launchId"],
        started["payload"]["session"]["launchId"]
    );
}

#[tokio::test]
async fn unowned_device_can_browse_and_reserve_but_native_start_needs_an_owner() {
    async fn rpc(app: &Router, method: &str, payload: Value) -> Value {
        let response = app
            .clone()
            .oneshot(
                Request::post("/rpc")
                    .extension(axum::extract::ConnectInfo(
                        "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
                    ))
                    .header("content-type", "application/json")
                    .header("authorization", "Bearer unowned-test")
                    .header("origin", "http://127.0.0.1:8099")
                    .body(Body::from(
                        json!({"_tag":method,"payload":payload}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["outcome"].clone()
    }
    let root = tempfile::tempdir().unwrap();
    crate::plugin_test_fixtures::write_gba_library(root.path());
    fs::create_dir(root.path().join("roms")).unwrap();
    fs::write(root.path().join("roms/wl4.gba"), b"rom").unwrap();
    let registry = crate::plugin_test_fixtures::installed(root.path());
    let config = root.path().join("host.toml");
    fs::write(&config, "label = \"unowned\"\n").unwrap();
    let backend = Arc::new(InMemoryLaunchUnitBackend::default());
    let runtime = HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.path().join("private"),
        backend.clone(),
    )
    .with_route_registry(root.path().into(), registry);
    assert_eq!(runtime.owner_public_key(), None);
    let app = crate::secure_host_routers(
        runtime,
        &root.path().join("private"),
        Some(crate::SurfaceHostAccess::new(
            "unowned-test",
            "http://127.0.0.1:8099",
            crate::SurfaceHostPermission::LocalSessions,
        )),
    )
    .0;
    let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
    assert_eq!(catalog["_tag"], "Ok", "{catalog}");
    let routes = rpc(&app, "app.local-games.routes", json!({"gameId":GAME})).await;
    assert_eq!(routes["_tag"], "Ok", "{routes}");
    let reserved = rpc(&app, "app.session.reserve", json!({"gameId":GAME})).await;
    assert_eq!(reserved["_tag"], "Ok", "{reserved}");
    let started = rpc(
        &app,
        "app.session.start",
        json!({"gameId":GAME,"expectedLaunchId":reserved["payload"]["launchId"]}),
    )
    .await;
    assert_eq!(started["payload"]["code"], "DeviceNeedsOwner", "{started}");
    assert_eq!(
        started["payload"]["message"],
        "This device needs an owner before starting a game."
    );
    assert_eq!(backend.launch_count(), 0);
    assert!(!root.path().join("users").exists());
}

#[tokio::test]
async fn launch_settings_snapshot_explains_missing_route_layers_and_resolves_only_present_layers() {
    for choose in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let app = library(root.path(), choose);
        let path = root.path().join("catalog/library.yaml");
        let mut value: serde_yaml::Value =
            serde_yaml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        value["library"][GAME]["cpu"] = serde_yaml::from_str("{max: 75}").unwrap();
        value["library"][GAME]["profiles"] =
            serde_yaml::from_str("{quiet: {title: Quiet, cpu: {max: 40}}}").unwrap();
        value["library"][GAME]["profile"] = "quiet".into();
        value["library"][GAME]["releases"][0]["gpu"] = serde_yaml::from_str("{max: 66}").unwrap();
        fs::write(path, serde_yaml::to_string(&value).unwrap()).unwrap();
        let snap = rpc(&app, "app.launch-settings.snapshot", json!({"gameId":GAME})).await;
        assert_eq!(snap["_tag"], "Ok", "{snap}");
        let payload = &snap["payload"];
        assert_eq!(payload["resolved"]["values"]["cpu.max"]["value"], 40);
        assert_eq!(
            payload["resolved"]["values"]["cpu.max"]["path"],
            json!({"_tag":"Editable","payload":{"_tag":"CpuMax"}})
        );
        assert_eq!(
            payload["resolved"]["values"]["cpu.max"]["source"]["payload"]["layer"],
            json!({"_tag":"Profile","id":{"gameId":GAME,"profileId":"quiet"}})
        );
        assert_eq!(payload["profiles"][0]["id"], "quiet");
        assert_eq!(payload["selectedProfile"], "quiet");
        if choose {
            assert_eq!(payload["routeLayers"]["_tag"], "NeedsRunnerChoice");
            assert!(payload["places"]
                .as_array()
                .unwrap()
                .iter()
                .any(|place| place["place"]["layer"]["_tag"] == "Game"));
            assert_eq!(payload["resolved"]["values"]["gpu.max"]["value"], 66);
        } else {
            assert_eq!(payload["routeLayers"]["_tag"], "Present");
            assert!(payload["places"]
                .as_array()
                .unwrap()
                .iter()
                .any(|place| place["place"]["scope"]["_tag"] == "Runner"));
            assert_eq!(payload["resolved"]["values"]["gpu.max"]["value"], 66);
        }
        fs::remove_file(root.path().join("roms/wl4.gba")).unwrap();
        let snap = rpc(&app, "app.launch-settings.snapshot", json!({"gameId":GAME})).await;
        assert_eq!(snap["_tag"], "Ok", "{snap}");
        assert_eq!(snap["payload"]["routeLayers"]["_tag"], "Unavailable");
        assert!(snap["payload"]["routeLayers"]["message"].is_string());
        assert!(snap["payload"]["places"]
            .as_array()
            .unwrap()
            .iter()
            .any(|place| place["place"]["layer"]["_tag"] == "Profile"));
        assert_eq!(
            snap["payload"]["resolved"]["values"]["cpu.max"]["value"],
            40
        );
    }
}

#[tokio::test]
async fn system_places_without_game_can_be_inspected_and_written_through_rpc() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), true);
    let before = rpc(&app, "app.launch-settings.snapshot", json!({})).await;
    assert_eq!(before["_tag"], "Ok", "{before}");
    let place = json!({"layer":{"_tag":"System","id":"gba"},"scope":{"_tag":"Any"}});
    let systems: Vec<_> = before["payload"]["places"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["place"] == place)
        .collect();
    assert_eq!(systems.len(), 1, "{before}");
    let library_before = fs::read(root.path().join("catalog/library.yaml")).unwrap();
    let written = rpc(
        &app,
        "app.launch-settings.set",
        json!({
            "place":place,
            "path":{"_tag":"CpuMax"},
            "value":70,
            "expectedRevision":before["payload"]["revisions"]["device"]
        }),
    )
    .await;
    assert_eq!(written["_tag"], "Ok", "{written}");
    let after = rpc(&app, "app.launch-settings.snapshot", json!({})).await;
    assert_eq!(after["_tag"], "Ok", "{after}");
    let system = after["payload"]["places"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["place"] == place)
        .unwrap();
    assert_eq!(system["body"]["cpu"]["max"], 70);
    assert_eq!(
        before["payload"]["resolved"], after["payload"]["resolved"],
        "System inspection must not select a game or change Device resolution"
    );
    assert_eq!(
        fs::read(root.path().join("catalog/library.yaml")).unwrap(),
        library_before
    );
}

#[tokio::test]
async fn local_games_uses_the_installed_library_and_preserves_route_failures() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), false);
    let response = rpc(&app, "app.local-games.list", json!({})).await;
    assert_eq!(response["_tag"], "Ok", "{response}");
    assert_eq!(response["payload"]["games"][0]["id"], GAME);
    assert!(response["payload"]["failures"].is_null());
    fs::remove_file(root.path().join("roms/wl4.gba")).unwrap();
    let response = rpc(&app, "app.local-games.list", json!({})).await;
    assert_eq!(response["_tag"], "Ok", "{response}");
    assert!(response["payload"]["games"].as_array().unwrap().is_empty());
    assert!(!response["payload"]["failures"]
        .as_array()
        .unwrap()
        .is_empty());
}

/// The surface host's Device launch settings over the surface host's real `/rpc`:
/// the group comes from korrid's own snapshot, and a row's change lands in
/// device.yaml.
#[tokio::test]
async fn surface_device_launch_settings_write_device_yaml_through_the_surface_host_rpc() {
    let root = tempfile::tempdir().unwrap();
    crate::plugin_test_fixtures::write_gba_library(root.path());
    fs::create_dir(root.path().join("roms")).unwrap();
    fs::write(root.path().join("roms/wl4.gba"), b"rom").unwrap();
    let registry = crate::plugin_test_fixtures::installed(root.path());
    let config = root.path().join("host.toml");
    fs::write(&config, "label = \"rpminiv2\"\n").unwrap();
    let runtime = HostRuntime::from_paths_with_backend(
        &config,
        None,
        root.path().join("private"),
        Arc::new(InMemoryLaunchUnitBackend::default()),
    )
    .with_route_registry(root.path().into(), registry);
    runtime.claim_save_owner();
    let (mut surface_host, _) = crate::app_states(runtime);
    surface_host.surface_host_access = Some(crate::SurfaceHostAccess::new(
        "surface-test",
        "http://127.0.0.1:8099",
        crate::SurfaceHostPermission::Full,
    ));
    let app = crate::surface_host_router_with_surfaces(surface_host, None);
    let call = |method: &'static str, payload: Value| {
        let app = app.clone();
        async move {
            let response = app
                .oneshot(
                    Request::post("/rpc")
                        .extension(axum::extract::ConnectInfo(
                            "127.0.0.1:1234".parse::<std::net::SocketAddr>().unwrap(),
                        ))
                        .header("content-type", "application/json")
                        .header("authorization", "Bearer surface-test")
                        .header("origin", "http://127.0.0.1:8099")
                        .body(Body::from(
                            json!({"_tag": method, "payload": payload}).to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice::<Value>(&bytes).unwrap()["outcome"].clone()
        }
    };
    let declared = call(
        "app.surface.declare",
        json!({"surfaceId": "s", "preferences": {}}),
    )
    .await;
    assert_eq!(declared["_tag"], "Ok", "{declared}");
    let launch_group = |model: &Value| {
        model["settings"]
            .as_array()
            .and_then(|groups| {
                groups
                    .iter()
                    .find(|group| group["title"] == "Launch settings")
            })
            .cloned()
    };
    let model_until = |check: fn(&Value) -> bool| async move {
        let mut last = Value::Null;
        for _ in 0..100 {
            let model = call("app.surface.model", json!({"surfaceId": "s"})).await;
            if check(&model["payload"]) {
                return model["payload"].clone();
            }
            last = model;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("model never matched: {last}");
    };
    let model = model_until(|model| {
        model["settings"].as_array().is_some_and(|groups| {
            groups
                .iter()
                .any(|group| group["title"] == "Launch settings")
        })
    })
    .await;
    assert_eq!(model["launchSettings"], json!({"_tag": "Closed"}));
    let group = launch_group(&model).unwrap();
    let labels: Vec<&str> = group["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["label"].as_str().unwrap())
        .collect();
    assert_eq!(
        labels,
        ["CPU min", "CPU max", "GPU min", "GPU max", "CPU governor"],
        "{group}"
    );
    let cpu_max = &group["items"][1];
    assert_eq!(cpu_max["id"], "launch-device:cpu.max");
    assert_eq!(cpu_max["value"], "Inherit", "{cpu_max}");
    let changed = call(
        "app.surface.request",
        json!({"surfaceId": "s", "request": {"_tag": "ChangeSetting", "settingId": "launch-device:cpu.max", "value": "40"}}),
    )
    .await;
    assert_eq!(changed["_tag"], "Ok", "{changed}");
    let model = model_until(|model| {
        model["settingsStatus"]["_tag"] == "Idle"
            && model["settings"].as_array().is_some_and(|groups| {
                groups.iter().any(|group| {
                    group["title"] == "Launch settings"
                        && group["items"][1]["source"] == "from Device"
                })
            })
    })
    .await;
    assert_eq!(
        launch_group(&model).unwrap()["items"][1]["value"]
            .as_str()
            .unwrap()
            .split(' ')
            .next(),
        Some("40")
    );
    let device: serde_yaml::Value =
        serde_yaml::from_str(&fs::read_to_string(root.path().join("device.yaml")).unwrap())
            .unwrap();
    // korrid keeps the Device place under `host` in device.yaml.
    assert_eq!(
        device["host"]["cpu"]["max"],
        serde_yaml::Value::from(40),
        "{device:?}"
    );
}

#[tokio::test]
async fn a_game_without_a_runner_blocks_only_itself() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), false);
    let path = root.path().join("catalog/library.yaml");
    let mut library = fs::read_to_string(&path).unwrap();
    library.push_str("  no-runner:\n    title: No Runner\n    releases:\n      - id: dos\n        system: dos\n        identity: {kind: hash, value: 'sha1:0123456789abcdef0123456789abcdef01234567'}\n");
    fs::write(&path, library).unwrap();
    let catalog = rpc(&app, "app.catalog.snapshot", json!({})).await;
    assert!(
        catalog["payload"]["failures"]
            .to_string()
            .contains("game no-runner has no installed Linux runner"),
        "{catalog}"
    );
    let refused = rpc(&app, "app.session.prepare", json!({"gameId": "no-runner"})).await;
    assert_eq!(refused["_tag"], "Err", "{refused}");
    assert_eq!(
        refused["payload"]["cause"],
        json!({"_tag": "RunnerNotInstalled"}),
        "{refused}"
    );
    // A game the library does not hold is that situation, whichever code
    // the route read reports it with.
    let unknown = rpc(
        &app,
        "app.session.prepare",
        json!({"gameId": "never-added"}),
    )
    .await;
    assert_eq!(unknown["_tag"], "Err", "{unknown}");
    assert_eq!(
        crate::surface::failure::surface_failure(
            &serde_json::from_value(unknown["payload"].clone()).unwrap(),
            None
        ),
        korri_surface_treaty::SurfaceFailure::GameNotInLibrary,
        "{unknown}"
    );
    let started = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
    assert_eq!(started["_tag"], "Ok", "{started}");
    let status = rpc(&app, "app.session.status", json!({})).await;
    assert_eq!(
        status["payload"]["active"]["title"], "Wario Land 4",
        "{status}"
    );
}

/// Issue #592: after a game was removed, the library listing and every launch
/// settings call failed with another game's "has no installed Linux runner".
/// Each game's route failure belongs to that game alone.
#[tokio::test]
async fn a_game_without_a_runner_fails_neither_the_listing_nor_other_games_launch_settings() {
    let root = tempfile::tempdir().unwrap();
    let app = library(root.path(), false);
    let path = root.path().join("catalog/library.yaml");
    let mut library = fs::read_to_string(&path).unwrap();
    library.push_str("  no-runner:\n    title: No Runner\n    releases:\n      - id: dos\n        system: dos\n        identity: {kind: hash, value: 'sha1:0123456789abcdef0123456789abcdef01234567'}\n");
    fs::write(&path, library).unwrap();

    let listed = rpc(&app, "app.local-games.list", json!({})).await;
    assert_eq!(listed["_tag"], "Ok", "{listed}");
    assert_eq!(listed["payload"]["games"][0]["id"], GAME, "{listed}");
    assert_eq!(
        listed["payload"]["unrouted"],
        json!(["no-runner"]),
        "{listed}"
    );

    let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
    assert_eq!(routes["_tag"], "Ok", "{routes}");
    let own = rpc(
        &app,
        "app.local-games.routes",
        json!({"gameId": "no-runner"}),
    )
    .await;
    assert_eq!(own["_tag"], "Err", "{own}");
    assert!(
        own["payload"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("no-runner")),
        "{own}"
    );

    for game in [GAME, "no-runner"] {
        let shown = rpc(
            &app,
            "app.launch-settings.snapshot",
            json!({"gameId": game}),
        )
        .await;
        assert_eq!(shown["_tag"], "Ok", "{game}: {shown}");
        let expected_layers = if game == GAME {
            "Present"
        } else {
            "Unavailable"
        };
        assert_eq!(
            shown["payload"]["routeLayers"]["_tag"], expected_layers,
            "{game}: {shown}"
        );
        // `korri launch-settings runner --inherit --game <game>`.
        let inherited = rpc(
            &app,
            "app.launch-settings.set",
            json!({
                "place": {"layer": {"_tag": "Game", "id": game}, "scope": {"_tag": "Any"}},
                "path": {"_tag": "Runner"},
                "value": null,
                "expectedRevision": shown["payload"]["revisions"]["games"],
            }),
        )
        .await;
        assert_eq!(inherited["_tag"], "Ok", "{game}: {inherited}");
    }
}

fn steam_library(root: &Path) -> Router {
    crate::plugin_test_fixtures::write_gba_library(root);
    fs::create_dir(root.join("roms")).unwrap();
    fs::write(root.join("roms/wl4.gba"), b"rom").unwrap();
    let registry = crate::plugin_test_fixtures::installed_steam_pair(root);
    library_router(root, registry)
}

/// The id, title, selected and choosable of each runner in launch settings.
async fn runner_rows(app: &Router) -> Vec<(String, String, bool, bool)> {
    let settings = rpc(app, "app.launch-settings.snapshot", json!({"gameId": GAME})).await;
    settings["payload"]["runners"]
        .as_array()
        .unwrap_or_else(|| panic!("{settings}"))
        .iter()
        .map(|runner| {
            (
                runner["id"].as_str().unwrap().to_owned(),
                runner["title"].as_str().unwrap().to_owned(),
                runner["selected"] == json!(true),
                runner["choosable"] == json!(true),
            )
        })
        .collect()
}

/// The engine health is one per korrid process: the Steam route tests take
/// turns with it.
static STEAM_HEALTH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const STEAM_CLIENT: &str = "@korri:steam/steam";
const STEAM_ENGINE: &str = "@korri:steam/engine";

/// Device proof 6: both Steam runners showed as "Steam".
#[tokio::test]
async fn the_steam_runners_carry_their_own_titles() {
    let _turn = STEAM_HEALTH.lock().await;
    let root = tempfile::tempdir().unwrap();
    let app = steam_library(root.path());
    save_runner(root.path(), STEAM_ENGINE);
    assert_eq!(
        runner_rows(&app).await,
        [
            (STEAM_ENGINE.into(), "Steam engine".into(), true, true),
            (STEAM_CLIENT.into(), "Steam client".into(), false, true),
        ]
    );
}

/// Device proof 6 (ADR 0083): an engine runner a host found unusable is no
/// choice, and play of a game set to it falls back to the client runner.
#[tokio::test]
async fn an_unavailable_steam_engine_runner_falls_back_to_the_client_runner() {
    let _turn = STEAM_HEALTH.lock().await;
    let root = tempfile::tempdir().unwrap();
    let app = steam_library(root.path());
    save_runner(root.path(), STEAM_ENGINE);
    assert!(
        runner_rows(&app).await[0].2,
        "the engine runner is selected"
    );

    // A host reports that the engine file is not the pinned build.
    let files = tempfile::tempdir().unwrap();
    fs::write(files.path().join("korri-steam-host"), "host").unwrap();
    fs::write(files.path().join("steamclient.so"), "not the engine").unwrap();
    let plan = crate::steam_engine::host::HostPlan {
        host_program: files.path().join("korri-steam-host"),
        engine: files.path().join("steamclient.so"),
        proton: None,
        account_root: files.path().into(),
        device_name: None,
    };
    let health = crate::steam_engine::health();
    health.observe(
        &plan,
        &crate::steam_engine::protocol::Event::EngineMismatch {},
    );
    let routes = rpc(&app, "app.local-games.routes", json!({"gameId": GAME})).await;
    let rows = runner_rows(&app).await;
    let launched = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
    health.forget();

    let selection = routes["payload"]["selection"].to_string();
    assert!(
        selection.contains(STEAM_CLIENT) && !selection.contains(STEAM_ENGINE),
        "{routes}"
    );
    assert_eq!(
        rows,
        [(STEAM_CLIENT.into(), "Steam client".into(), true, true)]
    );
    assert_eq!(launched["_tag"], "Ok", "{launched}");
    assert_eq!(launched["payload"]["session"]["gameId"], GAME, "{launched}");
}

/// Review C8: an engine runner with no downloaded engine package, or a Steam
/// plugin with no engine host, is held back: the game plays on the client
/// runner, and each says why.
#[tokio::test]
async fn a_missing_engine_package_or_host_holds_the_engine_runner_back() {
    use crate::steam_engine::availability::Unavailable;
    let _turn = STEAM_HEALTH.lock().await;
    let root = tempfile::tempdir().unwrap();
    let app = steam_library(root.path());
    save_runner(root.path(), STEAM_ENGINE);
    let registry = crate::plugin_test_fixtures::installed_steam_pair(root.path());
    assert_eq!(
        crate::steam_engine::held_back(root.path(), &registry, STEAM_ENGINE),
        None
    );
    fs::remove_dir_all(root.path().join("cache/steam/engine-package")).unwrap();
    assert_eq!(
        crate::steam_engine::held_back(root.path(), &registry, STEAM_ENGINE),
        Some(Unavailable::PackageNotDownloaded)
    );
    assert_eq!(
        runner_rows(&app).await,
        [(STEAM_CLIENT.into(), "Steam client".into(), true, true)]
    );
    let launched = rpc(&app, "app.session.prepare", json!({"gameId": GAME})).await;
    assert_eq!(launched["_tag"], "Ok", "{launched}");

    let other = tempfile::tempdir().unwrap();
    let without = crate::plugin_test_fixtures::installed_steam_pair_without_host(other.path());
    assert_eq!(
        crate::steam_engine::held_back(other.path(), &without, STEAM_ENGINE),
        Some(Unavailable::HostMissing)
    );
}

/// ADR 0101: the Ludusavi read over the real host `/rpc`. A Steam game's
/// locations resolve in the owner's Steam engine folder once a real
/// discovery scan found it there; a provider-ref location a person wrote
/// confirms nothing. With no copy of the manifest yet, the read says so
/// and fetches nothing.
#[tokio::test]
async fn ludusavi_locations_resolve_a_steam_game_in_the_owners_proton_prefix() {
    let root = tempfile::tempdir().unwrap();
    let package = tempfile::tempdir().unwrap();
    let steam = crate::plugin_test_fixtures::steam(package.path());
    fs::create_dir_all(root.path().join("catalog")).unwrap();
    fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
    fs::write(
        root.path().join("catalog/library.yaml"),
        "library:\n  alpha-racer:\n    title: Alpha Racer\n    releases:\n      - id: steam\n        system: steam\n        identity: {kind: provider, value: '@korri:steam/100'}\n",
    )
    .unwrap();
    let app = library_router(root.path(), steam.clone());
    let request = json!({"gameId": "alpha-racer"});

    let missing = rpc(&app, "app.ludusavi.locations", request.clone()).await;
    assert_eq!(missing["_tag"], "Err", "{missing}");
    assert_eq!(missing["payload"]["code"], "LudusaviManifestUnavailable");

    let cache = root.path().join("cache/.ludusavi");
    fs::create_dir_all(&cache).unwrap();
    fs::write(
        cache.join("manifest.yaml"),
        "Alpha Racer:\n  files:\n    \"<winLocalAppData>/alpha/Saved\":\n      tags: [config]\n      when: [{os: windows}]\n  steam:\n    id: 100\n",
    )
    .unwrap();
    let not_discovered = "discovery has not found this game installed on this device";
    let reason = |found: &Value| {
        let resolved = &found["payload"]["entry"]["locations"][0]["resolved"][0];
        assert_eq!(resolved["_tag"], "unresolved", "{resolved}");
        resolved["placeholders"][0]["reason"].clone()
    };
    // Discovery has found nothing: the id matches, and the path stays
    // unresolved with the reason.
    let found = rpc(&app, "app.ludusavi.locations", request.clone()).await;
    assert_eq!(found["_tag"], "Ok", "{found}");
    assert_eq!(
        found["payload"]["entry"]["matchedBy"],
        json!({"_tag": "steamApp", "appId": 100})
    );
    assert_eq!(reason(&found), not_discovered);

    let owner = match crate::identity::DeviceIdentity::load_or_create(&root.path().join("private"))
        .unwrap()
        .state()
    {
        crate::identity::IdentityState::Owned {
            owner_public_key, ..
        } => owner_public_key.clone(),
        _ => panic!("the test device has an owner"),
    };
    let steamapps = crate::saves::account_root(root.path(), &owner)
        .unwrap()
        .join("steam-engine/steam/steamapps");
    fs::create_dir_all(&steamapps).unwrap();
    fs::write(
        steamapps.join("appmanifest_100.acf"),
        "\"AppState\" { \"appid\" \"100\" \"name\" \"Alpha Racer\" \"StateFlags\" \"4\" \"installdir\" \"Alpha\" }",
    )
    .unwrap();
    // A location a person wrote, beside an installed appmanifest, is not
    // discovery's evidence.
    fs::write(
        root.path().join("device.yaml"),
        "locations:\n  '@korri:steam/100': [{provider: '@korri:steam', ref: '100'}]\n",
    )
    .unwrap();
    let found = rpc(&app, "app.ludusavi.locations", request.clone()).await;
    assert_eq!(reason(&found), not_discovered);

    // A real scan publishes the location and owns it.
    fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
    crate::discovery::DiscoveryCoordinator::new(root.path(), root.path().join("private"))
        .with_registry_source(crate::plugin_policy::RegistrySource::Selected(Arc::new(
            steam,
        )))
        .rescan(&crate::discovery::DiscoveryOptions::default())
        .unwrap();
    let found = rpc(&app, "app.ludusavi.locations", request).await;
    let resolved = found["payload"]["entry"]["locations"][0]["resolved"][0]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("{found}"));
    let users = root.path().join("users").display().to_string();
    assert!(resolved.starts_with(&users), "{resolved}");
    assert!(
        resolved.ends_with("/steam-engine/steam/steamapps/compatdata/100/pfx/drive_c/users/steamuser/AppData/Local/alpha/Saved"),
        "{resolved}"
    );

    let unknown = rpc(&app, "app.ludusavi.locations", json!({"gameId": "nope"})).await;
    assert_eq!(unknown["payload"]["code"], "GameNotFound", "{unknown}");
}

/// ADR 0100: `app.library.paths` over the real host `/rpc` shows each key of
/// a release program as written and as it resolves for the device owner,
/// korrid's defaults, and why a launch would refuse a path on this device.
#[tokio::test]
async fn library_paths_resolve_each_key_for_the_owner() {
    let root = tempfile::tempdir().unwrap();
    let package = tempfile::tempdir().unwrap();
    let steam = crate::plugin_test_fixtures::steam(package.path());
    fs::create_dir_all(root.path().join("catalog")).unwrap();
    fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
    let library = |paths: &str| {
        format!("library:\n  ico:\n    title: ICO\n    releases:\n      - id: sces-50760\n        system: ps2\n        identity: {{kind: hash, value: 'sha256:d16c7bf6e62bb84049fff1b387108fbd1e6e2cd38ca994ab5310dd9cbf9ba414'}}\n        program: /var/lib/korri/programs/ico/ico\n        paths:\n{paths}")
    };
    fs::write(
        root.path().join("catalog/library.yaml"),
        library("          save: '{saves}/ico-pc/memcard'\n          logs: /var/tmp/ico-logs\n"),
    )
    .unwrap();
    let app = library_router(root.path(), steam);
    let request = json!({"gameId": "ico"});
    let found = rpc(&app, "app.library.paths", request.clone()).await;
    assert_eq!(found["_tag"], "Ok", "{found}");
    let release = &found["payload"]["releases"][0];
    assert_eq!(release["program"], "/var/lib/korri/programs/ico/ico");
    assert!(release.get("problem").is_none(), "{release}");
    let users = root.path().join("users").display().to_string();
    let shown: Vec<(String, String, bool, String)> = release["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let resolved = p["resolved"].as_str().unwrap();
            (
                p["key"].as_str().unwrap().to_owned(),
                p["written"].as_str().unwrap().to_owned(),
                p["default"].as_bool().unwrap(),
                resolved
                    .strip_prefix(&users)
                    .map_or(resolved.to_owned(), |rest| {
                        rest.split_once("/saves/")
                            .or_else(|| rest.split_once("/caches/"))
                            .map_or(rest.to_owned(), |(_, game)| game.to_owned())
                    }),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                "save".into(),
                "{saves}/ico-pc/memcard".into(),
                false,
                "ico/ico-pc/memcard".into()
            ),
            (
                "logs".into(),
                "/var/tmp/ico-logs".into(),
                false,
                "/var/tmp/ico-logs".into()
            ),
            ("cache".into(), "{cache}".into(), true, "ico".into()),
            (
                "cwd".into(),
                "{program-dir}".into(),
                true,
                "/var/lib/korri/programs/ico".into()
            ),
        ]
    );

    // An absolute path outside the account passes the library check and is
    // refused on the device, with the reason.
    fs::write(
        root.path().join("catalog/library.yaml"),
        library("          cache: /var/tmp/ico-cache\n"),
    )
    .unwrap();
    let found = rpc(&app, "app.library.paths", request).await;
    let problem = found["payload"]["releases"][0]["problem"]
        .as_str()
        .unwrap_or_default();
    assert!(
        problem.contains("paths.cache `/var/tmp/ico-cache` must be inside the account folder"),
        "{found}"
    );

    let unknown = rpc(&app, "app.library.paths", json!({"gameId": "nope"})).await;
    assert_eq!(unknown["payload"]["code"], "GameNotFound", "{unknown}");
}

/// ADR 0100/0111: `app.library.program` over the real host `/rpc` adds a
/// release's program with its place args and `paths.save`, answers with the
/// paths view, refuses as a library load does or when the runtime user
/// cannot run the program, and `clear` removes what it added. The rest of
/// the file is unchanged.
#[tokio::test]
async fn library_program_writes_a_release_program_through_korrid() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let package = tempfile::tempdir().unwrap();
    let steam = crate::plugin_test_fixtures::steam(package.path());
    fs::create_dir_all(root.path().join("catalog")).unwrap();
    fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
    let library = root.path().join("catalog/library.yaml");
    let release = |id: &str, hash: char| {
        format!("      - id: {id}\n        system: ps2\n        identity: {{kind: hash, value: 'sha256:{}'}}\n", hash.to_string().repeat(64))
    };
    let original = format!(
        "library:\n  ico:\n    args: {{prepend: [], append: []}}\n    profiles: {{}}\n    title: ICO\n    releases:\n{}  dread:\n    title: Dread\n    # a person's note\n    releases:\n{}{}",
        release("sces-50760", 'a'),
        release("one", 'b'),
        release("two", 'c'),
    );
    fs::write(&library, &original).unwrap();
    let programs = root.path().join("programs");
    fs::create_dir(&programs).unwrap();
    let program = programs.join("ico");
    fs::write(&program, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let program = program.display().to_string();
    let app = library_router(root.path(), steam);
    let yaml = || -> serde_yaml::Value {
        serde_yaml::from_str(&fs::read_to_string(&library).unwrap()).unwrap()
    };

    let set = json!({"gameId": "ico", "change": {"_tag": "set", "program": program,
        "args": ["--disc", "{content}"], "save": "{saves}/memcard"}});
    let found = rpc(&app, "app.library.program", set).await;
    assert_eq!(found["_tag"], "Ok", "{found}");
    assert_eq!(found["payload"]["releases"][0]["program"], program.as_str());
    assert_eq!(
        found["payload"]["releases"][0]["paths"][0]["written"],
        "{saves}/memcard"
    );
    // korrid writes no empty defaults (it wrote them before 2026-12-09).
    let text = fs::read_to_string(&library).unwrap();
    assert!(
        !text.contains("prepend") && !text.contains("profiles"),
        "{text}"
    );
    let written = yaml()["library"]["ico"]["releases"][0].clone();
    assert_eq!(written["program"], program.as_str());
    assert_eq!(
        written["args"],
        serde_yaml::from_str::<serde_yaml::Value>("{append: ['--disc', '{content}']}").unwrap()
    );
    assert_eq!(written["paths"]["save"], "{saves}/memcard");
    assert_eq!(
        yaml()["library"]["dread"],
        serde_yaml::from_str::<serde_yaml::Value>(&original).unwrap()["library"]["dread"]
    );

    // A game with several releases needs one named, and lists them.
    let dread = json!({"gameId": "dread", "change": {"_tag": "set", "program": program}});
    let refused = rpc(&app, "app.library.program", dread.clone()).await;
    assert_eq!(refused["payload"]["code"], "ReleaseRequired", "{refused}");
    assert_eq!(
        refused["payload"]["message"],
        "dread has several releases: one, two. Choose one with --release <id>."
    );
    let mut named = dread.clone();
    named["releaseId"] = json!("three");
    let refused = rpc(&app, "app.library.program", named).await;
    assert_eq!(refused["payload"]["code"], "ReleaseNotFound", "{refused}");

    // The refusals of a library load, with its code and message: the same
    // candidate written by hand fails the load with the same words.
    let before = fs::read_to_string(&library).unwrap();
    let bad =
        json!({"gameId": "ico", "change": {"_tag": "set", "program": program, "save": "memcard"}});
    let refused = rpc(&app, "app.library.program", bad).await;
    assert_eq!(
        refused["payload"]["code"], "LocalConfigReloadFailed",
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&library).unwrap(), before);
    let mut by_hand = yaml();
    by_hand["library"]["ico"]["releases"][0]["paths"]["save"] = "memcard".into();
    fs::write(&library, serde_yaml::to_string(&by_hand).unwrap()).unwrap();
    let load = rpc(&app, "app.library.paths", json!({"gameId": "ico"})).await;
    assert_eq!(load["payload"]["code"], "LocalConfigReloadFailed", "{load}");
    assert_eq!(load["payload"]["message"], refused["payload"]["message"]);
    fs::write(&library, &before).unwrap();
    let relative = json!({"gameId": "ico", "change": {"_tag": "set", "program": "programs/ico"}});
    let refused = rpc(&app, "app.library.program", relative).await;
    assert!(
        refused["payload"]["message"]
            .as_str()
            .unwrap()
            .ends_with("program must be an absolute path without `..`"),
        "{refused}"
    );

    // A missing or non-executable program is refused, and nothing changes.
    let missing =
        json!({"gameId": "ico", "change": {"_tag": "set", "program": "/nonexistent/ico"}});
    let refused = rpc(&app, "app.library.program", missing).await;
    assert_eq!(
        refused["payload"]["code"], "ProgramUnavailable",
        "{refused}"
    );
    fs::set_permissions(&program, fs::Permissions::from_mode(0o644)).unwrap();
    let plain = json!({"gameId": "ico", "change": {"_tag": "set", "program": program}});
    let refused = rpc(&app, "app.library.program", plain).await;
    assert!(
        refused["payload"]["message"]
            .as_str()
            .unwrap()
            .ends_with("it may not execute the file"),
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&library).unwrap(), before);

    let clear = json!({"gameId": "ico", "change": {"_tag": "clear"}});
    let found = rpc(&app, "app.library.program", clear.clone()).await;
    assert_eq!(found["payload"]["releases"], json!([]), "{found}");
    let cleared = yaml()["library"]["ico"]["releases"][0].clone();
    for key in ["program", "paths", "args"] {
        assert!(cleared.get(key).is_none(), "{key}: {cleared:?}");
    }
    let refused = rpc(&app, "app.library.program", clear).await;
    assert_eq!(refused["payload"]["code"], "NoReleaseProgram", "{refused}");
}

/// ADR 0122: accepting a proposed location writes the release's `paths`
/// through the library writer and its checks, in the list form, and keeps
/// the game's write folder in the release's `env`; rejecting records the
/// location in `rejectedLocations`; the "no saves" mark is the release's
/// `noSaves` and round-trips through the library file.
#[tokio::test]
async fn save_proposals_are_accepted_through_the_library_checks() {
    let root = tempfile::tempdir().unwrap();
    let package = tempfile::tempdir().unwrap();
    let steam = crate::plugin_test_fixtures::steam(package.path());
    fs::create_dir_all(root.path().join("catalog")).unwrap();
    fs::write(root.path().join("device.yaml"), "{}\n").unwrap();
    let library = root.path().join("catalog/library.yaml");
    fs::write(
        &library,
        format!(
            "library:\n  ico:\n    title: ICO\n    releases:\n      - id: sces\n        system: ps2\n        identity: {{kind: hash, value: 'sha256:{}'}}\n        program: /var/lib/korri/programs/ico/ico\n        paths: {{logs: '{{saves}}/logs'}}\n",
            "a".repeat(64)
        ),
    )
    .unwrap();
    fs::create_dir_all(root.path().join("private")).unwrap();
    let location = |path: &str, kind: &str| json!({"path": path, "kind": kind, "why": "Saves."});
    fs::write(
        root.path().join("private/save-detection.json"),
        json!({"games": {"ico": {"proposal": {"releaseId": "sces", "pluginId": "@korri:save-detection",
            "locations": [location("{saves}/memcard", "save"), location("{saves}/logs/x", "save"),
                location("{saves}/states", "savestate")]}}}})
        .to_string(),
    )
    .unwrap();
    let app = library_router(root.path(), steam);
    let call = |payload: Value| rpc(&app, "app.saves.detection", payload);

    let listed = call(json!({"_tag": "List"})).await;
    assert_eq!(listed["_tag"], "Ok", "{listed}");
    assert_eq!(
        listed["payload"]["games"][0]["proposal"]["locations"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    let accepted =
        call(json!({"_tag": "Accept", "gameId": "ico", "path": "{saves}/memcard"})).await;
    assert_eq!(accepted["_tag"], "Ok", "{accepted}");
    let written = &accepted["payload"]["libraryPaths"]["releases"][0]["paths"];
    assert!(
        written
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path["key"] == "save" && path["written"] == "{saves}/memcard"),
        "{written}"
    );

    // A log folder inside a save fails the library's own check; nothing changes.
    let before = fs::read_to_string(&library).unwrap();
    let refused = call(json!({"_tag": "Accept", "gameId": "ico", "path": "{saves}/logs/x"})).await;
    assert_eq!(
        refused["payload"]["code"], "LocalConfigReloadFailed",
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&library).unwrap(), before);
    let rejected = call(json!({"_tag": "Reject", "gameId": "ico", "path": "{saves}/logs/x"})).await;
    let yaml =
        || -> Value { serde_yaml::from_str(&fs::read_to_string(&library).unwrap()).unwrap() };
    assert_eq!(
        yaml()["library"]["ico"]["releases"][0]["rejectedLocations"],
        json!(["{saves}/logs/x"])
    );
    assert_eq!(
        rejected["payload"]["games"][0]["proposal"]["locations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let accepted = call(json!({"_tag": "Accept", "gameId": "ico", "path": "{saves}/states"})).await;
    assert_eq!(accepted["_tag"], "Ok", "{accepted}");
    assert_eq!(accepted["payload"]["games"], json!([]));
    let release = yaml()["library"]["ico"]["releases"][0].clone();
    assert_eq!(
        release["paths"],
        json!({"logs": "{saves}/logs", "save": ["{saves}/memcard"], "states": ["{saves}/states"]})
    );
    assert_eq!(
        release["env"],
        json!({"XDG_DATA_HOME": "{saves}/save", "XDG_CONFIG_HOME": "{saves}/save"})
    );
    let again = call(json!({"_tag": "Accept", "gameId": "ico", "path": "{saves}/states"})).await;
    assert_eq!(again["payload"]["code"], "NoSuchProposal", "{again}");

    let unknown = call(json!({"_tag": "NoSaves", "gameId": "absent", "mark": true})).await;
    assert_eq!(unknown["payload"]["code"], "GameNotFound", "{unknown}");
    let marked = call(json!({"_tag": "NoSaves", "gameId": "ico", "mark": true})).await;
    assert_eq!(
        marked["payload"]["games"],
        json!([{"gameId": "ico", "noSaves": true}])
    );
    assert_eq!(
        yaml()["library"]["ico"]["releases"][0]["noSaves"],
        json!(true)
    );
    let detection = root.path().join("private/save-detection.json");
    assert!(!fs::read_to_string(&detection).unwrap().contains("noSaves"));
    let listed = call(json!({"_tag": "List"})).await;
    assert_eq!(listed["payload"]["games"], marked["payload"]["games"]);
    let cleared = call(json!({"_tag": "NoSaves", "gameId": "ico", "mark": false})).await;
    assert_eq!(cleared["payload"]["games"], json!([]), "{cleared}");
    assert!(yaml()["library"]["ico"]["releases"][0]
        .get("noSaves")
        .is_none());
}
