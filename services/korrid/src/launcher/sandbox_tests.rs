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
        layer: None,
        home: None,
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
    let warning = apply(&mut given, &input(&r), None, Path::new("/p"), None)
        .unwrap()
        .unwrap();
    assert_eq!(warning.message, UNBOUND);
    assert_eq!(given.save_locations.len(), 1);
    assert_eq!(given.save_locations[0].key, "kept");
    assert_eq!(given.sandbox, None);
    assert!(given.env.is_empty());
    // A sandbox without save binds needs no warning.
    let mut given = plan(&[]);
    assert!(apply(&mut given, &input(&r), None, Path::new("/p"), None)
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
    assert!(
        apply(&mut given, &input, Some(&runner), Path::new("/p"), None)
            .unwrap()
            .is_none()
    );
    assert_eq!(given.command, "/bin/gamescope");
    assert_eq!(
        given.args[..3],
        strings(&["/k/korrid", "bubblewrap-enter", bwrap])
    );
    assert_eq!(given.args[3..6], strings(&["--ro-bind", "/", "/"]));
    assert_eq!(given.env["XDG_DATA_HOME"], r.saves);
    assert_eq!(
        check(true, &input, &given, &runner, None).unwrap().unwrap(),
        view(&Launch::of(&input, &given, None), &LaunchSandbox::default()).unwrap()
    );
    // A view that no longer matches the device is refused in the unit.
    let mut moved = input.clone();
    moved.save_root = format!("{}/other", r.account);
    assert_eq!(
        check(true, &moved, &given, &runner, None).unwrap_err(),
        CHANGED
    );
    // The host view no longer holds it either.
    given.sandbox = None;
    assert_eq!(
        check(true, &input, &given, &runner, None).unwrap_err(),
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

/// A release program's folder in the temporary root, outside the account,
/// as `/var/lib/korri/programs/<game>` is.
fn program_folder(r: &Roots) -> String {
    let folder = format!("{}/programs/game", r.base);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The runtime user's home folder in the temporary root, outside the
/// account, as `/home/korri` is.
fn home_folder(r: &Roots) -> String {
    let folder = format!("{}/home/korri", r.base);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn release_input(r: &Roots, program: &str) -> PluginLaunchInput {
    let mut input = input(r);
    input.program = format!("{program}/run");
    input.paths = Some(crate::config::release_paths::ProgramPaths {
        cache: format!("{}/caches/game", r.account),
        logs: vec![],
        cwd: program.into(),
    });
    input
}

/// ADR 0015, 2026-12-08: the device is the lower layer of a release
/// program's folders, and the layer under its save folder takes their
/// writes. `/tmp`, the cache folders and the save folder stay writable
/// binds, outside the layer.
#[test]
fn a_release_programs_folders_are_overlays_on_its_layer() {
    let r = roots();
    let program = program_folder(&r);
    let cache = format!("{}/caches/game", r.account);
    std::fs::create_dir_all(&cache).unwrap();
    let mut layered = launch(&r, Some(&program), &[]);
    layered.program_cache = Some(&cache);
    layered.layer = Some([&program, &program]);
    let view = view(&layered, &LaunchSandbox::default()).unwrap();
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
        "--overlay-src",
        &program,
        "--overlay",
        &format!("{}/.layer{program}", r.saves),
        &format!("{}/.layer-work{program}", r.saves),
        &program,
    ]);
    expected.extend(strings(&["--bind-try", &r.cache, &r.cache]));
    expected.extend(strings(&["--bind", &r.saves, &r.saves]));
    expected.extend(strings(&["--bind", &cache, &cache]));
    expected.push(RUNTIME_DIR.into());
    assert_eq!(view, expected);
    // The layer replaces save binds.
    let locations = [location("save", &format!("{}/save", r.saves))];
    layered.save_locations = &locations;
    let bound = binds(&[("save", &format!("{program}/save"))]);
    assert!(view_err(&layered, &bound).contains("no save binds"));
}

fn view_err(launch: &Launch, sandbox: &LaunchSandbox) -> String {
    view(launch, sandbox).unwrap_err()
}

#[test]
fn the_layer_covers_each_folder_once_and_never_a_save_cache_or_store_folder() {
    let r = roots();
    let program = program_folder(&r);
    let inner = format!("{program}/data");
    let in_saves = format!("{}/save", r.saves);
    for folder in [&inner, &in_saves] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mut layered = launch(&r, None, &[]);
    layered.layer = Some([&inner, &program]);
    assert_eq!(overlaid(&layered).unwrap(), [PathBuf::from(&program)]);
    // The saves and the cache are writable already; the store stays
    // read-only.
    layered.layer = Some([&in_saves, &r.cache]);
    assert!(overlaid(&layered).unwrap().is_empty());
    if Path::new("/nix/store").is_dir() {
        layered.layer = Some(["/nix/store", &in_saves]);
        assert!(overlaid(&layered).unwrap().is_empty());
    }
    // A folder that holds the saves cannot be a lower layer.
    layered.layer = Some([&program, &r.account]);
    assert!(overlaid(&layered)
        .unwrap_err()
        .contains("holds the game's saves"));
    // Without a layer nothing is overlaid.
    assert!(overlaid(&launch(&r, Some(&program), &[]))
        .unwrap()
        .is_empty());
}

#[test]
fn a_mount_point_is_read_as_the_kernel_escapes_it() {
    assert_eq!(unescape("/a\\040b\\134c"), "/a b\\c");
    assert_eq!(unescape("/plain\\0"), "/plain\\0");
    assert!(no_mount_inside(&[PathBuf::from("/")]).is_err());
    assert!(no_mount_inside(&[]).is_ok());
}

/// The runtime user's home folder `folder`, with `private` folders in it.
fn home(folder: &str, private: &[&str]) -> Home {
    Home {
        folder: folder.into(),
        private: private.iter().map(|p| format!("{folder}/{p}")).collect(),
    }
}

/// ADR 0015, 2026-12-09: the layer covers the runtime user's home folder
/// too, and the sandbox hides the home's private folders over it; a program
/// inside the home folder is covered once, and a home that holds the saves
/// refuses the launch.
#[test]
fn the_layer_covers_the_runtime_users_home_and_hides_its_private_folders() {
    let r = roots();
    let program = program_folder(&r);
    let folder = home_folder(&r);
    let home = home(&folder, &[".config/sunshine", ".config/moonlight"]);
    let mut layered = launch(&r, None, &[]);
    layered.layer = Some([&program, &program]);
    layered.home = Some(&home);
    assert_eq!(
        overlaid(&layered).unwrap(),
        [PathBuf::from(&program), PathBuf::from(&folder)]
    );
    let view = view(&layered, &LaunchSandbox::default()).unwrap();
    let at = view
        .iter()
        .rposition(|option| option == "--overlay-src")
        .unwrap();
    let mut expected = strings(&[
        "--overlay-src",
        &folder,
        "--overlay",
        &format!("{}/.layer{folder}", r.saves),
        &format!("{}/.layer-work{folder}", r.saves),
        &folder,
    ]);
    for private in &home.private {
        expected.extend(strings(&["--perms", "0000", "--tmpfs", private]));
        expected.extend(strings(&["--remount-ro", private]));
    }
    assert_eq!(view[at..at + expected.len()], expected);
    // A program inside the home folder is covered by the home's overlay.
    let inside = format!("{folder}/Games/game");
    std::fs::create_dir_all(&inside).unwrap();
    layered.layer = Some([&inside, &inside]);
    assert_eq!(overlaid(&layered).unwrap(), [PathBuf::from(&folder)]);
    // A home folder that holds the saves cannot be a lower layer.
    let holds = Home {
        folder: r.base.clone(),
        private: vec![],
    };
    layered.home = Some(&holds);
    assert!(overlaid(&layered)
        .unwrap_err()
        .contains("holds the game's saves"));
    // Without a layer the home folder is not overlaid.
    layered.layer = None;
    layered.home = Some(&home);
    assert!(overlaid(&layered).unwrap().is_empty());
}

/// A game unit leaves its private home folders to the sandbox exactly when
/// its prepared launch layers the home folder.
#[test]
fn a_unit_leaves_the_private_folders_of_a_layered_home_to_its_sandbox() {
    let r = roots();
    let program = program_folder(&r);
    let input = release_input(&r, &program);
    let layered = home("/home/korri", &[".config/sunshine"]);
    let command = |prepared: serde_json::Value| -> Vec<String> {
        let input = serde_json::to_string(&input).unwrap();
        ["/k/korrid", "plugin-launch", "/p/plugin.ts", &input, "{}"]
            .map(String::from)
            .into_iter()
            .chain([prepared.to_string()])
            .collect()
    };
    let prepared = |home: Option<&Home>| serde_json::json!({"plan": plan(&[]), "runnerArgv": ["/bin/game"], "bubblewrap": true, "home": home});
    assert_eq!(
        left_to_sandbox(&command(prepared(Some(&layered)))),
        [PathBuf::from("/home/korri/.config/sunshine")]
    );
    assert!(left_to_sandbox(&command(prepared(None))).is_empty());
    let mut other = command(prepared(Some(&layered)));
    other[1] = "plugin-prepare".into();
    assert!(left_to_sandbox(&other).is_empty());
    assert!(left_to_sandbox(&command(serde_json::json!("not a handoff"))).is_empty());
}

#[test]
fn a_release_program_runs_in_the_sandbox_with_its_layer_unless_bubblewrap_is_off() {
    let Ok(bwrap) = super::super::bubblewrap::program() else {
        return;
    };
    let r = roots();
    let program = program_folder(&r);
    let input = release_input(&r, &program);
    let runner = vec!["/bin/game".to_string(), "a".into()];
    let unwrapped = || PluginLaunchOutput {
        sandbox: None,
        ..plan(&[])
    };
    // bubblewrap off for this place: no sandbox and no layer, with a warning.
    let mut given = unwrapped();
    let warning = apply(&mut given, &input, None, Path::new("/p"), None)
        .unwrap()
        .unwrap();
    assert_eq!(warning.message, NO_LAYER);
    assert_eq!(given.sandbox, None);
    assert!(given.save_locations.is_empty());
    // On, the default: the sandbox, and the layer as the location `layer`,
    // over the runtime user's home too.
    let folder = home_folder(&r);
    let home = home(&folder, &[".config/sunshine"]);
    let mut given = unwrapped();
    super::super::bubblewrap::wrap_with(&mut given, "/k/korrid", bwrap);
    apply(
        &mut given,
        &input,
        Some(&runner),
        Path::new("/p"),
        Some(&home),
    )
    .unwrap();
    assert_eq!(given.sandbox, Some(LaunchSandbox::default()));
    assert_eq!(
        given.save_locations,
        [location("layer", &format!("{}/.layer", r.saves))]
    );
    let has = |option: &str, folder: &str| given.args.windows(2).any(|p| p == [option, folder]);
    assert!(has("--overlay-src", &program) && has("--overlay-src", &folder));
    assert!(has("--tmpfs", &home.private[0]));
    let view = view(
        &Launch::of(&input, &given, Some(&home)),
        &LaunchSandbox::default(),
    );
    assert_eq!(
        check(true, &input, &given, &runner, Some(&home)).unwrap(),
        Some(view.unwrap())
    );
    // A handoff that names another home: the view changed.
    let other = Home {
        folder: program.clone(),
        private: vec![],
    };
    assert_eq!(
        check(true, &input, &given, &runner, Some(&other)).unwrap_err(),
        CHANGED
    );
    // A plan may not name the layer's key itself.
    let mut given = unwrapped();
    given.save_locations = vec![location("layer", &format!("{}/mine", r.saves))];
    super::super::bubblewrap::wrap_with(&mut given, "/k/korrid", bwrap);
    assert!(
        apply(&mut given, &input, Some(&runner), Path::new("/p"), None)
            .unwrap_err()
            .contains("is Korri's")
    );
}

/// Run Korri's own bubblewrap with a layered view: writes and deletions in
/// the program's folder land in the layer, the device stays as it was, and
/// the cache is written in place. Skipped where bubblewrap cannot start.
#[test]
fn a_real_layer_takes_every_write_but_the_cache() {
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
    let program = program_folder(&r);
    std::fs::write(format!("{program}/shipped"), b"lower").unwrap();
    std::fs::write(format!("{program}/old"), b"old").unwrap();
    let cache = format!("{}/caches/game", r.account);
    std::fs::create_dir_all(&cache).unwrap();
    // A home folder with a private folder the game must not see.
    let folder = home_folder(&r);
    let home = home(&folder, &[".config/keys"]);
    std::fs::create_dir_all(&home.private[0]).unwrap();
    std::fs::write(format!("{}/key", home.private[0]), b"secret").unwrap();
    let mut layered = launch(&r, Some(&program), &[]);
    layered.program_cache = Some(&cache);
    layered.layer = Some([&program, &program]);
    layered.home = Some(&home);
    let view = view(&layered, &LaunchSandbox::default()).unwrap();
    let saves = Path::new(&r.saves);
    for folder in overlaid(&layered).unwrap() {
        std::fs::create_dir_all(crate::saves::layer::upper(saves, &folder)).unwrap();
        std::fs::create_dir_all(crate::saves::layer::work(saves, &folder)).unwrap();
    }
    let script = format!(
        "set -e; cd '{program}'; echo new > written; echo changed > shipped; rm old; \
         test \"$(cat shipped)\" = changed; test ! -e old; echo c > '{cache}/c'; \
         cd '{folder}'; mkdir -p .local/state; echo s > .local/state/s; echo h > h; \
         for c in 'cat .config/keys/key' 'ls .config/keys' 'touch .config/keys/new'; do \
         if $c; then exit 9; fi; done"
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
    let upper = crate::saves::layer::upper(saves, Path::new(&program));
    assert_eq!(std::fs::read(upper.join("written")).unwrap(), b"new\n");
    assert_eq!(std::fs::read(upper.join("shipped")).unwrap(), b"changed\n");
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let whiteout = std::fs::symlink_metadata(upper.join("old")).unwrap();
    assert!(whiteout.file_type().is_char_device() && whiteout.rdev() == 0);
    let mut names: Vec<_> = std::fs::read_dir(&upper)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["old", "shipped", "written"]);
    // The device is as it was; the cache took its write in place.
    assert_eq!(
        std::fs::read(format!("{program}/shipped")).unwrap(),
        b"lower"
    );
    assert!(Path::new(&format!("{program}/old")).exists());
    assert!(!Path::new(&format!("{program}/written")).exists());
    assert_eq!(std::fs::read(format!("{cache}/c")).unwrap(), b"c\n");
    // The home folder's writes are in the layer, its private folder is as it
    // was, and the layer holds no copy of it.
    let upper = crate::saves::layer::upper(saves, Path::new(&folder));
    assert_eq!(std::fs::read(upper.join("h")).unwrap(), b"h\n");
    assert_eq!(std::fs::read(upper.join(".local/state/s")).unwrap(), b"s\n");
    assert!(!Path::new(&format!("{folder}/h")).exists());
    let keys: Vec<_> = std::fs::read_dir(&home.private[0]).unwrap().collect();
    assert_eq!(keys.len(), 1);
    assert!(!upper.join(".config/keys/key").exists());
    // overlayfs leaves its work folder without permissions; open it again so
    // the temporary root can go.
    use std::os::unix::fs::PermissionsExt;
    for folder in [&program, &folder] {
        let work = crate::saves::layer::work(saves, Path::new(folder)).join("work");
        std::fs::set_permissions(work, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}
