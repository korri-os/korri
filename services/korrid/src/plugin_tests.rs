//! Tests for `plugin.rs`: declaration decoding, validation and the registry.
//! Split out of `plugin.rs` only to keep files small.

use super::*;
use serde_json::{json, Value};

fn plugin(name: &str, exports: Value) -> Result<Plugin, PluginError> {
    let mut declaration = exports.as_object().unwrap().clone();
    declaration.insert("name".into(), json!(name));
    decode_plugin_declaration("@test", &Value::Object(declaration).to_string())
}

fn content(value: Value) -> Result<Plugin, PluginError> {
    plugin("rules", json!({"systems": {"nes": {"content": value}}}))
}

#[test]
fn exports_use_the_new_names_without_compatibility() {
    load_plugin_source("@test", "export const name = 'rules'; export const groups = {}; export const games = {}; export const controls = {};").unwrap();
    for export in ["discovery", "sessionControls"] {
        let source = format!("export const name = 'rules'; export const {export} = {{}};");
        assert!(load_plugin_source("@test", &source).is_err(), "{export}");
        assert!(plugin("rules", json!({export: {}})).is_err(), "{export}");
    }
}

#[test]
fn content_extensions_are_lowercase_compound_suffixes_not_archives() {
    for extension in ["nes", "p8.png", "7abc"] {
        content(json!({"extensions": [extension]})).unwrap();
    }
    for extension in [
        "", ".nes", "NES", " nes", "p8..png", "p8/png", "p8.*", "zip", "7z", "rar", "gz", "tar",
    ] {
        assert!(
            content(json!({"extensions": [extension]})).is_err(),
            "{extension}"
        );
    }
}

#[test]
fn layouts_validate_tokens_titles_and_file_releases() {
    for layout in [
        "**/{title}.{ext}",
        "{title} ({region})/{disc}-{version}.{ext}",
        "*/{title}.nes",
    ] {
        content(json!({"extensions": ["nes"], "layout": [layout]})).unwrap();
    }
    for layout in [
        "**/{name}.{ext}",
        "{title}/{title}.{ext}",
        "game.{ext}",
        "{title}/",
        "{title}.{unknown}",
        "{title}.{ext",
        "{title}.ext}",
        "foo**/{title}.{ext}",
    ] {
        assert!(
            content(json!({"extensions": ["nes"], "layout": [layout]})).is_err(),
            "{layout}"
        );
    }
    assert!(content(json!({"extensions": [], "layout": ["{title}.{ext}"]})).is_err());
}

#[test]
fn byte_rules_are_bounded_lowercase_even_hex() {
    for (offset, hex) in [
        (0, "4e45531a".to_owned()),
        (65472, "ff".repeat(64)),
        (65535, "ff".into()),
    ] {
        content(
            json!({"extensions": ["nes"], "evidence": {"bytes": [{"offset": offset, "hex": hex}]}}),
        )
        .unwrap();
    }
    for rule in [
        json!({"offset": 0, "hex": ""}),
        json!({"offset": 0, "hex": "AA"}),
        json!({"offset": 0, "hex": "f"}),
        json!({"offset": 0, "hex": "gg"}),
        json!({"offset": 0, "hex": "ff".repeat(65)}),
        json!({"offset": 65536, "hex": "ff"}),
        json!({"offset": 65535, "hex": "ffff"}),
        json!({"offset": u64::MAX, "hex": "ff"}),
    ] {
        for field in ["evidence", "header"] {
            let value = if field == "evidence" {
                json!({"extensions": ["nes"], "evidence": {"bytes": [rule]}})
            } else {
                json!({"extensions": ["nes"], "header": [{"size": 16, "bytes": rule}]})
            };
            assert!(content(value).is_err(), "{field}: {rule}");
        }
    }
}

