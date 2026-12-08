use korrid::{
    plugin::{load_plugin_source, PluginRegistry, SessionControlEffect},
    plugin_installation::EnabledPackage,
};
use std::{collections::BTreeMap, fs, path::Path};

const MGBA_PLUGIN: &str = GENERATED_CORE;

const LINUX_RETROARCH_PLUGIN: &str = include_str!("../examples/retroarch.plugin.ts");
const GENERATED_CORE: &str = include_str!("../examples/libretro-core.plugin.ts");
const RETROARCH_HELPER: &str = include_str!("../examples/libretro-retroarch.ts");

#[test]
fn publisher_identity_comes_from_composition_not_module_source() {
    let source = "export const name = 'clock'; export const title = 'Clock';";
    let plugin = load_plugin_source("@owner", source).unwrap();
    assert_eq!(plugin.id(), "@owner:clock");
    assert!(load_plugin_source(
        "@owner",
        &format!("{source} export const namespace = '@korri';")
    )
    .is_err());
}

#[test]
fn retroarch_is_a_scoped_family_not_an_executable_dependency() {
    let plugin = load_plugin_source("@korri", LINUX_RETROARCH_PLUGIN).unwrap();
    let registry = PluginRegistry::new(vec![plugin], ["@korri:retroarch".into()]).unwrap();
    assert_eq!(
        registry.families()["@korri:retroarch"].title.as_deref(),
        Some("RetroArch")
    );
    assert!(registry.runners().is_empty());
}

/// The generated core re-exports its handlers from a sibling module, so it only
/// loads as part of a package. These two tests load one source on its own, so
/// they drop the re-export and keep every declaration the assertions read.
fn standalone_core() -> String {
    MGBA_PLUGIN.replace(
        "export { handlers } from \"./retroarch\"",
        "export const handlers = { \"launch.prepare\": () => ({ command: \"retroarch\", args: [] }) }",
    )
}

#[test]
fn content_rules_are_independent_of_runners() {
    let source = "export const name = 'content'; export const systems = { gba: { content: { extensions: ['gba'] } } };";
    let plugin = load_plugin_source("@korri", source).unwrap();
    let registry = PluginRegistry::new(vec![plugin], ["@korri:content".into()]).unwrap();
    assert_eq!(registry.content_rules("gba").unwrap().extensions, ["gba"]);
    assert!(registry.runners().is_empty());
}

#[test]
fn disabled_plugins_reserve_runner_identities_without_enabling_them() {
    let mgba = load_plugin_source("@korri", &standalone_core()).unwrap();
    let registry = PluginRegistry::new(vec![mgba], Vec::new()).unwrap();
    assert!(registry.runners().is_empty());
    assert!(registry.owns_registered_runner_id("@korri:mgba/mgba"));
    assert!(registry.owns_registered_system_id("gba"));
}

/// ADR 0045: a family's id is its plugin's id. A stranger may join any family,
/// but can only name its own: the claim is the plugin's own id.
#[test]
fn a_family_is_named_by_its_plugin() {
    let declare = |name: &str, key: &str, record: &str| {
        format!("export const name = '{name}'; export const families = {{ {key}: {record} }};")
    };
    let family_ids = |namespace: &str, source: &str| {
        let plugin = load_plugin_source(namespace, source).unwrap();
        let id = plugin.id().to_owned();
        let registry = PluginRegistry::new(vec![plugin], vec![id]).unwrap();
        registry.families().keys().cloned().collect::<Vec<_>>()
    };
    let retroarch = declare("retroarch", "retroarch", "{ title: 'RetroArch' }");
    assert_eq!(family_ids("@korri", &retroarch), ["@korri:retroarch"]);
    assert_eq!(family_ids("@dev", &retroarch), ["@dev:retroarch"]);
    let other_key = declare("ra", "retroarch", "{ title: 'Mine' }");
    assert!(load_plugin_source("@korri", &other_key).is_err());
    let authored = declare("retroarch", "retroarch", "{ id: '@korri:retroarch' }");
    let error = load_plugin_source("@korri", &authored)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("family retroarch: id is derived; remove it"),
        "{error}"
    );

    // Joining stays open: a stranger's runner still references @korri:retroarch.
    let joiner = "export const name = 'ppsspp'; \
         export const systems = { psp: { title: 'PSP' } }; \
         export const runners = { ppsspp: { \
             family: '@korri:retroarch', command: 'ppsspp', systems: ['psp'] } };";
    let plugin = load_plugin_source("@alice", joiner).unwrap();
    let registry = PluginRegistry::new(vec![plugin], ["@alice:ppsspp".into()]).unwrap();
    assert_eq!(
        registry.runners()["@alice:ppsspp/ppsspp"].family.as_deref(),
        Some("@korri:retroarch")
    );
}

