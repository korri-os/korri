
//! A modifier's `iniUpdates` take the same path as the runner's TOML:
//! korrid validates them, keeps one-launch values apart, and the native
//! transaction applies and restores them (ADR 0056, ADR 0102).
use super::*;
use serde_json::json;
use std::path::PathBuf;

const SECTION: &str = "[/Script/Engine.GameUserSettings]";

fn package(dir: &Path, source: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("plugin.ts"), source).unwrap();
    fs::write(
        dir.join("manifest.json"),
        r#"{"entry":"plugin.ts","sources":["plugin.ts"]}"#,
    )
    .unwrap();
    dir.join("plugin.ts")
}

fn utf16(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// An engine adapter in miniature: it writes `bUseVSync` from the shared
/// setting into the first game file korrid names, and reports a warning.
const ADAPTER: &str = r#"
      export const name = "engine"
      export const title = "Engine"
      export const handlers = {
        "launch.compose": input => {
          const vsync = input.sharedSettings?.video?.vsync
          if (vsync === undefined || input.game === undefined) return input.plan
          return { ...input.plan,
            iniUpdates: [...(input.plan.iniUpdates ?? []), { path: input.game.files[0].path,
              content: "[/Script/Engine.GameUserSettings]\nbUseVSync=" + (vsync ? "True" : "False") + "\n" }],
            diagnostics: [{ code: "rounded", severity: "warning", message: "applying 50%", path: ["video", "render-scale"] }],
            appliedSettings: ["video.vsync", "video.render-scale"] }
        },
      }
    "#;

struct Fixture {
    _root: tempfile::TempDir,
    account: PathBuf,
    ini: PathBuf,
    runner: PathBuf,
    modifier: ResolvedLaunchModifier,
    input: PluginLaunchInput,
}

fn fixture(runner_source: &str) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let account = root.path().join("account");
    let ini = account.join("pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini");
    fs::create_dir_all(ini.parent().unwrap()).unwrap();
    fs::write(
        &ini,
        utf16(&format!(
            "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1280\r\n"
        )),
    )
    .unwrap();
    let runner = package(&root.path().join("runner"), runner_source);
    let modifier_source = package(&root.path().join("modifier"), ADAPTER);
    let input: PluginLaunchInput = serde_json::from_value(json!({
        "runnerId": "@test:runner/runner",
        "program": "/bin/true",
        "ref": "1",
        "accountRoot": account.display().to_string(),
        "saveRoot": account.join("saves/game").display().to_string(),
        "cacheRoot": root.path().join("cache").display().to_string(),
        "files": {},
        "artifacts": {},
    }))
    .unwrap();
    Fixture {
        account,
        ini,
        runner,
        modifier: ResolvedLaunchModifier {
            modifier_id: "@test:engine/engine".into(),
            display_change: None,
            manifest: modifier_source.with_file_name("manifest.json"),
            entry: "plugin.ts".into(),
            settings: Default::default(),
            config: Default::default(),
        },
        input,
        _root: root,
    }
}

impl Fixture {
    fn composition(
        &self,
        shared: serde_json::Value,
        persistent: Option<serde_json::Value>,
    ) -> LaunchComposition {
        LaunchComposition {
            modifiers: vec![self.modifier.clone()],
            without_bubblewrap: true,
            shared_settings: serde_json::from_value(shared).unwrap(),
            game: Some(PluginGameFacts {
                install: "/games/Game".into(),
                paths: vec!["Engine/".into()],
                files: vec![PluginGameFile {
                    path: self.ini.display().to_string(),
                    tags: vec!["save".into()],
                    ini: None,
                }],
            }),
            persistent: persistent.map(|shared| PersistentPreparation {
                settings: Default::default(),
                modifiers: vec![self.modifier.clone()],
                shared_settings: serde_json::from_value(shared).unwrap(),
            }),
            ..Default::default()
        }
    }

