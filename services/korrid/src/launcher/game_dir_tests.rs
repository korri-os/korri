//! The owner's `{game-dir}` (2026-12-09): the first folder below the storage
//! root on the path to the game file. The fixtures copy the AYN Thor's
//! folder shapes (device.yaml `storage:` and `locations`, read 2026-12-09).
use super::*;

/// A fixture whose game file is `under` in the storage `storage`, rooted at
/// `root` below the fixture's folder (`None`: the device owner's account
/// folder, as the Thor's `account-<key>` storage is), and whose release
/// names these place lines.
fn stored(storage: &str, root: Option<&str>, under: &str, lines: &str) -> (Fixture, PathBuf) {
    let fixture = with_values(lines);
    let base = fixture.root.path();
    let root = match root {
        Some(root) => base.join(root),
        None => crate::saves::account_root(base, PERSON).unwrap(),
    };
    let file = root.join(under);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"game").unwrap();
    fs::write(
        base.join("device.yaml"),
        format!(
            "storage:\n  {storage}:\n    root: '{}'\nlocations:\n  '{RELEASE}':\n    - storage: {storage}\n      path: '{under}'\n",
            root.display()
        ),
    )
    .unwrap();
    (fixture, root)
}

const PLACES: &str = "        paths:\n          cwd: '{game-dir}'\n        args:\n          append: ['{game-dir}/Data']\n        env:\n          GAME_DIR: '{game-dir}'\n";

/// Each real layout: a launch names the game's folder in `cwd`, `args` and
/// `env`, and `korri library paths` shows the same folder for `cwd`.
#[test]
fn game_dir_is_each_thor_games_own_folder() {
    let account = format!("account-{PERSON}");
    for (storage, root, under, folder) in [
        // Uncharted 1, 2 and 3: one dump in the ps4 source.
        (
            "ps4",
            Some("roms/ps4-uncharted"),
            "CUSA02343/eboot.bin",
            "CUSA02343",
        ),
        (
            "ps4",
            Some("roms/ps4-uncharted"),
            "CUSA02343/big3-ps4_Shipping.elf",
            "CUSA02343",
        ),
        // The prepared games in the account's storage.
        (
            account.as_str(),
            None,
            "tokyojungle/EBOOT.ELF",
            "tokyojungle",
        ),
        (
            account.as_str(),
            None,
            "cubic-heroes/data/disc/PS3_GAME/USRDIR/EBOOT.elf",
            "cubic-heroes",
        ),
        (
            account.as_str(),
            None,
            "thps-flickit/Data/Levels/skware.psx",
            "thps-flickit",
        ),
        (
            account.as_str(),
            None,
            "lasrecomp/extracted/exefs/main",
            "lasrecomp",
        ),
    ] {
        let (fixture, root) = stored(storage, root, under, PLACES);
        let game_dir = root.join(folder);
        let text = |path: &Path| path.display().to_string();
        let (input, plan) = fixture.plan(None).unwrap();
        assert_eq!(input.paths.unwrap().cwd, text(&game_dir), "{under}");
        // The program gets exactly the entry's arguments (owner decision
        // 2026-12-11): korrid adds no game file argument.
        assert_eq!(plan.args, [text(&game_dir.join("Data"))], "{under}");
        assert_eq!(plan.env.get("GAME_DIR"), Some(&text(&game_dir)), "{under}");

        let shown = crate::library_paths::on_device(
            fixture.root.path(),
            &fixture.snapshot(),
            &fixture.registry,
            Path::new(&input.account_root),
            GAME,
        )
        .unwrap();
        let release = &shown.releases[0];
        assert_eq!(release.problem, None, "{under}");
        let cwd = release.paths.iter().find(|p| p.key == "cwd").unwrap();
        assert_eq!(
            (cwd.written.as_str(), cwd.resolved.as_str()),
            ("{game-dir}", text(&game_dir).as_str()),
            "{under}"
        );
    }
}

/// Owner decision 2026-12-11: a release program gets exactly the `args` and
/// `env` its entry writes. korrid adds no game file argument, whatever names
/// the game's folder (`paths.cwd`, `env`), and none when nothing does.
#[test]
fn a_release_program_gets_exactly_its_entrys_arguments() {
    let account = format!("account-{PERSON}");
    let under = "tokyojungle/EBOOT.ELF";
    let (fixture, root) = stored(
        account.as_str(),
        None,
        under,
        "        paths:\n          cwd: '{game-dir}'\n        args:\n          append: ['{saves}/save']\n        env:\n          GAME_DIR: '{content-dir}'\n",
    );
    let (input, plan) = fixture.plan(None).unwrap();
    let saves = Path::new(&input.save_root).join("save");
    assert_eq!(plan.args, [saves.display().to_string()]);
    assert_eq!(
        plan.env.get("GAME_DIR").map(String::as_str),
        Some(root.join("tokyojungle").display().to_string().as_str())
    );
    let (fixture, root) = stored(
        account.as_str(),
        None,
        under,
        "        args:\n          prepend: ['--rom']\n          append: ['{content}', '--fast']\n",
    );
    let (_, plan) = fixture.plan(None).unwrap();
    let file = root.join(under).display().to_string();
    assert_eq!(plan.args, ["--rom", file.as_str(), "--fast"]);
}