fn install(root: &Path, id: &str, source: &str, files: &[&str]) -> EnabledPackage {
    let package = root.join(id.replace(['@', ':'], "-"));
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("plugin.ts"), source).unwrap();
    let mut sources = vec!["plugin.ts".to_owned()];
    if source.contains("./retroarch") {
        fs::write(package.join("retroarch.ts"), RETROARCH_HELPER).unwrap();
        // The catalogue generates this module from the pinned program's own
        // source; the helper answers settings.describe and validate from it.
        fs::write(
            package.join("settings.ts"),
            "export const version = \"1.22.2\"\nexport const keys = {\n  video_vsync: \"Boolean\",\n}\n",
        )
        .unwrap();
        sources.push("retroarch.ts".to_owned());
        sources.push("settings.ts".to_owned());
    }
    EnabledPackage {
        id: id.to_owned(),
        package,
        files: files
            .iter()
            .map(|key| ((*key).to_owned(), root.join(format!("{id}-{key}"))))
            .collect::<BTreeMap<_, _>>(),
        entry: "plugin.ts".into(),
        sources,
        requires: Vec::new(),
        hosts: vec![],
        credential_host: None,
        credential_token_url: None,
    }
}

/// The plugin repository's generator emits one shape for every catalogue
/// entry. The committed mGBA fixture holds core's consumer tests to that shape.
/// Deriving the second core from it keeps one source of truth for what a
/// generated plugin looks like. The identifiers match the real snes9x2010
/// catalogue entry.
fn second_generated_core() -> String {
    GENERATED_CORE
        .replace("mgba", "snes9x2010")
        .replace("gba", "snes")
        .replace("extensions: [\"snes\"]", "extensions: [\"sfc\"]")
        .replace("mGBA", "Snes9x 2010")
        .replace("Game Boy Advance", "Super Nintendo")
}

/// The catalogue's whole promise: install two cores of one family and both work.
/// This broke on hardware once, so it is held by a test and not by a device.
#[test]
fn two_cores_of_one_family_coexist() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let registry = PluginRegistry::from_installed(vec![
        install(root, "@korri:retroarch", LINUX_RETROARCH_PLUGIN, &[]),
        install(
            root,
            "@korri:mgba",
            GENERATED_CORE,
            &["retroarch", "autoconfig", "mgba"],
        ),
        install(
            root,
            "@korri:snes9x2010",
            &second_generated_core(),
            &["retroarch", "autoconfig", "snes9x2010"],
        ),
    ])
    .unwrap();

    // One family record, declared once, shared by both runners.
    assert_eq!(
        registry.families()["@korri:retroarch"].title.as_deref(),
        Some("RetroArch")
    );
    for runner_id in ["@korri:mgba/mgba", "@korri:snes9x2010/snes9x2010"] {
        let runner = &registry.runners()[runner_id];
        assert_eq!(runner.family.as_deref(), Some("@korri:retroarch"));
        assert_eq!(runner.program.as_deref(), Some("retroarch"));
    }
    // Each core resolves its own frontend and its own core file from its own
    // package. Two installed cores share no file, so neither can break the other.
    registry.native_runner("@korri:mgba/mgba").unwrap();
    registry
        .native_runner("@korri:snes9x2010/snes9x2010")
        .unwrap();
    assert_ne!(
        registry
            .installed_file("@korri:mgba/mgba", "retroarch")
            .unwrap(),
        registry
            .installed_file("@korri:snes9x2010/snes9x2010", "retroarch")
            .unwrap()
    );

    // Systems identify content independently of runner availability.
    assert_eq!(registry.content_rules("gba").unwrap().extensions, ["gba"]);
    assert_eq!(registry.content_rules("snes").unwrap().extensions, ["sfc"]);

    // Both cores declare the same closed RetroArch effects; neither can
    // supply an arbitrary command through the declaration.
    for (control_id, effect) in [
        (
            "@korri:mgba/open-menu",
            SessionControlEffect::RetroarchOpenMenu,
        ),
        ("@korri:mgba/quit", SessionControlEffect::RetroarchQuit),
        (
            "@korri:snes9x2010/open-menu",
            SessionControlEffect::RetroarchOpenMenu,
        ),
        (
            "@korri:snes9x2010/quit",
            SessionControlEffect::RetroarchQuit,
        ),
    ] {
        assert_eq!(registry.session_controls()[control_id].effect, effect);
    }
}

