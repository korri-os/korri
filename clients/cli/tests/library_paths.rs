//! ADR 0100: `korri library paths GAME` reads korrid's `app.library.paths`
//! and shows each key's written form and the folder it names.
use axum::{extract::State, routing::post, Json, Router};
use korrid::{library_paths::*, *};
use std::{
    collections::VecDeque,
    process::{Command, Output},
    sync::{Arc, Mutex},
};

type Shared = Arc<Mutex<(Vec<RpcRequest>, VecDeque<RpcResponse>)>>;

/// Runs the CLI against a korrid stand-in that answers `responses` in order
/// and records each request.
fn run(responses: Vec<RpcResponse>, args: &[&str]) -> (Output, Vec<RpcRequest>) {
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
    let output = Command::new(env!("CARGO_BIN_EXE_korri"))
        .args(args)
        .arg("--socket")
        .arg(root.path().join("cli.sock"))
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