/// Skate 3's shape: the game file reaches the program only through `env`, so
/// the program gets no argument at all.
#[test]
fn env_only_game_gets_no_argument() {
    let account = format!("account-{PERSON}");
    let under = "skate-3/game.iso";
    let (fixture, root) = stored(
        account.as_str(),
        None,
        under,
        "        env:\n          SKATE3_INSTALL_ISO: '{content}'\n",
    );
    let (_, plan) = fixture.plan(None).unwrap();
    assert!(plan.args.is_empty(), "{:?}", plan.args);
    assert_eq!(
        plan.env.get("SKATE3_INSTALL_ISO").map(String::as_str),
        Some(root.join(under).display().to_string().as_str())
    );
}

/// A game file directly in its storage root (ICO's disc image in the ps2
/// source) has no game folder below the root: korrid refuses the launch and
/// `korri library paths` says why, rather than guess.
#[test]
fn game_dir_refuses_a_game_file_directly_in_its_storage_root() {
    let (fixture, root) = stored(
        "ps2",
        Some("roms/ps2-ico"),
        "Ico.iso",
        "        paths:\n          cwd: '{game-dir}/Data'\n",
    );
    let why = format!(
        "names {{game-dir}}, but the game file `{}` is directly in its storage folder `{}`, which may hold one game or many; korrid does not guess the game's folder: use {{content-dir}}, or put the game in its own folder there",
        root.join("Ico.iso").display(),
        root.display()
    );
    match fixture.plan(None) {
        Err(LaunchError::RouteUnavailable(message, _)) => {
            assert_eq!(message, format!("paths.cwd `{{game-dir}}/Data` {why}"))
        }
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    }
    let account = crate::saves::account_root(fixture.root.path(), PERSON).unwrap();
    let shown = crate::library_paths::on_device(
        fixture.root.path(),
        &fixture.snapshot(),
        &fixture.registry,
        &account,
        GAME,
    )
    .unwrap();
    assert_eq!(
        shown.releases[0].problem.as_deref(),
        Some(format!("paths.cwd `{{game-dir}}/Data` {why}").as_str())
    );

    // The same file in an argument is refused the same way.
    let (fixture, _) = stored(
        "ps2",
        Some("roms/ps2-ico"),
        "Ico.iso",
        "        env: {GAME_DIR: '{game-dir}'}\n",
    );
    match fixture.plan(None) {
        Err(LaunchError::RouteUnavailable(message, _)) => {
            assert!(
                message
                    .starts_with("env.GAME_DIR `{game-dir}` names {game-dir}, but the game file"),
                "{message}"
            )
        }
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    }
}

/// A launch with no game file (a provider reference) refuses `{game-dir}`
/// in `paths.cwd`, `args` and `env`, with the key and the reason.
#[test]
fn game_dir_without_a_game_file_refuses_the_launch() {
    for (lines, refusal) in [
        (
            "        paths:\n          cwd: '{game-dir}'\n",
            "paths.cwd `{game-dir}` names {game-dir}, but this launch has no game file",
        ),
        (
            "        args: {prepend: ['--data={game-dir}/Data']}\n",
            "args.prepend[0] `--data={game-dir}/Data` names {game-dir}, but this launch has no game file",
        ),
        (
            "        env: {GAME_DIR: '{game-dir}'}\n",
            "env.GAME_DIR `{game-dir}` names {game-dir}, but this launch has no game file",
        ),
    ] {
        let fixture = with_values(lines);
        let mut route = fixture.route();
        route.file_target = None;
        route.provider_target = Some(crate::GameProviderIdentity {
            provider: "@korri:native".into(),
            provider_ref: "wl4".into(),
        });
        match launch_route(
            fixture.root.path(),
            &fixture.snapshot(),
            &fixture.registry,
            &route,
            None,
            None,
            None,
            PERSON,
        ) {
            Err(LaunchError::RouteUnavailable(message, _)) => assert_eq!(message, refusal),
            other => panic!("{lines}: expected a refusal, got {:?}", other.map(|_| ())),
        }
    }
}
