//! A plugin folder's `players` (ADR 0113); no `hosts` (ADR 0117).
use super::tests::{tree, write_plugin};
use super::*;

#[test]
fn player_trust_follows_the_placement_not_the_publisher_name() {
    let source = "export const name = 'ossicle'\n\
        export const listening = {'@dev:ossicle': {title:'Ossicle'}};\n\
        export const handlers = {'podcasts.list':()=>[], 'episodes.list':()=>[], 'playback.report':()=>null, 'release.resolve-stream':()=>null};\n\
        export const programs = { player: { nix: { flake: 'path:/x#player' }, paths: { run: 'bin/player' } } }\n\
        export const players = { gst: { program: 'player/run' } }";
    let programs = r#"{"player":{"nix":"/nix/store/abc-player"}}"#;
    let (root, owner) = tree();
    write_plugin(root.path(), "ossicle", source, programs);
    let packages = packages_in(root.path(), owner);
    let (registry, left_out) =
        crate::plugin_policy::registry_from(Ok(vec![]), vec![], packages).unwrap();
    assert!(left_out.is_empty());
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
    assert!(registry.listening_player().unwrap().trusted);
    // The same bytes and namespace, now coming from the host snapshot.
    let (registry, _) = crate::plugin_policy::registry_from(Ok(packages), vec![], vec![]).unwrap();
    assert!(registry
        .listening_player()
        .is_none_or(|player| !player.trusted));
}