    fn prepare(&self, composition: &LaunchComposition) -> Result<PreparedLaunch, PrepareFailure> {
        let command = vec![
            "korrid".into(),
            "plugin-prepare".into(),
            self.runner.display().to_string(),
            serde_json::to_string(&self.input).unwrap(),
            serde_json::to_string(composition).unwrap(),
            "release".into(),
        ];
        let command = prepare_command(&command)?;
        Ok(serde_json::from_str(&command[5]).unwrap())
    }
}

const RUNNER: &str = r#"
      export const name = "runner"
      export const title = "Runner"
      export const handlers = { "launch.prepare": input => ({ command: input.program, args: [] }) }
    "#;

#[test]
fn a_modifiers_ini_updates_are_applied_and_its_one_launch_values_restored() {
    let game = fixture(RUNNER);
    let composition = game.composition(
        json!({"video": {"vsync": true}}),
        Some(json!({"video": {"vsync": false}})),
    );
    let prepared = game.prepare(&composition).unwrap();
    // The persistent value is a direct write; the one-launch value is a
    // temporary change on top of it.
    assert_eq!(prepared.plan.ini_updates.len(), 1);
    assert!(prepared.plan.ini_updates[0]
        .content
        .contains("bUseVSync=False"));
    assert_eq!(prepared.temporary_ini.len(), 1);
    assert!(prepared.temporary_ini[0]
        .effective
        .content
        .contains("bUseVSync=True"));
    // The adapter's diagnostic is a launch warning, and the plan keeps none.
    assert!(prepared.plan.diagnostics.is_empty());
    assert_eq!(prepared.warnings.len(), 1);
    assert_eq!(prepared.warnings[0].setting, "video.render-scale");
    assert_eq!(prepared.warnings[0].runner_id, "@test:engine/engine");
    // Preparation writes nothing.
    assert_eq!(
        fs::read(&game.ini).unwrap(),
        utf16(&format!(
            "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1280\r\n"
        ))
    );

    let transaction = super::super::native_config_transaction::Transaction::begin(
        &game.account,
        prepared.native_writes(),
    )
    .unwrap();
    assert_eq!(
        fs::read(&game.ini).unwrap(),
        utf16(&format!(
            "{SECTION}\r\nbUseVSync=True\r\nResolutionSizeX=1280\r\n"
        ))
    );
    // The game's menu changes a key Korri does not set.
    fs::write(
        &game.ini,
        utf16(&format!(
            "{SECTION}\r\nbUseVSync=True\r\nResolutionSizeX=1920\r\n"
        )),
    )
    .unwrap();
    transaction.finish().unwrap();
    assert_eq!(
        fs::read(&game.ini).unwrap(),
        utf16(&format!(
            "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1920\r\n"
        ))
    );
}

/// ADR 0057: the runner's "not supported" warning stands only for a
/// shared value no modifier applied. A path the modifier was not given
/// does not count.
#[test]
fn a_shared_value_an_adapter_applied_has_no_runner_warning() {
    let game = fixture(RUNNER);
    let mut composition =
        game.composition(json!({"video": {"vsync": true, "fps-limit": 30}}), None);
    let pending = |setting: &str| super::super::typed_settings::LaunchWarning {
        setting: setting.into(),
        runner_id: "@test:runner/runner".into(),
        build: "runner".into(),
        message: "not supported by @test:runner/runner".into(),
    };
    composition.pending_warnings = vec![pending("video.vsync"), pending("video.fps-limit")];
    let prepared = game.prepare(&composition).unwrap();
    let mut shown: Vec<_> = prepared
        .warnings
        .iter()
        .map(|w| (w.setting.as_str(), w.runner_id.as_str()))
        .collect();
    shown.sort();
    // vsync was applied; fps-limit was not; render-scale was claimed but
    // never given, and only the adapter's own warning names it.
    assert_eq!(
        shown,
        [
            ("video.fps-limit", "@test:runner/runner"),
            ("video.render-scale", "@test:engine/engine"),
        ]
    );
    assert!(prepared.plan.applied_settings.is_empty());
}

