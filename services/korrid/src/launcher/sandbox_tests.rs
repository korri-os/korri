use super::*;
use crate::launcher::plugin_launch::{PluginLaunchInput, PluginLaunchOutput};
use crate::saves::types::SaveKind;
use std::collections::HashMap;

/// accountRoot, saveRoot, cacheRoot and a game folder in a temporary root.
struct Roots {
    _root: tempfile::TempDir,
    base: String,
    account: String,
    saves: String,
    cache: String,
    game: String,
}

fn roots() -> Roots {
    roots_in(&std::env::temp_dir())
}

/// The sandbox makes `/tmp` writable, so a test of what it refuses keeps its
/// folders elsewhere: the crate's folder, where `cargo test` runs.
fn roots_in(parent: &Path) -> Roots {
    let root = tempfile::tempdir_in(parent).unwrap();
    // The temporary root itself may sit behind a symlink (/tmp on some hosts).
    let base = root.path().canonicalize().unwrap().display().to_string();
    let account = format!("{base}/users/person");
    let saves = format!("{account}/saves/game");
    let cache = format!("{base}/cache");
    let game = format!("{account}/game");
    for folder in [&saves, &cache, &game] {
        std::fs::create_dir_all(folder).unwrap();
    }
    Roots {
        _root: root,
        base,
        account,
        saves,
        cache,
        game,
    }
}

fn location(key: &str, path: &str) -> SaveLocation {
    SaveLocation {
        key: key.into(),
        kind: SaveKind::Save,
        path: path.into(),
    }
}

fn launch<'a>(roots: &'a Roots, cwd: Option<&'a str>, locations: &'a [SaveLocation]) -> Launch<'a> {
    Launch {
        account_root: &roots.account,
        save_root: &roots.saves,
        cache_root: &roots.cache,
        program_cache: None,
        cwd,
        save_locations: locations,
    }
}