/// ADR 0045: a control is named by its key and owned by its plugin's own
/// runner, named by key; an authored id or a full owner id is refused.
#[test]
fn controls_are_named_by_key_and_owned_by_a_local_runner() {
    let root = tempfile::tempdir().unwrap();
    let load = |source: &str| {
        let files = ["retroarch", "autoconfig", "mgba"];
        PluginRegistry::from_installed(vec![install(root.path(), "@alice:mgba", source, &files)])
    };
    let registry = load(MGBA_PLUGIN).unwrap();
    let control = &registry.session_controls()["@alice:mgba/open-menu"];
    assert_eq!(control.owner.id, "@alice:mgba/mgba");
    assert!(registry.session_controls().contains_key("@alice:mgba/quit"));
    for (what, source) in [
        (
            "authored id",
            MGBA_PLUGIN.replace("  quit: {\n", "  quit: {\n    id: \"@alice:mgba/quit\",\n"),
        ),
        (
            "full owner id",
            MGBA_PLUGIN.replacen("id: \"mgba\" }", "id: \"@alice:mgba/mgba\" }", 1),
        ),
        (
            "transport id",
            format!(
                "{MGBA_PLUGIN}\nexport const transports = {{ t: {{ id: \"@alice:mgba/t\" }} }}"
            ),
        ),
    ] {
        assert_ne!(source, MGBA_PLUGIN, "{what}");
        assert!(load(&source).is_err(), "{what}");
    }
}

/// ADR 0045: a release names its own plugin's artifact by bare key; the
/// plugin's own full id is refused.
#[test]
fn own_artifacts_are_referenced_by_bare_key() {
    let source = |artifact: &str| {
        format!(
            "export const name = 'game'; \
             export const artifacts = {{ content: {{ version: '1', files: [{{ url: 'https://example.com/a', sha256: 'sha256:{}' }}] }} }}; \
             export const games = {{ g: {{ title: 'G', releases: {{ v1: {{ hashes: ['sha256:{}'], \
             artifacts: ['{artifact}'], file: {{ artifact: '{artifact}', path: 'a' }} }} }} }} }};",
            "d".repeat(64),
            "e".repeat(64)
        )
    };
    let plugin = load_plugin_source("@alice", &source("content")).unwrap();
    let registry = PluginRegistry::new(vec![plugin], vec!["@alice:game".into()]).unwrap();
    let release = &registry.declared_games()["@alice:game/g"].releases["v1"];
    assert_eq!(release.artifacts, ["@alice:game/content"]);
    let error = load_plugin_source("@alice", &source("@alice:game/content")).unwrap_err();
    assert!(error.to_string().contains("use its bare key"), "{error}");
}

#[test]
fn malformed_runner_shapes_fail_without_legacy_fields() {
    for source in [
        MGBA_PLUGIN.replace("systems: [", "runtimes: ["),
        MGBA_PLUGIN.replace("owner: { kind: \"runner\"", "owner: { kind: \"runtime\""),
    ] {
        assert!(load_plugin_source("@korri", &source).is_err());
    }
}

#[test]
fn modifier_declarations_cannot_author_their_id_or_add_runner_fields() {
    for record in [
        "{id:'@other:wrapper/main'}",
        "{id:'@test:wrapper/main'}",
        "{program:'program'}",
    ] {
        let source =
            format!("export const name='wrapper'; export const modifiers={{main:{record}}};");
        assert!(load_plugin_source("@test", &source).is_err());
    }
}
