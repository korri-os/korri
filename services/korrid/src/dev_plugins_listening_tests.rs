//! A plugin folder's `hosts` and `players` (ADR 0113).
use super::tests::{tree, write_plugin};
use super::*;

#[test]
fn a_dev_folder_reaches_the_hosts_it_names_and_a_product_folder_is_refused_them() {
    let source = "export const name = 'ossicle'\n\
        export const credentialHost = 'ossicle.example.net'\n\
        export const hosts = ['ossicle.example.net']\n\
        export const programs = { player: { nix: { flake: 'path:/x#player' }, paths: { run: 'bin/player' } } }\n\
        export const players = { gst: { program: 'player/run' } }";
    let programs = r#"{"player":{"nix":"/nix/store/abc-player"}}"#;
    let (root, owner) = tree();
    write_plugin(root.path(), "ossicle", source, programs);
    let packages = packages_in(root.path(), owner);
    assert_eq!(packages[0].hosts, ["ossicle.example.net"]);
    let registry = crate::plugin::PluginRegistry::from_installed(packages).unwrap();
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
    let error = crate::plugin::PluginRegistry::from_installed(packages)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("only a @dev plugin may declare hosts"),
        "{error}"
    );
}