fn binds(binds: &[(&str, &str)]) -> LaunchSandbox {
    LaunchSandbox {
        save_binds: binds
            .iter()
            .map(|(key, path)| SaveBind {
                key: (*key).into(),
                path: (*path).into(),
            })
            .collect(),
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn the_view_is_the_device_read_only_with_the_launchs_own_folders_writable() {
    let r = roots();
    let locations = [location("save", &format!("{}/save", r.saves))];
    let view = view(
        &launch(&r, Some(&r.game), &locations),
        &LaunchSandbox::default(),
    )
    .unwrap();
    let mut expected = strings(&[
        "--ro-bind",
        "/",
        "/",
        "--dev-bind",
        "/dev",
        "/dev",
        "--bind",
        "/proc",
        "/proc",
        "--bind",
        "/tmp",
        "/tmp",
    ]);
    // Outer folders first: cache, then the game folder, then saveRoot.
    expected.extend(strings(&["--bind-try", &r.cache, &r.cache]));
    expected.extend(strings(&["--bind", &r.game, &r.game]));
    expected.extend(strings(&["--bind", &r.saves, &r.saves]));
    expected.push(RUNTIME_DIR.into());
    assert_eq!(view, expected);
    // Without a game folder only saveRoot and cacheRoot are writable.
    let view = super::view(&launch(&r, None, &locations), &LaunchSandbox::default()).unwrap();
    assert!(!view.contains(&r.game));
}

/// ADR 0100: a release program's own cache folder is writable too.
#[test]
fn a_release_programs_cache_is_writable() {
    let r = roots();
    let cache = format!("{}/caches/game", r.account);
    let mut writable = launch(&r, None, &[]);
    writable.program_cache = Some(&cache);
    let view = view(&writable, &LaunchSandbox::default()).unwrap();
    let bind = strings(&["--bind", &cache, &cache]);
    assert!(view.windows(3).any(|three| three == bind), "{view:?}");
    // Not among the saves, and not outside accountRoot.
    for outside in [format!("{}/saves/other", r.account), r.cache.clone()] {
        let mut refused = launch(&r, None, &[]);
        refused.program_cache = Some(&outside);
        assert!(
            super::view(&refused, &LaunchSandbox::default()).is_err(),
            "{outside}"
        );
    }
}

#[test]
fn the_game_folder_is_a_cwd_inside_account_root_and_apart_from_save_root() {
    let r = roots();
    let folder = |cwd: &str| game_folder(&launch(&r, Some(cwd), &[])).unwrap();
    assert_eq!(folder(&r.game), Some(PathBuf::from(&r.game)));
    // A folder that does not exist yet still counts: bubblewrap refuses the
    // launch if it is missing then.
    assert_eq!(
        folder(&format!("{}/new", r.account)),
        Some(PathBuf::from(format!("{}/new", r.account)))
    );
    for cwd in [
        r.account.clone(),
        format!("{}/saves", r.account),
        r.saves.clone(),
        format!("{}/inner", r.saves),
        // Another game's saves.
        format!("{}/saves/other-game", r.account),
        r.cache.clone(),
        r.base.clone(),
        "/nix/store/x-game".into(),
        "relative/game".into(),
        format!("{}/../game", r.account),
    ] {
        assert_eq!(folder(&cwd), None, "{cwd}");
    }
    // A symlink inside accountRoot that leads out of it is not the game folder.
    std::os::unix::fs::symlink(&r.cache, format!("{}/link", r.account)).unwrap();
    assert_eq!(folder(&format!("{}/link", r.account)), None);
}

#[test]
fn a_save_bind_mounts_a_save_location_inside_the_game_folder() {
    let r = roots();
    let save = format!("{}/Metroid Dread_data/save", r.saves);
    let target = format!("{}/Metroid Dread_data/save", r.game);
    let locations = [location("save", &save)];
    let view = view(
        &launch(&r, Some(&r.game), &locations),
        &binds(&[("save", &target)]),
    )
    .unwrap();
    assert_eq!(view[view.len() - 3..], strings(&["--bind", &save, &target]));
    // The bind comes after the game folder's own bind, so it lies over it.
    let game = view.iter().position(|arg| arg == &r.game).unwrap();
    assert!(game < view.len() - 3);
}

#[test]
fn a_save_bind_outside_the_allowed_folders_is_refused() {
    let r = roots();
    let save = format!("{}/save", r.saves);
    let locations = [
        location("save", &save),
        location("other", &format!("{}/b", r.saves)),
    ];
    let refusal = |cwd: Option<&str>, sandbox: LaunchSandbox| {
        view(&launch(&r, cwd, &locations), &sandbox).unwrap_err()
    };
    let inside = format!("{}/save", r.game);
    assert_eq!(
        refusal(Some(&r.game), binds(&[("missing", &inside)])),
        "save bind \"missing\" must name one of the plan's saveLocations"
    );
    assert_eq!(
        refusal(
            Some(&r.game),
            binds(&[("save", &inside), ("save", &format!("{}/b", r.game))])
        ),
        "each save location is bound at most once"
    );
    assert!(
        refusal(None, binds(&[("save", &inside)])).starts_with("a save bind needs a game folder")
    );
    for target in [
        r.game.clone(),
        format!("{}/elsewhere", r.account),
        format!("{}/inner", r.saves),
        r.cache.clone(),
        "/etc/korri".into(),
    ] {
        assert_eq!(
            refusal(Some(&r.game), binds(&[("save", &target)])),
            "a save bind's path must be inside the game folder",
            "{target}"
        );
    }
    for target in ["/nix/store/x", "/proc/1", "/dev/korri", "/sys/korri"] {
        assert!(refusal(Some(&r.game), binds(&[("save", target)]))
            .ends_with("must not be under /nix/store, /proc, /dev or /sys"));
    }
    for target in ["relative", "/", "/a/../b", "/a/./b", "/a//b", "/a/"] {
        assert!(refusal(Some(&r.game), binds(&[("save", target)]))
            .starts_with("a save bind's path must be an absolute path"));
    }
    // Through a symlink inside the game folder that leads out of it.
    std::os::unix::fs::symlink(&r.cache, format!("{}/link", r.game)).unwrap();
    assert_eq!(
        refusal(
            Some(&r.game),
            binds(&[("save", &format!("{}/link/save", r.game))])
        ),
        "a save bind's path must be inside the game folder"
    );
    // A file is not a folder.
    std::fs::write(format!("{}/file", r.game), b"").unwrap();
    assert_eq!(
        refusal(
            Some(&r.game),
            binds(&[("save", &format!("{}/file", r.game))])
        ),
        "a save bind's path must be a whole folder"
    );
    assert_eq!(
        refusal(
            Some(&r.game),
            binds(&[
                ("save", &format!("{}/a", r.game)),
                ("other", &format!("{}/a/b", r.game))
            ])
        ),
        "two save binds must not share or nest their paths"
    );
}

#[test]
fn a_writable_folder_under_the_kernels_views_or_the_store_is_refused() {
    let r = roots();
    let mut bad = launch(&r, None, &[]);
    bad.save_root = "/proc/self";
    assert_eq!(
        view(&bad, &LaunchSandbox::default()).unwrap_err(),
        "saveRoot must not be under /nix/store, /proc, /dev or /sys"
    );
    let mut bad = launch(&r, None, &[]);
    bad.cache_root = "/";
    assert!(view(&bad, &LaunchSandbox::default())
        .unwrap_err()
        .starts_with("cacheRoot must be an absolute path"));
}

#[test]
fn only_the_units_runtime_folder_replaces_the_token() {
    let args = |values: &[&str]| -> Vec<OsString> { values.iter().map(OsString::from).collect() };
    let given = args(&[
        "--ro-bind",
        "/",
        "/",
        RUNTIME_DIR,
        "--",
        "/game",
        RUNTIME_DIR,
    ]);
    // Not the unit's runtime folder, or missing: the token goes.
    for dir in [
        None,
        Some("/home/korri"),
        Some("/run/korri-game-"),
        Some("/run/korri-game-a/b"),
        Some("/run/korri-game-missing"),
    ] {
        assert_eq!(
            expand(&given, dir.map(OsStr::new)),
            args(&["--ro-bind", "/", "/", "--", "/game", RUNTIME_DIR]),
            "{dir:?}"
        );
    }
}

fn plan(env: &[(&str, &str)]) -> PluginLaunchOutput {
    PluginLaunchOutput {
        command: "/bin/game".into(),
        args: vec!["a".into()],
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        env_unset: vec![],
        cwd: None,
        directories: vec![],
        files: vec![],
        toml_updates: vec![],
        ini_updates: vec![],
        save_locations: vec![],
        diagnostics: vec![],
        applied_settings: vec![],
        sandbox: Some(LaunchSandbox::default()),
    }
}

#[test]
fn the_xdg_folders_are_the_save_and_cache_folders_unless_the_plan_names_them() {
    let mut given = plan(&[("XDG_DATA_HOME", "/own")]);
    given.env_unset.push("XDG_CACHE_HOME".into());
    default_env(&mut given, "/saves/game", "/cache");
    assert_eq!(
        given.env,
        HashMap::from([
            ("XDG_DATA_HOME".to_string(), "/own".to_string()),
            ("XDG_CONFIG_HOME".to_string(), "/saves/game".to_string()),
        ])
    );
    let mut given = plan(&[]);
    default_env(&mut given, "/saves/game", "/cache");
    assert_eq!(given.env["XDG_DATA_HOME"], "/saves/game");
    assert_eq!(given.env["XDG_CACHE_HOME"], "/cache");
}

fn input(r: &Roots) -> PluginLaunchInput {
    serde_json::from_value(serde_json::json!({
        "runnerId": "@test:game/main", "program": "/bin/game",
        "accountRoot": r.account, "saveRoot": r.saves, "cacheRoot": r.cache,
        "files": {}, "artifacts": {},
    }))
    .unwrap()
}

#[test]
fn without_bubblewrap_save_binds_and_their_save_locations_are_dropped() {
    let r = roots();
    let mut given = plan(&[]);
    given.save_locations = vec![
        location("save", &format!("{}/s", r.saves)),
        location("kept", &format!("{}/k", r.saves)),
    ];
    given.sandbox = Some(binds(&[("save", &format!("{}/s", r.game))]));
    let warning = apply(&mut given, &input(&r), None, Path::new("/p"))
        .unwrap()
        .unwrap();
    assert_eq!(warning.message, UNBOUND);
    assert_eq!(given.save_locations.len(), 1);
    assert_eq!(given.save_locations[0].key, "kept");
    assert_eq!(given.sandbox, None);
    assert!(given.env.is_empty());
    // A sandbox without save binds needs no warning.
    let mut given = plan(&[]);
    assert!(apply(&mut given, &input(&r), None, Path::new("/p"))
        .unwrap()
        .is_none());
}

#[test]
fn a_sandboxed_launch_puts_its_view_in_place_of_the_host_view_after_composition() {
    let Ok(bwrap) = super::super::bubblewrap::program() else {
        return;
    };
    let r = roots();
    let mut given = plan(&[]);
    given.cwd = Some(r.game.clone());
    let runner = vec!["/bin/game".to_string(), "a".into()];
    super::super::bubblewrap::wrap_with(&mut given, "/k/korrid", bwrap);
    // A modifier put a program before the wrapped runner.
    given.args.insert(0, given.command.clone());
    given.command = "/bin/gamescope".into();
    let input = input(&r);
    assert!(apply(&mut given, &input, Some(&runner), Path::new("/p"))
        .unwrap()
        .is_none());
    assert_eq!(given.command, "/bin/gamescope");
    assert_eq!(
        given.args[..3],
        strings(&["/k/korrid", "bubblewrap-enter", bwrap])
    );
    assert_eq!(given.args[3..6], strings(&["--ro-bind", "/", "/"]));
    assert_eq!(given.env["XDG_DATA_HOME"], r.saves);
    assert_eq!(
        check(true, &input, &given, &runner).unwrap().unwrap(),
        view(&Launch::of(&input, &given), &LaunchSandbox::default()).unwrap()
    );
    // A view that no longer matches the device is refused in the unit.
    let mut moved = input.clone();
    moved.save_root = format!("{}/other", r.account);
    assert_eq!(check(true, &moved, &given, &runner).unwrap_err(), CHANGED);
    // The host view no longer holds it either.
    given.sandbox = None;
    assert_eq!(
        check(true, &input, &given, &runner).unwrap_err(),
        super::super::bubblewrap::DROPPED
    );
}

/// Run Korri's own bubblewrap with a sandbox view, as the game would.
/// Skipped where bubblewrap cannot start. The folder above the account root
/// that the game user may only pass through (#660) needs an owner outside the
/// user namespace, so root: `game-stop-vm-test.nix` holds that case.
#[test]
fn a_real_sandbox_writes_only_its_own_folders() {
    let Ok(bwrap) = super::super::bubblewrap::program() else {
        return;
    };
    if super::super::bubblewrap::probe_with(bwrap, &super::super::bubblewrap::mount_view(), None)
        .is_err()
    {
        eprintln!("skipped: bubblewrap cannot start here");
        return;
    }
    let r = roots_in(&std::env::current_dir().unwrap());
    let save = format!("{}/save", r.saves);
    let target = format!("{}/data/save", r.game);
    std::fs::create_dir_all(&save).unwrap();
    std::fs::write(format!("{save}/slot"), b"kept").unwrap();
    let outside = format!("{}/outside", r.base);
    std::fs::create_dir_all(&outside).unwrap();
    let locations = [location("save", &save)];
    let view = view(
        &launch(&r, Some(&r.game), &locations),
        &binds(&[("save", &target)]),
    )
    .unwrap();
    let script = format!(
        "set -e; cat '{target}/slot' > '{saves}/seen'; touch '{game}/ini' '{cache}/c'; \
         if touch '{outside}/x' 2>/dev/null; then exit 3; fi; \
         if touch '{account}/x' 2>/dev/null; then exit 4; fi; \
         test -c /dev/null; echo ok",
        saves = r.saves,
        game = r.game,
        cache = r.cache,
        account = r.account,
    );
    let view: Vec<OsString> = view.iter().map(OsString::from).collect();
    let output = std::process::Command::new(bwrap)
        .args(expand(&view, None))
        .args(["--", "/bin/sh", "-c", &script])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(format!("{}/seen", r.saves)).unwrap(), b"kept");
    assert!(Path::new(&format!("{}/ini", r.game)).exists());
    assert!(!Path::new(&format!("{outside}/x")).exists());
}
