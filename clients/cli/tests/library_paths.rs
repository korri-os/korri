//! ADR 0100: `korri library paths GAME` reads korrid's `app.library.paths`
//! and shows each key's written form and the folder it names;
//! `korri library program` writes through `app.library.program` and shows
//! the same view.
use axum::{extract::State, routing::post, Json, Router};
use korrid::{library_paths::*, library_program::*, *};
use std::{
    collections::VecDeque,
    process::{Command, Output},
    sync::{Arc, Mutex},
};

type Shared = Arc<Mutex<(Vec<RpcRequest>, VecDeque<RpcResponse>)>>;

/// Runs the CLI against a korrid stand-in that answers `responses` in order
/// and records each request.
fn run(responses: Vec<RpcResponse>, args: &[&str]) -> (Output, Vec<RpcRequest>) {
    run_in(None, responses, args)
}

/// As `run`, from the working folder `cwd`.
fn run_in(
    cwd: Option<&std::path::Path>,
    responses: Vec<RpcResponse>,
    args: &[&str],
) -> (Output, Vec<RpcRequest>) {
    let root = tempfile::tempdir().unwrap();
    let listener = std::os::unix::net::UnixListener::bind(root.path().join("cli.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let shared: Shared = Arc::new(Mutex::new((vec![], responses.into())));
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let state = shared.clone();
    let thread = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                let app = Router::new()
                    .route(
                        "/rpc",
                        post(
                            |State(state): State<Shared>, Json(request): Json<RpcRequest>| async move {
                                let mut state = state.lock().unwrap();
                                state.0.push(request);
                                Json(state.1.pop_front().expect("configured response"))
                            },
                        ),
                    )
                    .with_state(state);
                axum::serve(tokio::net::UnixListener::from_std(listener).unwrap(), app)
                    .with_graceful_shutdown(async {
                        let _ = stopped.await;
                    })
                    .await
                    .unwrap();
            })
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_korri"));
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let output = command
        // Before the arguments: everything after `--` is the program's.
        .arg("--socket")
        .arg(root.path().join("cli.sock"))
        .args(args)
        .output()
        .unwrap();
    stop.send(()).unwrap();
    thread.join().unwrap();
    let calls = std::mem::take(&mut shared.lock().unwrap().0);
    (output, calls)
}

fn games() -> RpcResponse {
    RpcResponse::LocalGamesList(LocalGamesListOutcome::Ok(LocalGames {
        games: vec![launcher::LocalGame {
            id: "ico".into(),
            title: "ICO".into(),
            system: "ps2".into(),
            system_id: Some("ps2".into()),
            identity: None,
            release_identity: None,
            cover_asset_id: None,
            media: None,
            play_stats: None,
        }],
        failures: None,
        unrouted: None,
    }))
}

fn path(key: &str, written: &str, default: bool, resolved: &str) -> PathView {
    PathView {
        key: key.into(),
        written: written.into(),
        default,
        resolved: resolved.into(),
    }
}