#[test]
fn header_rules_have_exactly_one_condition() {
    for rule in [
        json!({"size": 16, "bytes": {"offset": 0, "hex": "4e45531a"}}),
        json!({"size": 512, "remainder": {"divisor": 1024, "value": 512}}),
    ] {
        content(json!({"extensions": ["nes"], "header": [rule]})).unwrap();
    }
    for rule in [
        json!({"size": 16}),
        json!({"size": 16, "bytes": {"offset": 0, "hex": "00"}, "remainder": {"divisor": 1024, "value": 512}}),
        json!({"size": 16, "remainder": {"divisor": 0, "value": 0}}),
        json!({"size": 16, "remainder": {"divisor": 4, "value": 4}}),
    ] {
        assert!(
            content(json!({"extensions": ["nes"], "header": [rule]})).is_err(),
            "{rule}"
        );
    }
}

#[test]
fn declared_hashes_and_local_keys_are_validated() {
    let declare = |game: &str, release: &str, hashes: Value| {
        plugin(
            "games",
            json!({"games": {game: {"title": "Game", "releases": {release: {"hashes": hashes}}}}}),
        )
    };
    for hash in [
        format!("sha256:{}", "a".repeat(64)),
        format!("sha1:{}", "f".repeat(40)),
    ] {
        declare("game-1.a_b", "release-1.a_b", json!([hash])).unwrap();
    }
    for hashes in [
        json!([]),
        json!(["sha256:a"]),
        json!([format!("sha256:{}", "g".repeat(64))]),
        json!([format!("sha1:{}", "a".repeat(41))]),
        json!([format!("md5:{}", "a".repeat(32))]),
        json!([null]),
    ] {
        assert!(
            declare("game", "release", hashes.clone()).is_err(),
            "{hashes}"
        );
    }
    for key in [
        "",
        ".",
        "..",
        "_game",
        "-game",
        "Game",
        "game/release",
        "game space",
    ] {
        assert!(
            declare(key, "release", json!([format!("sha1:{}", "f".repeat(40))])).is_err(),
            "game {key}"
        );
        assert!(
            declare("game", key, json!([format!("sha1:{}", "f".repeat(40))])).is_err(),
            "release {key}"
        );
    }
}

#[test]
fn registry_merges_enabled_content_in_plugin_id_order_without_runners() {
    let a = plugin("a", json!({"systems": {"nes": {"title": "First", "content": {"extensions": ["nes"], "layout": ["{title}.{ext}", "**/{title}.{ext}"], "evidence": {"bytes": [{"offset": 0, "hex": "00"}], "names": ["first"]}, "header": [{"size": 16, "bytes": {"offset": 0, "hex": "00"}}]}}, "gb": {}}})).unwrap();
    let b = plugin("b", json!({"systems": {"nes": {"title": "Second", "content": {"extensions": ["nes", "fds"], "layout": ["**/{title}.{ext}", "*/{title}.{ext}"], "evidence": {"bytes": [{"offset": 0, "hex": "00"}, {"offset": 1, "hex": "ff"}], "names": ["first", "second"]}, "header": [{"size": 16, "bytes": {"offset": 0, "hex": "00"}}, {"size": 512, "remainder": {"divisor": 1024, "value": 512}}]}}}})).unwrap();
    let disabled = plugin(
        "disabled",
        json!({"systems": {"nes": {"content": {"extensions": ["ignored"]}}}}),
    )
    .unwrap();
    let registry =
        PluginRegistry::new(vec![b, disabled, a], ["@test:b".into(), "@test:a".into()]).unwrap();
    let rules = registry.content_rules("nes").unwrap();
    assert_eq!(rules.title.as_deref(), Some("First"));
    assert_eq!(rules.extensions, ["nes", "fds"]);
    assert_eq!(
        rules.layouts,
        ["{title}.{ext}", "**/{title}.{ext}", "*/{title}.{ext}"]
    );
    assert_eq!(rules.evidence.bytes.len(), 2);
    assert_eq!(rules.evidence.names, ["first", "second"]);
    assert_eq!(
        rules.header.iter().map(|r| r.size).collect::<Vec<_>>(),
        [16, 512]
    );
    assert_eq!(
        registry.content_rules("gb").unwrap().layouts,
        ["**/{title}.{ext}"]
    );
    assert!(registry.runners().is_empty());
    assert!(matches!(
        registry.pairing_target("nes"),
        Some(PairingTarget::System(_))
    ));
    assert!(registry.content_rules("missing").is_none());
    assert!(registry.pairing_target("missing").is_none());
}

