use super::super::{load_plugin_source, PluginRegistry};

const HANDLERS: &str = "export const handlers = {'podcasts.list': () => [], 'episodes.list': () => [], 'release.resolve-stream': () => ({url: 'https://a.example/x'}), 'playback.report': () => null};";
const SOURCE: &str =
    "export const listening = {'@dev:ossicle': {id: '@dev:ossicle', title: 'Ossicle'}};";

fn load(namespace: &str, body: &str) -> Result<super::super::Plugin, String> {
    load_plugin_source(namespace, &format!("export const name = 'ossicle'; {body}"))
        .map_err(|error| error.to_string())
}

#[test]
fn a_listening_source_decodes_like_a_provider_and_the_registry_lists_it() {
    let plugin = load("@dev", &format!("{SOURCE} {HANDLERS}")).unwrap();
    let registry = PluginRegistry::new(vec![plugin], ["@dev:ossicle".into()]).unwrap();
    let sources = registry.listening_sources();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].0.id, "@dev:ossicle");
    assert_eq!(sources[0].0.title, "Ossicle");
    assert_eq!(sources[0].1, "@dev:ossicle");
    assert!(registry.listening_source("@dev:ossicle").is_some());
    assert!(registry.listening_source("@dev:other").is_none());
    // A source is not an acquisition provider.
    assert!(registry.acquisition_provider("@dev:ossicle").is_none());
}

#[test]
fn a_listening_source_needs_its_four_handlers_a_title_and_a_matching_id() {
    for missing in [
        "podcasts.list",
        "episodes.list",
        "release.resolve-stream",
        "playback.report",
    ] {
        let handlers = format!(
            "export const handlers = {{{}}};",
            [
                "podcasts.list",
                "episodes.list",
                "release.resolve-stream",
                "playback.report"
            ]
            .iter()
            .filter(|name| **name != missing)
            .map(|name| format!("'{name}': () => null"))
            .collect::<Vec<_>>()
            .join(", ")
        );
        let error = load("@dev", &format!("{SOURCE} {handlers}")).unwrap_err();
        assert!(error.contains(missing), "{error}");
    }
    for record in [
        "{'@dev:ossicle': {id: '@dev:ossicle'}}",
        "{'@dev:ossicle': {title: ' '}}",
        "{'@dev:ossicle': {id: '@dev:other', title: 'O'}}",
        "{'ossicle': {title: 'O'}}",
        "{'@dev:ossicle': {title: 'O', url: 'x'}}",
    ] {
        assert!(
            load(
                "@dev",
                &format!("export const listening = {record}; {HANDLERS}")
            )
            .is_err(),
            "{record}"
        );
    }
    // The id may be left out, as for a provider.
    load(
        "@dev",
        &format!("export const listening = {{'@dev:ossicle': {{title: 'O'}}}}; {HANDLERS}"),
    )
    .unwrap();
}

#[test]
fn hosts_are_admitted_only_for_a_dev_plugin_and_only_as_dns_names() {
    let hosts = "export const hosts = ['ossicle.example.net'];";
    load("@dev", hosts).unwrap();
    // The proof's MagicDNS name, a tailnet address (ADR 0113 build).
    load(
        "@dev",
        "export const hosts = ['aka.hummingbird-lake.ts.net'];",
    )
    .unwrap();
    assert!(
        load("@dev", "export const hosts = ['aka'];").is_err(),
        "two labels at least"
    );
    for namespace in ["@korri", "@simon"] {
        let error = load(namespace, hosts).unwrap_err();
        assert!(
            error.contains("only an owner-placed folder may declare hosts"),
            "{error}"
        );
    }
    // A package declares hosts through its manifest, never through JS.
    assert!(load("@korri", "export const hosts = [];").is_err());
    for bad in [
        "['localhost']",
        "['10.0.0.2']",
        "['Ossicle.example.net']",
        "['*.example.net']",
        "['a.example.net:8080']",
        "['https://a.example.net']",
        "['a.example.net', 'a.example.net']",
        "'a.example.net'",
    ] {
        assert!(
            load("@dev", &format!("export const hosts = {bad};")).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn players_name_a_program_path_and_the_first_enabled_one_is_listenings() {
    let player = load(
        "@dev",
        "export const players = {gst: {program: 'player/run'}, other: {program: 'player/alt'}};",
    )
    .unwrap();
    let registry = PluginRegistry::new(vec![player], ["@dev:ossicle".into()]).unwrap();
    let chosen = registry.listening_player().unwrap();
    assert_eq!(chosen.id, "@dev:ossicle/gst");
    assert_eq!(chosen.program, "player/run");
    for bad in [
        "{gst: {program: 'player'}}",
        "{gst: {program: '@korri:x/player/run'}}",
        "{gst: {program: 'player/run', args: []}}",
        "{gst: {}}",
        "{'Bad Key': {program: 'player/run'}}",
    ] {
        assert!(
            load("@dev", &format!("export const players = {bad};")).is_err(),
            "{bad}"
        );
    }
    let none = load("@dev", "").unwrap();
    let registry = PluginRegistry::new(vec![none], ["@dev:ossicle".into()]).unwrap();
    assert!(registry.listening_player().is_none());
}

#[test]
fn a_player_program_is_a_file_of_its_own_package() {
    let files = std::collections::BTreeMap::from([(
        "player/run".to_owned(),
        std::path::PathBuf::from("/nix/store/x/bin/player"),
    )]);
    let declared = |program: &str| serde_json::json!({"players": {"gst": {"program": program}}});
    crate::plugin_references::validate_files(declared("player/run"), &files).unwrap();
    assert_eq!(
        crate::plugin_references::validate_files(declared("player/other"), &files).unwrap_err(),
        "player gst requires file player/other in its own package"
    );
}

#[test]
fn credential_host_is_one_exact_dev_host() {
    let hosts = "export const hosts=[\"music.example.org\"];";
    for host in [
        "music.example.org",
        "other.example.org",
        "*.example.org",
        "10.0.0.1",
        "music.example.org:443",
    ] {
        let plugin = format!("{hosts} export const credentialHost={host:?};");
        assert_eq!(load("@dev", &plugin).is_ok(), host == "music.example.org");
        assert!(load("@other", &plugin).is_err());
    }
}
