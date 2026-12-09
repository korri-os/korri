//! A plugin folder's `hosts` and `players` (ADR 0113).
use super::tests::{tree, write_plugin};
use super::*;

#[test]
fn network_exports_and_player_trust_follow_the_placement_not_the_publisher_name() {
    let source = "export const name = 'ossicle'\n\
        export const credentialHost = 'ossicle.example.net'\n\
        export const hosts = ['ossicle.example.net']\n\
        export const listening = {'@dev:ossicle': {title:'Ossicle'}};\n\
        export const handlers = {'podcasts.list':()=>[], 'episodes.list':()=>[], 'playback.report':()=>null, 'release.resolve-stream':()=>null};\n\
        export const programs = { player: { nix: { flake: 'path:/x#player' }, paths: { run: 'bin/player' } } }\n\
        export const players = { gst: { program: 'player/run' } }";
    let programs = r#"{"player":{"nix":"/nix/store/abc-player"}}"#;
    let (root, owner) = tree();
    write_plugin(root.path(), "ossicle", source, programs);
    let packages = packages_in(root.path(), owner);
    assert_eq!(packages[0].hosts, ["ossicle.example.net"]);
    let (registry, left_out) =
        crate::plugin_policy::registry_from(Ok(vec![]), vec![], packages).unwrap();
    assert!(left_out.is_empty());
    assert_eq!(
        registry.plugin_hosts("@dev:ossicle"),
        ["ossicle.example.net"]
    );
    assert_eq!(
        registry.plugin_credential_host("@dev:ossicle"),
        Some("ossicle.example.net")
    );
    let player = registry.listening_player().unwrap();
    assert_eq!(
        registry
            .installed_file(&player.id, &player.program)
            .unwrap(),
        PathBuf::from("/nix/store/abc-player/bin/player")
    );
    let (product, owner) = tree();
    write_plugin(product.path(), "ossicle", source, programs);
    fs::write(product.path().join("ossicle/namespace"), "@simonwjackson\n").unwrap();
    let (packages, _) = scan(product.path(), owner, Namespace::Recorded);
    let (registry, left_out) =
        crate::plugin_policy::registry_from(Ok(vec![]), packages.clone(), vec![]).unwrap();
    assert!(left_out.is_empty());
    assert_eq!(
        registry.listening_source("@dev:ossicle").unwrap().1,
        "@simonwjackson:ossicle"
    );
    assert_eq!(
        registry.plugin_credential_host("@simonwjackson:ossicle"),
        Some("ossicle.example.net")
    );
    assert!(registry.listening_player().unwrap().trusted);
    // The same bytes and namespace, now coming from the host snapshot.
    let (registry, left_out) =
        crate::plugin_policy::registry_from(Ok(packages), vec![], vec![]).unwrap();
    assert!(left_out
        .iter()
        .any(|e| e.contains("only an owner-placed folder")));
    assert!(registry.listening_player().is_none());
}