#[test]
fn system_public_ids_union_per_authority_in_plugin_id_order() {
    let a = plugin(
        "a",
        json!({"systems": {"snes": {"externalIds": {"igdb": ["19"], "wikidata": ["Q183259"]}}}}),
    )
    .unwrap();
    let b = plugin("b", json!({"systems": {"snes": {"externalIds": {"igdb": ["58", "19"], "no-intro": ["Nintendo - Super Nintendo Entertainment System"]}}}})).unwrap();
    let c = plugin("c", json!({"systems": {"snes": {}}})).unwrap();
    let registry = PluginRegistry::new(
        vec![c, b, a],
        ["@test:c".into(), "@test:b".into(), "@test:a".into()],
    )
    .unwrap();
    let ids = &registry.content_rules("snes").unwrap().external_ids;
    assert_eq!(ids["igdb"], ["19", "58"]);
    assert_eq!(ids["wikidata"], ["Q183259"]);
    assert_eq!(
        ids["no-intro"],
        ["Nintendo - Super Nintendo Entertainment System"]
    );
    assert_eq!(ids.len(), 3);
    for bad in [
        json!({"igdb": []}),
        json!({"igdb": [""]}),
        json!({"": ["19"]}),
        json!({"igdb": ["19", "19"]}),
        json!({"igdb": "19"}),
    ] {
        assert!(
            plugin("bad", json!({"systems": {"snes": {"externalIds": bad}}})).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn groups_merge_drop_undeclared_members_and_cannot_shadow_systems() {
    let a = plugin("a", json!({"systems": {"gb": {}}, "groups": {"gameboy": {"id": "gameboy", "title": "First", "systems": ["gb", "gbc", "missing"]}}})).unwrap();
    let b = plugin("b", json!({"systems": {"gbc": {"content": {"extensions": ["gbc"]}}}, "groups": {"gameboy": {"id": "gameboy", "title": "Second", "systems": ["gbc", "gb"]}}})).unwrap();
    let disabled = plugin("disabled", json!({"systems": {"missing": {}}})).unwrap();
    let registry = PluginRegistry::new(
        vec![b, a.clone(), disabled],
        ["@test:b".into(), "@test:a".into()],
    )
    .unwrap();
    let group = registry.group("gameboy").unwrap();
    assert_eq!(group.title.as_deref(), Some("First"));
    assert_eq!(group.systems, ["gb", "gbc"]);
    assert!(
        matches!(registry.pairing_target("gameboy"), Some(PairingTarget::Group { members, .. }) if members.len() == 2)
    );
    let conflict = plugin(
        "conflict",
        json!({"groups": {"gb": {"id": "gb", "systems": []}}}),
    )
    .unwrap();
    assert!(PluginRegistry::new(
        vec![a, conflict],
        ["@test:a".into(), "@test:conflict".into()]
    )
    .is_err());
    assert!(plugin(
        "bad",
        json!({"groups": {"gb": {"id": "other", "systems": []}}})
    )
    .is_err());
}

#[test]
fn new_exports_decode_real_module_records_and_canonicalize_hashes() {
    let hash = format!("sha256:{}", "A".repeat(64));
    let source = format!(
        r#"
            export const name = "games";
            export const systems = {{nes: {{content: {{extensions: ["nes"], layout: ["**/{{title}}.{{ext}}"], evidence: {{names: ["^Game"]}}, header: [{{size: 16, bytes: {{offset: 0, hex: "4e45531a"}}}}]}}}}}};
            export const groups = {{nintendo: {{id: "nintendo", systems: ["nes"]}}}};
            export const games = {{game: {{title: "Game", releases: {{original: {{hashes: ["{hash}"], system: "nes"}}}}}}}};
        "#
    );
    let plugin = load_plugin_source("@test", &source).unwrap();
    let registry = PluginRegistry::new(vec![plugin], ["@test:games".into()]).unwrap();
    assert_eq!(registry.groups().len(), 1);
    assert_eq!(
        registry.groups()["nintendo"],
        *registry.group("nintendo").unwrap()
    );
    assert_eq!(registry.content_rules("nes").unwrap().header.len(), 1);
    assert_eq!(registry.declared_hash(&hash.to_lowercase()).len(), 1);
    assert_eq!(registry.declared_hash(&hash).len(), 1);
}

#[test]
fn default_layout_is_only_added_when_no_enabled_plugin_supplies_one() {
    let a = plugin(
        "a",
        json!({"systems": {"nes": {"content": {"extensions": ["nes"]}}}}),
    )
    .unwrap();
    let b = plugin("b", json!({"systems": {"nes": {"title": "NES", "content": {"extensions": ["fds"], "layout": ["{title}.{ext}"]}}}})).unwrap();
    let default = PluginRegistry::new(vec![a.clone()], ["@test:a".into()]).unwrap();
    assert_eq!(
        default.content_rules("nes").unwrap().layouts,
        ["**/{title}.{ext}"]
    );
    let merged = PluginRegistry::new(vec![b, a], ["@test:a".into(), "@test:b".into()]).unwrap();
    assert_eq!(
        merged.content_rules("nes").unwrap().layouts,
        ["{title}.{ext}"]
    );
    assert_eq!(
        merged.content_rules("nes").unwrap().title.as_deref(),
        Some("NES")
    );
}

#[test]
fn new_records_reject_unknown_fields_nulls_and_escaping_prepared_files() {
    for value in [
        json!({"extensions": ["nes"], "unknown": true}),
        json!({"extensions": ["nes"], "layout": null}),
        json!({"extensions": ["nes"], "evidence": {"bytes": null}}),
        json!({"extensions": ["nes"], "header": [{"size": 16, "bytes": null}]}),
    ] {
        assert!(content(value.clone()).is_err(), "{value}");
    }
    let hash = format!("sha1:{}", "f".repeat(40));
    for file in [
        "",
        "/outside/game",
        "../game",
        "safe/../../game",
        "safe\0game",
    ] {
        assert!(plugin("games", json!({"games": {"game": {"title": "Game", "releases": {"prepared": {"hashes": [hash], "file": file}}}}})).is_err(), "{file}");
    }
    assert!(plugin(
        "groups",
        json!({"groups": {"gb": {"id": "gb", "systems": null}}})
    )
    .is_err());
    assert!(plugin(
        "games",
        json!({"games": {"game": {"title": "Game", "unknown": true, "releases": {}}}})
    )
    .is_err());
}

#[test]
fn an_enabled_group_cannot_shadow_a_disabled_registered_system() {
    let system = plugin("system", json!({"systems": {"gb": {}}})).unwrap();
    let group = plugin(
        "group",
        json!({"groups": {"gb": {"id": "gb", "systems": []}}}),
    )
    .unwrap();
    assert!(matches!(
        PluginRegistry::new(vec![system, group], ["@test:group".into()]),
        Err(PluginError::GroupSystemCollision(_))
    ));
}

#[test]
fn declared_games_keep_provider_and_hash_queries_return_every_release() {
    let hash = format!("sha1:{}", "a".repeat(40));
    let exports = json!({"games": {"jak1": {"title": "Jak", "releases": {"prepared": {"hashes": [hash], "file": "opengoal/GAME.CGO"}, "original": {"hashes": [hash], "system": "ps2"}}}}});
    let a = plugin("a", exports.clone()).unwrap();
    let b = plugin("b", exports.clone()).unwrap();
    let disabled = plugin("disabled", exports).unwrap();
    let registry =
        PluginRegistry::new(vec![b, disabled, a], ["@test:b".into(), "@test:a".into()]).unwrap();
    assert_eq!(
        registry
            .declared_games()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["@test:a/jak1", "@test:b/jak1"]
    );
    let game = &registry.declared_games()["@test:a/jak1"];
    assert_eq!(game.provider, "@test:a");
    assert_eq!(game.key, "jak1");
    assert_eq!(game.releases["prepared"].system, None);
    assert_eq!(
        game.releases["prepared"].file,
        Some(DeclaredReleaseFile::AccountRoot("opengoal/GAME.CGO".into()))
    );
    assert_eq!(registry.declared_hash(&hash).len(), 4);
    // Declaration order, not key order: `prepared` is declared first.
    assert_eq!(registry.declared_hash(&hash)[0].release_key, "prepared");
    assert!(registry.declared_hash("sha1:unknown").is_empty());
}