/// The read finds the game by title, asks korrid for its paths, and shows
/// each key, its written form, korrid's defaults and the resolved folder,
/// and why a launch would refuse them.
#[test]
fn library_paths_show_each_key_written_and_resolved() {
    let saves = "/var/lib/korri/users/k/saves/ico";
    let found = RpcResponse::LibraryPaths(LibraryPathsOutcome::Ok(LibraryPaths {
        game_id: "ico".into(),
        releases: vec![ReleasePathsView {
            release_id: "sces-50760".into(),
            program: "/var/lib/korri/programs/ico/ico".into(),
            paths: vec![
                path(
                    "save",
                    "{saves}/ico-pc/ico-pc/memcard",
                    false,
                    &format!("{saves}/ico-pc/ico-pc/memcard"),
                ),
                path(
                    "states",
                    "{saves}/ico-pc/ico-pc/states",
                    false,
                    &format!("{saves}/ico-pc/ico-pc/states"),
                ),
                path(
                    "cache",
                    "{cache}",
                    true,
                    "/var/lib/korri/users/k/caches/ico",
                ),
                path("cwd", "{program-dir}", true, "/var/lib/korri/programs/ico"),
            ],
            problem: Some("paths.save `{saves}/x` must be inside the game's save folder".into()),
        }],
    }));
    let (output, calls) = run(vec![games(), found], &["library", "paths", "ICO"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(matches!(&calls[1], RpcRequest::LibraryPaths(r) if r.game_id == "ico"));
    let human = String::from_utf8_lossy(&output.stdout);
    for line in [
        "program: /var/lib/korri/programs/ico/ico",
        "paths:",
        "  save:    \"{saves}/ico-pc/ico-pc/memcard\"  ->  /var/lib/korri/users/k/saves/ico/ico-pc/ico-pc/memcard",
        "  cache:   \"{cache}\" (default)  ->  /var/lib/korri/users/k/caches/ico",
        "  cwd:     \"{program-dir}\" (default)  ->  /var/lib/korri/programs/ico",
        "A launch refuses these paths: paths.save",
    ] {
        assert!(human.contains(line), "{line}\n{human}");
    }

    let none = RpcResponse::LibraryPaths(LibraryPathsOutcome::Ok(LibraryPaths {
        game_id: "ico".into(),
        releases: vec![],
    }));
    let (output, _) = run(vec![games(), none], &["library", "paths", "ico"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("No release of ico names a program."));

    let failed = RpcResponse::LibraryPaths(LibraryPathsOutcome::Err(RpcFailure::new(
        "DeviceNeedsOwner",
        "This device needs an owner before starting a game.",
    )));
    let (output, _) = run(vec![games(), failed], &["library", "paths", "ico"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("needs an owner"));
}

/// `{content-dir}`, the folder that holds the game file, shows as written
/// and as the folder it names on this device.
#[test]
fn library_paths_show_a_cwd_in_the_game_files_folder() {
    let found = RpcResponse::LibraryPaths(LibraryPathsOutcome::Ok(LibraryPaths {
        game_id: "ico".into(),
        releases: vec![ReleasePathsView {
            release_id: "sces-50760".into(),
            program: "/var/lib/korri/programs/ico/ico".into(),
            paths: vec![path(
                "cwd",
                "{content-dir}/Data",
                false,
                "/srv/games/ico/Data",
            )],
            problem: None,
        }],
    }));
    let (output, _) = run(vec![games(), found], &["library", "paths", "ico"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let human = String::from_utf8_lossy(&output.stdout);
    assert!(
        human.contains("  cwd:  \"{content-dir}/Data\"  ->  /srv/games/ico/Data"),
        "{human}"
    );
}

/// `{game-dir}`, the game's own folder in its storage, shows as written and
/// as the folder it names on this device; a game file directly in its
/// storage root shows korrid's refusal.
#[test]
fn library_paths_show_a_cwd_in_the_games_own_folder() {
    let refusal = "paths.cwd `{game-dir}/Data` names {game-dir}, but the game file `/srv/ps2/ico.iso` is directly in its storage folder `/srv/ps2`";
    let found = RpcResponse::LibraryPaths(LibraryPathsOutcome::Ok(LibraryPaths {
        game_id: "ico".into(),
        releases: vec![
            ReleasePathsView {
                release_id: "sces-50760".into(),
                program: "/var/lib/korri/programs/ico/ico".into(),
                paths: vec![path("cwd", "{game-dir}/Data", false, "/srv/games/ico/Data")],
                problem: None,
            },
            ReleasePathsView {
                release_id: "flat".into(),
                program: "/var/lib/korri/programs/ico/ico".into(),
                paths: vec![],
                problem: Some(refusal.into()),
            },
        ],
    }));
    let (output, _) = run(vec![games(), found], &["library", "paths", "ico"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let human = String::from_utf8_lossy(&output.stdout);
    let refused = format!("A launch refuses these paths: {refusal}");
    for line in [
        "  cwd:  \"{game-dir}/Data\"  ->  /srv/games/ico/Data",
        refused.as_str(),
    ] {
        assert!(human.contains(line), "{line}\n{human}");
    }
}

fn ico_program(paths: Vec<PathView>) -> RpcResponse {
    RpcResponse::LibraryProgram(LibraryPathsOutcome::Ok(LibraryPaths {
        game_id: "ico".into(),
        releases: vec![ReleasePathsView {
            release_id: "sces-50760".into(),
            program: "/var/lib/korri/programs/ico/ico".into(),
            paths,
            problem: None,
        }],
    }))
}

/// `korri library program` sends the program, the place args after `--`
/// with their tokens, `--save` and `--release` to korrid, and prints the
/// game's paths view from korrid's answer.
#[test]
fn library_program_sets_the_program_and_shows_the_paths() {
    let saved = ico_program(vec![path(
        "save",
        "{saves}/memcard",
        false,
        "/var/lib/korri/users/k/saves/ico/memcard",
    )]);
    let (output, calls) = run(
        vec![games(), saved],
        &[
            "library",
            "program",
            "ICO",
            "/var/lib/korri/programs/ico/ico",
            "--release",
            "sces-50760",
            "--save",
            "{saves}/memcard",
            "--",
            "--fullscreen",
            "{content}",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let RpcRequest::LibraryProgram(request) = &calls[1] else {
        panic!("{calls:?}");
    };
    assert_eq!(
        request,
        &LibraryProgramRequest {
            game_id: "ico".into(),
            release_id: Some("sces-50760".into()),
            change: LibraryProgramChange::Set {
                program: "/var/lib/korri/programs/ico/ico".into(),
                args: Some(vec!["--fullscreen".into(), "{content}".into()]),
                save: Some("{saves}/memcard".into()),
            },
        }
    );
    let human = String::from_utf8_lossy(&output.stdout);
    for line in [
        "program: /var/lib/korri/programs/ico/ico",
        "  save:  \"{saves}/memcard\"  ->  /var/lib/korri/users/k/saves/ico/memcard",
    ] {
        assert!(human.contains(line), "{line}\n{human}");
    }

    // A relative program is this folder's; without `--` the place args stay.
    let folder = tempfile::tempdir().unwrap();
    let (output, calls) = run_in(
        Some(folder.path()),
        vec![games(), ico_program(vec![])],
        &["library", "program", "ico", "bin/ico"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let expected = folder.path().join("bin/ico").display().to_string();
    assert!(
        matches!(&calls[1], RpcRequest::LibraryProgram(LibraryProgramRequest {
            release_id: None,
            change: LibraryProgramChange::Set { program, args: None, save: None },
            ..
        }) if *program == expected),
        "{calls:?}"
    );
}

/// `--clear` asks korrid to remove the release's program; korrid's
/// refusal is printed and fails the command; a program and `--clear`
/// together, or neither, is a usage error that reaches no korrid.
#[test]
fn library_program_clears_and_reports_refusals() {
    let cleared = RpcResponse::LibraryProgram(LibraryPathsOutcome::Ok(LibraryPaths {
        game_id: "ico".into(),
        releases: vec![],
    }));
    let (output, calls) = run(
        vec![games(), cleared],
        &["library", "program", "ico", "--clear"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(matches!(
        &calls[1],
        RpcRequest::LibraryProgram(LibraryProgramRequest {
            change: LibraryProgramChange::Clear,
            ..
        })
    ));
    assert!(String::from_utf8_lossy(&output.stdout).contains("No release of ico names a program."));

    let refused = RpcResponse::LibraryProgram(LibraryPathsOutcome::Err(RpcFailure::new(
        "ReleaseRequired",
        "ico has several releases: a, b. Choose one with --release <id>.",
    )));
    let (output, _) = run(
        vec![games(), refused],
        &["library", "program", "ico", "/opt/ico"],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("ico has several releases: a, b."),
        "{output:?}"
    );

    for args in [
        &["library", "program", "ico", "/opt/ico", "--clear"][..],
        &["library", "program", "ico"][..],
        &[
            "library",
            "program",
            "ico",
            "--clear",
            "--save",
            "{saves}/x",
        ][..],
    ] {
        let (output, calls) = run(vec![], args);
        assert_eq!(output.status.code(), Some(2), "{args:?} {output:?}");
        assert!(calls.is_empty(), "{calls:?}");
    }
}
