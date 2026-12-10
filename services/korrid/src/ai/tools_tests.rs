//! The tools' checks on a real temporary folder.
use super::*;

/// A game folder with a save file, a nested folder, a secret beside it and
/// a symlink from inside to the secret.
fn fixture() -> (tempfile::TempDir, Roots, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("saves/ico");
    std::fs::create_dir_all(game.join("memcard")).unwrap();
    std::fs::write(game.join("memcard/slot1.txt"), "SLOT ONE").unwrap();
    std::fs::write(dir.path().join("secret.txt"), "SECRET").unwrap();
    std::os::unix::fs::symlink(dir.path().join("secret.txt"), game.join("escape.txt")).unwrap();
    std::os::unix::fs::symlink(dir.path(), game.join("up")).unwrap();
    let roots = Roots::new([game.clone(), dir.path().join("missing")]).unwrap();
    let game = std::fs::canonicalize(game).unwrap();
    (dir, roots, game)
}

fn call(name: &str, path: &Path) -> ToolCall {
    ToolCall {
        id: "call_1".into(),
        name: name.into(),
        arguments: serde_json::json!({"path": path.display().to_string()}),
    }
}

#[test]
fn a_read_and_a_listing_inside_the_roots_work() {
    let (_dir, roots, game) = fixture();
    assert_eq!(roots.paths(), std::slice::from_ref(&game));
    let (result, seen) = run(&roots, &call(READ_FILE, &game.join("memcard/slot1.txt")));
    assert_eq!(result.content, "SLOT ONE");
    assert_eq!(result.id, "call_1");
    assert_eq!(seen.outcome, "read 8 bytes");
    let (result, _) = run(&roots, &call(LIST_FOLDER, &game));
    assert!(
        result.content.contains("folder memcard/"),
        "{}",
        result.content
    );
    assert!(
        result.content.contains("link escape.txt"),
        "{}",
        result.content
    );
}

#[test]
fn paths_outside_the_roots_are_refused() {
    let (dir, roots, game) = fixture();
    for path in [
        dir.path().join("secret.txt"),
        PathBuf::from("/etc/passwd"),
        game.join("../../secret.txt"),
        game.join("memcard/../memcard/slot1.txt"),
        PathBuf::from("memcard/slot1.txt"),
    ] {
        for tool in [READ_FILE, LIST_FOLDER] {
            let (result, seen) = run(&roots, &call(tool, &path));
            assert!(
                result.content.starts_with("Refused: "),
                "{path:?}: {}",
                result.content
            );
            assert!(!result.content.contains("SECRET"));
            assert!(seen.outcome.starts_with("refused: "));
        }
    }
    let (result, _) = run(&roots, &call(LIST_FOLDER, Path::new("/")));
    assert!(result.content.starts_with("Refused: "));
}

#[test]
fn a_symlink_that_leaves_the_roots_is_refused() {
    let (_dir, roots, game) = fixture();
    let (result, _) = run(&roots, &call(READ_FILE, &game.join("escape.txt")));
    assert_eq!(
        result.content,
        format!(
            "Refused: {} leads outside the game's folders",
            game.join("escape.txt").display()
        )
    );
    let (result, _) = run(&roots, &call(LIST_FOLDER, &game.join("up")));
    assert!(
        result.content.contains("leads outside"),
        "{}",
        result.content
    );
    let (result, _) = run(&roots, &call(READ_FILE, &game.join("up/secret.txt")));
    assert!(
        result.content.contains("leads outside"),
        "{}",
        result.content
    );
}

#[test]
fn a_large_file_is_cut_and_an_unknown_tool_is_refused() {
    let (_dir, roots, game) = fixture();
    std::fs::write(game.join("big.txt"), "y".repeat(100_000)).unwrap();
    let (result, seen) = run(&roots, &call(READ_FILE, &game.join("big.txt")));
    assert!(result.content.len() < 66_000);
    assert!(result
        .content
        .ends_with("[Only the first 65536 of 100000 bytes.]"));
    assert_eq!(seen.outcome, "read 100000 bytes");
    let (result, _) = run(&roots, &call("write_file", &game.join("big.txt")));
    assert_eq!(result.content, "Refused: there is no tool named write_file");
}

#[test]
fn no_existing_folder_is_no_roots() {
    let dir = tempfile::tempdir().unwrap();
    let failure = Roots::new([dir.path().join("none"), PathBuf::from("/")]).unwrap_err();
    assert_eq!(failure.code, "GameHasNoFolders");
}