#[test]
fn modifier_ini_updates_meet_the_runner_rules() {
    let game = fixture(RUNNER);
    for (target, reason) in [
        (
            game.account.join("saves/game/GameUserSettings.ini"),
            "outside saveRoot",
        ),
        (
            PathBuf::from("/etc/GameUserSettings.ini"),
            "inside accountRoot",
        ),
    ] {
        let mut composition = game.composition(json!({"video": {"vsync": true}}), None);
        composition.game.as_mut().unwrap().files[0].path = target.display().to_string();
        let failure = game.prepare(&composition).err().unwrap();
        assert!(failure.message.contains(reason), "{}", failure.message);
        assert_eq!(
            failure.cause,
            Some(crate::FailureCause::LaunchOptionNeedsSetup)
        );
    }
    // The same file as a whole-file replacement or a TOML target.
    for runner in [
            RUNNER.replace("args: [] }", "args: [], files: [{ path: input.accountRoot + '/pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini', content: '' }] }"),
            RUNNER.replace("args: [] }", "args: [], tomlUpdates: [{ path: input.accountRoot + '/pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini', content: '' }] }"),
        ] {
            let game = fixture(&runner);
            let composition = game.composition(json!({"video": {"vsync": true}}), None);
            let failure = game.prepare(&composition).err().unwrap();
            assert!(
                failure.message.contains("whole-file") || failure.message.contains("both TOML and INI"),
                "{}",
                failure.message
            );
        }
}

/// ADR 0102: a runner that translates a shared setting keeps it. korrid
/// gives an engine adapter only what the runner does not declare, so the
/// runner's own key is not overwritten.
#[test]
fn a_key_the_runner_translates_is_not_overwritten_by_an_adapter() {
    let runner = r#"
          export const name = "runner"
          export const title = "Runner"
          export const handlers = {
            "settings.describe": () => ({ shared: ["video.vsync"], revision: "1", schema: { type: "object", properties: {} } }),
            "launch.prepare": input => ({ command: input.program, args: [], iniUpdates: [{
              path: input.accountRoot + "/pfx/AppData/Local/game/Saved/SaveGames/GameUserSettings.ini",
              content: "[/Script/Engine.GameUserSettings]\nbUseVSync=" + (input.overrides.settings.video.vsync ? "True" : "False") + "\n" }] }),
          }
        "#;
    let mut game = fixture(runner);
    let mut settings = serde_json::from_value(json!({"video": {"vsync": false}})).unwrap();
    let snapshot = crate::script::source::SourceSnapshot::plugin(runner).unwrap();
    let check = super::super::typed_settings::validate_runner(
        &snapshot,
        &mut settings,
        "@test:runner/runner",
        "build",
    )
    .unwrap();
    assert!(check.untranslated.is_empty());
    game.input.overrides = Some(PluginLaunchOverrides {
        settings,
        config: None,
    });
    // korrid fills sharedSettings from the runner check: vsync is not in it.
    let composition = game.composition(serde_json::to_value(&check.untranslated).unwrap(), None);
    let prepared = game.prepare(&composition).unwrap();
    assert_eq!(prepared.plan.ini_updates.len(), 1);
    super::super::native_config_transaction::Transaction::begin(
        &game.account,
        prepared.native_writes(),
    )
    .unwrap()
    .finish()
    .unwrap();
    assert_eq!(
        fs::read(&game.ini).unwrap(),
        utf16(&format!(
            "{SECTION}\r\nbUseVSync=False\r\nResolutionSizeX=1280\r\n"
        ))
    );
    // A runner that does not declare it leaves it to the adapter.
    let mut settings =
        serde_json::from_value(json!({"video": {"vsync": true, "fps-limit": 30}})).unwrap();
    let check = super::super::typed_settings::validate_runner(
        &crate::script::source::SourceSnapshot::plugin(RUNNER).unwrap(),
        &mut settings,
        "@test:runner/runner",
        "build",
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&check.untranslated).unwrap(),
        json!({"video": {"vsync": true, "fps-limit": 30}})
    );
    let mut deferred: Vec<_> = check
        .untranslated_warnings
        .iter()
        .map(|w| (w.setting.as_str(), w.message.as_str()))
        .collect();
    deferred.sort();
    assert_eq!(
        deferred,
        [
            ("video.fps-limit", "not supported by @test:runner/runner"),
            ("video.vsync", "not supported by @test:runner/runner"),
        ]
    );
}

