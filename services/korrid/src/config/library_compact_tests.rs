//! `compact_library`: the library file loses its empty defaults and reads
//! back as the same records, so the typed serialization that art
//! fingerprints hash is unchanged.
use super::*;

/// Every empty default korrid wrote into the AYN Thor's library on
/// 2026-12-09, with values that must stay.
const WRITTEN: &str = r#"library:
  heroes:
    args:
      prepend: []
      append: []
    runners:
      '@simonwjackson:cubic-heroes/dotheroes':
        modifiers:
          '@korri:gamescope/default':
            enabled: true
            settings: {}
        args:
          prepend: []
          append: []
        settings: {}
    families:
      '@korri:retroarch':
        settings: {}
    services:
      '@korri:ssh/server':
        settings: {}
    profiles:
      fast:
        title: Fast
        args:
          prepend: []
          append: ['--fast']
    title: Heroes
    releases:
    - id: prepared
      identity:
        kind: hash
        value: sha256:ed581bd74a88e467a88d37a7d49cf765e5275204dd2a610ad5aec7a28958784a
      program: /var/lib/korri/programs/heroes/dotheroes
      paths:
        save: '{saves}/gamedata'
      args:
        prepend: []
        append: ['{game-dir}']
      env:
        PS3_GAMEDATA_ROOT: '{saves}/gamedata'
  plain:
    args:
      prepend: []
      append: []
    profiles: {}
    title: plain
    releases:
    - id: gb
      system: gb
      identity:
        kind: hash
        value: sha256:3ea2376b15b34bd26b10e6b31d2753bf8b086098dbdb5ee84d9c0f03d66d3d7f
      args:
        prepend: []
        append: []
"#;

#[test]
fn compacting_drops_only_empty_defaults_and_reads_the_same() {
    let written = crate::config::decode_config_documents("{}\n", WRITTEN).unwrap();
    let mut document: serde_yaml::Value = serde_yaml::from_str(WRITTEN).unwrap();
    compact_library(&mut document["library"]);
    let compacted = serde_yaml::to_string(&document).unwrap();
    for empty in [
        "prepend: []",
        "append: []",
        "profiles: {}",
        "settings: {}",
        "args: {}",
    ] {
        assert!(!compacted.contains(empty), "{empty}\n{compacted}");
    }
    for kept in [
        "enabled: true",
        "- --fast",
        "- '{game-dir}'",
        "'@korri:retroarch': {}",
        "'@korri:ssh/server': {}",
    ] {
        assert!(compacted.contains(kept), "{kept}\n{compacted}");
    }
    let read = crate::config::decode_config_documents("{}\n", &compacted).unwrap();
    assert_eq!(read, written);
    // Art fingerprints hash this serialization (ADR 0091).
    for (id, game) in &written.library {
        assert_eq!(
            serde_yaml::to_value(game).unwrap(),
            serde_yaml::to_value(&read.library[id]).unwrap()
        );
    }
    // Compacting a compact library changes nothing.
    let mut again = document.clone();
    compact_library(&mut again["library"]);
    assert_eq!(again, document);
}
