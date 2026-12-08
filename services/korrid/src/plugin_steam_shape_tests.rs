use super::*;
use crate::plugin_test_fixtures::steam_source;

/// ADR 0083 and ADR 0045: the Steam plugin, with full ids only, loads in
/// any namespace.
#[test]
fn the_steam_plugin_loads_with_full_ids_in_any_namespace() {
    for namespace in ["@korri", "@other"] {
        let plugin = load_plugin_source(namespace, &steam_source(namespace)).unwrap();
        let p = format!("{namespace}:steam");
        assert_eq!(
            plugin.artifacts["engine-package"].id,
            format!("{p}/engine-package")
        );
        assert_eq!(
            plugin.runners["engine"].artifacts,
            [format!("{p}/engine-package")]
        );
        assert_eq!(plugin.runners["engine"].id, format!("{p}/engine"));
        assert_eq!(plugin.discovery[0].id, format!("{p}/installed-apps"));
        // No `providers` export: korrid admits the engine-backed provider `P`.
        assert!(plugin.acquisition_providers.contains(&p), "{namespace}");
        assert!(plugin.providers.contains_key(&p));
    }
}

/// One shape: a local discovery id, an artifact with no id, or another
/// plugin's id is refused.
#[test]
fn a_local_or_foreign_id_is_refused() {
    let full = steam_source("@other");
    for (what, source) in [
        (
            "local discovery id",
            full.replace("\"@other:steam/installed-apps\"", "\"installed-apps\""),
        ),
        (
            "artifact without id",
            full.replace("    id: \"@other:steam/engine-package\",\n", ""),
        ),
        (
            "foreign artifact id",
            full.replace(
                "id: \"@other:steam/engine-package\"",
                "id: \"@korri:steam/engine-package\"",
            ),
        ),
    ] {
        assert_ne!(source, full, "{what}");
        assert!(load_plugin_source("@other", &source).is_err(), "{what}");
    }
    // A runner's bare key is not resolved: the registry refuses it.
    let bare = full.replace(
        "artifacts: [\"@other:steam/engine-package\"]",
        "artifacts: [\"engine-package\"]",
    );
    assert_ne!(bare, full);
    let plugin = load_plugin_source("@other", &bare).unwrap();
    assert_eq!(plugin.runners["engine"].artifacts, ["engine-package"]);
    assert!(PluginRegistry::new(vec![plugin], vec!["@other:steam".into()]).is_err());
}

/// ADR 0083: Steam powers go to the single enabled plugin named steam.
/// With two enabled, none: no provider, no installed-apps reads, no
/// engine runner route.
#[test]
fn two_enabled_plugins_named_steam_get_no_steam_powers() {
    let load = |namespace: &str| load_plugin_source(namespace, &steam_source(namespace)).unwrap();
    let one = PluginRegistry::new(
        vec![load("@korri"), load("@other")],
        vec!["@other:steam".into()],
    )
    .unwrap();
    assert_eq!(one.steam_plugin(), Some("@other:steam"));
    assert_eq!(
        crate::steam_engine::steam_plugin(&one).as_deref(),
        Some("@other:steam")
    );
    assert!(one
        .acquisition_providers()
        .any(|(p, _)| p.id == "@other:steam"));
    assert_eq!(one.discovery_providers().count(), 1);

    let two = PluginRegistry::new(
        vec![load("@korri"), load("@other")],
        vec!["@korri:steam".into(), "@other:steam".into()],
    )
    .unwrap();
    assert_eq!(two.steam_plugin(), None);
    assert_eq!(crate::steam_engine::steam_plugin(&two), None);
    assert_eq!(two.acquisition_providers().count(), 0);
    assert_eq!(two.discovery_providers().count(), 0);
    for runner in ["@korri:steam/engine", "@other:steam/engine"] {
        assert_eq!(
            crate::steam_engine::held_back(std::path::Path::new("/nonexistent"), &two, runner),
            Some(crate::steam_engine::availability::Unavailable::SteamPluginAmbiguous)
        );
    }
    // The client runners are ordinary runners and stay.
    assert!(two.runners().contains_key("@other:steam/steam"));
}

/// A Steam plugin's `providers` export must carry claims handlers like
/// any other: korrid admits the engine-backed provider itself.
#[test]
fn a_steam_providers_export_without_handlers_is_refused() {
    let source = steam_source("@other").replace(
        "export const title = \"Steam\"",
        "export const title = \"Steam\"\nexport const providers = { \"@other:steam\": { title: \"Steam\" } }",
    );
    assert!(load_plugin_source("@other", &source).is_err());
}

/// Only a plugin named `steam` that declares the engine runner is the
/// engine-backed provider.
#[test]
fn only_the_steam_plugin_with_an_engine_runner_is_a_provider_without_handlers() {
    let full = steam_source("@other");
    let not_steam = full
        .replace(
            "export const name = \"steam\"",
            "export const name = \"steamy\"",
        )
        .replace(
            "{ id: \"@other:steam/installed-apps\", title: \"Steam installed apps\" }",
            "",
        )
        .replace("@other:steam/", "@other:steamy/");
    let plugin = load_plugin_source("@other", &not_steam).unwrap();
    assert!(plugin.acquisition_providers.is_empty());
    let no_engine = full.replace(
        "  engine: { program: \"steam-engine-session\", systems: [\"steam\"], artifacts: [\"@other:steam/engine-package\"] },\n",
        "",
    );
    assert_ne!(no_engine, full);
    assert!(load_plugin_source("@other", &no_engine)
        .unwrap()
        .acquisition_providers
        .is_empty());
}