#[test]
fn game_facts_list_the_install_breadth_first_and_the_manifest_files() {
    let root = tempfile::tempdir().unwrap();
    let install = root.path().join("common/HOT WHEELS UNLEASHED");
    for dir in [
        "Engine/Binaries/ThirdParty",
        "hotwheels/Binaries/Win64",
        "hotwheels/Content/Paks",
        "deep/a/b/c/d",
    ] {
        fs::create_dir_all(install.join(dir)).unwrap();
    }
    for file in [
        "hotwheels.exe",
        "hotwheels/Binaries/Win64/hotwheels-Win64-Shipping.exe",
        "hotwheels/Content/Paks/pakchunk0-WindowsNoEditor.pak",
        "deep/a/b/c/d/too-deep.txt",
    ] {
        fs::write(install.join(file), b"").unwrap();
    }
    std::os::unix::fs::symlink("/", install.join("link")).unwrap();
    let saved = root.path().join("pfx/hotwheels/Saved");
    fs::create_dir_all(saved.join("SaveGames")).unwrap();
    fs::create_dir_all(saved.join("Config/WindowsNoEditor")).unwrap();
    let mut utf16 = vec![0xff, 0xfe];
    for unit in "[ScalabilityGroups]\r\nsg.ResolutionQuality=100.000000\r\n[/Script/hotwheels.GameSpecificGameUserSettings]\r\nResolutionScale=100\r\nbUseVSync=True\r\n[Bad\u{7}]\r\nk=1\r\n".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
    fs::write(saved.join("SaveGames/GameUserSettings.ini"), utf16).unwrap();
    fs::write(saved.join("SaveGames/PlayerProfile.sav"), b"").unwrap();
    fs::write(saved.join("Config/WindowsNoEditor/Engine.ini"), b"").unwrap();
    let facts = game_facts(&crate::ludusavi::GameLocations {
        install: install.clone(),
        locations: vec![
            (
                saved.join("Config/WindowsNoEditor").display().to_string(),
                vec!["config".into()],
            ),
            (
                saved.join("Save*").display().to_string(),
                vec!["save".into()],
            ),
            (
                root.path().join("missing").display().to_string(),
                vec!["config".into()],
            ),
        ],
    });
    assert_eq!(facts.install, install.display().to_string());
    assert_eq!(
        &facts.paths[..5],
        ["Engine/", "deep/", "hotwheels/", "hotwheels.exe", "link"]
    );
    assert!(facts
        .paths
        .contains(&"hotwheels/Content/Paks/pakchunk0-WindowsNoEditor.pak".to_owned()));
    assert!(facts.paths.contains(&"deep/a/b/c/".to_owned()));
    assert!(!facts
        .paths
        .iter()
        .any(|path| path.contains("too-deep") || path.starts_with("link/")));
    assert_eq!(
        facts.files,
        vec![
            PluginGameFile {
                path: saved
                    .join("Config/WindowsNoEditor/Engine.ini")
                    .display()
                    .to_string(),
                tags: vec!["config".into()],
                ini: Some(PluginIniStructure {
                    sections: vec![],
                    truncated: false,
                }),
            },
            PluginGameFile {
                path: saved
                    .join("SaveGames/GameUserSettings.ini")
                    .display()
                    .to_string(),
                tags: vec!["save".into()],
                // Names only: no value reaches a plugin.
                ini: Some(PluginIniStructure {
                    sections: vec![
                        PluginIniSection {
                            name: "ScalabilityGroups".into(),
                            keys: vec!["sg.ResolutionQuality".into()],
                        },
                        PluginIniSection {
                            name: "/Script/hotwheels.GameSpecificGameUserSettings".into(),
                            keys: vec!["ResolutionScale".into(), "bUseVSync".into()],
                        },
                    ],
                    truncated: true,
                }),
            },
            PluginGameFile {
                path: saved
                    .join("SaveGames/PlayerProfile.sav")
                    .display()
                    .to_string(),
                tags: vec!["save".into()],
                ini: None,
            },
        ]
    );
}

