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
fn hosts_and_credential_host_are_no_export() {
    // ADR 0117: no network allow-lists.
    for export in [
        "export const hosts = ['ossicle.example.net'];",
        "export const credentialHost = 'ossicle.example.net';",
    ] {
        let error = load("@dev", export).unwrap_err();
        assert!(error.contains("unsupported plugin export"), "{error}");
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

const WATCHING: &str = "export const watching = {'@dev:jellyfin': {title: 'Jellyfin'}};";
const ALWAYS: [&str; 5] = [
    "resume.list",
    "release.resolve-stream",
    "playback.report",
    "played.set",
    "search",
];

fn watching_handlers(families: &[&str]) -> String {
    let names: Vec<String> = families
        .iter()
        .chain(ALWAYS.iter())
        .map(|name| format!("'{name}': () => null"))
        .collect();
    format!("export const handlers = {{{}}};", names.join(", "))
}

#[test]
fn a_watching_source_offers_the_movie_or_show_family_and_the_five_handlers() {
    for family in [
        &["movies.list"][..],
        &["shows.list", "seasons.list", "episodes.list"][..],
    ] {
        let plugin = load("@dev", &format!("{WATCHING} {}", watching_handlers(family))).unwrap();
        let registry = PluginRegistry::new(vec![plugin], ["@dev:ossicle".into()]).unwrap();
        let (source, owner) = registry.watching_source("@dev:jellyfin").unwrap();
        assert_eq!((source.title.as_str(), owner), ("Jellyfin", "@dev:ossicle"));
        assert!(registry.listening_sources().is_empty());
        assert!(registry.declares_sources("@dev:ossicle"));
    }
    // Half a show family and no movies: refused.
    let error = load(
        "@dev",
        &format!("{WATCHING} {}", watching_handlers(&["shows.list"])),
    )
    .unwrap_err();
    assert!(error.contains("seasons.list"), "{error}");
    for missing in ALWAYS {
        let mut handlers = watching_handlers(&["movies.list"]);
        handlers = handlers.replace(&format!("'{missing}': () => null"), "'x': () => null");
        let error = load("@dev", &format!("{WATCHING} {handlers}")).unwrap_err();
        assert!(error.contains(missing), "{error}");
    }
    let error = load(
        "@dev",
        &format!(
            "export const watching = {{'jellyfin': {{title: 'J'}}}}; {}",
            watching_handlers(&["movies.list"])
        ),
    )
    .unwrap_err();
    assert!(error.contains("watching"), "{error}");
}

#[test]
fn listening_takes_the_first_audio_player_and_watching_the_first_video_player() {
    let players = load(
        "@dev",
        "export const players = {a: {program: 'video/run', video: true}, b: {program: 'audio/run'}, c: {program: 'video/alt', video: true}};",
    )
    .unwrap();
    let registry = PluginRegistry::new(vec![players], ["@dev:ossicle".into()]).unwrap();
    assert_eq!(registry.listening_player().unwrap().id, "@dev:ossicle/b");
    let video = registry.watching_player().unwrap();
    assert_eq!((video.id.as_str(), video.video), ("@dev:ossicle/a", true));
    let audio_only = load(
        "@dev",
        "export const players = {b: {program: 'audio/run'}};",
    )
    .unwrap();
    let registry = PluginRegistry::new(vec![audio_only], ["@dev:ossicle".into()]).unwrap();
    assert!(registry.watching_player().is_none());
    assert!(load(
        "@dev",
        "export const players = {a: {program: 'v/run', video: 'yes'}};"
    )
    .is_err());
}