#[test]
fn game_facts_stay_within_their_bounds() {
    let root = tempfile::tempdir().unwrap();
    for index in 0..(GAME_PATH_LIMIT + 10) {
        fs::write(root.path().join(format!("{index:04}.dat")), b"").unwrap();
    }
    let facts = game_facts(&crate::ludusavi::GameLocations {
        install: root.path().into(),
        locations: vec![(root.path().display().to_string(), vec!["config".into()])],
    });
    assert_eq!(facts.paths.len(), GAME_PATH_LIMIT);
    assert_eq!(facts.files.len(), GAME_FILE_LIMIT);
    // One INI file over the section and key bounds.
    let mut text = String::new();
    for section in 0..(INI_SECTION_LIMIT + 1) {
        text.push_str(&format!("[S{section}]\n"));
        for key in 0..5 {
            text.push_str(&format!("k{key}=1\n"));
        }
    }
    let ini = root.path().join("big.ini");
    fs::write(&ini, text).unwrap();
    let mut budget = INI_STRUCTURE_BYTES;
    let structure = ini_structure(&ini, &mut budget).unwrap();
    assert!(structure.truncated);
    assert_eq!(
        structure
            .sections
            .iter()
            .map(|s| s.keys.len())
            .sum::<usize>(),
        INI_KEY_LIMIT
    );
    assert!(structure.sections.len() <= INI_SECTION_LIMIT);
    let mut small = 10;
    assert!(ini_structure(&ini, &mut small).unwrap().sections.len() < 3);
    fs::write(&ini, vec![b'#'; INI_READ_BYTES as usize + 1]).unwrap();
    assert_eq!(
        ini_structure(&ini, &mut budget),
        Some(PluginIniStructure {
            sections: vec![],
            truncated: true
        })
    );
}

#[test]
fn game_facts_reach_only_a_prepared_launch_with_modifiers() {
    let facts = PluginGameFacts {
        install: "/games/Game".into(),
        paths: vec![],
        files: vec![],
    };
    let with = |composition: &LaunchComposition| -> Vec<String> {
        vec![
            "korrid".into(),
            "plugin-prepare".into(),
            "/p/plugin.ts".into(),
            "{}".into(),
            serde_json::to_string(composition).unwrap(),
            "release".into(),
        ]
    };
    let mut bare = with(&LaunchComposition::default());
    add_game_facts(&mut bare, facts.clone()).unwrap();
    assert_eq!(bare, with(&LaunchComposition::default()));
    let modified = LaunchComposition {
        modifiers: vec![ResolvedLaunchModifier {
            modifier_id: "@test:engine/engine".into(),
            display_change: None,
            manifest: "/m/manifest.json".into(),
            entry: "plugin.ts".into(),
            settings: Default::default(),
            config: Default::default(),
        }],
        ..Default::default()
    };
    let mut command = with(&modified);
    add_game_facts(&mut command, facts.clone()).unwrap();
    let composition: LaunchComposition = serde_json::from_str(&command[4]).unwrap();
    assert_eq!(composition.game, Some(facts));
}
