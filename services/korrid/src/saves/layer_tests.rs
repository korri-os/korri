//! The layer's deletions survive a snapshot and a restore, byte for byte.
use super::*;
use crate::saves::{
    record::snapshot_id,
    store::NativeSaveStore,
    types::{SnapshotLocation, SnapshotRecord},
    SaveRepository,
};
use std::{collections::BTreeMap, os::unix::fs::FileTypeExt};

const PERSON: &str = "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9";

struct Store {
    _root: tempfile::TempDir,
    store: NativeSaveStore,
    saves: PathBuf,
}

fn store() -> Store {
    let root = tempfile::tempdir().unwrap();
    let saves = crate::saves::account_root(root.path(), PERSON)
        .unwrap()
        .join("saves/game");
    std::fs::create_dir_all(&saves).unwrap();
    let private = root.path().join("private");
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&private)
        .unwrap();
    Store {
        store: NativeSaveStore::new(&private),
        saves,
        _root: root,
    }
}

fn template() -> SnapshotRecord {
    SnapshotRecord {
        parents: vec![],
        game_id: "game".into(),
        release_id: None,
        runner_id: "@korri:native/program".into(),
        device: "22".repeat(32),
        ended_at: "2026-12-08T00:00:00.000Z".into(),
        duration_seconds: 60,
        interrupted: false,
        locations: vec![],
    }
}

/// Every entry under `root`: a file's bytes, a whiteout, or an opaque folder.
fn tree(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, path: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            if metadata.is_dir() {
                let mut found = Deletions::default();
                found.folder(root, &path).unwrap();
                let opaque = if found.is_empty() { "dir" } else { "opaque" };
                out.insert(name, opaque.into());
                walk(root, &path, out);
            } else if metadata.file_type().is_char_device() {
                assert_eq!(metadata.rdev(), 0);
                out.insert(name, "whiteout".into());
            } else {
                out.insert(
                    name,
                    String::from_utf8(std::fs::read(&path).unwrap()).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn mknod_whiteout(path: &Path) {
    assert_eq!(
        unsafe { libc::mknod(c_path(path).unwrap().as_ptr(), libc::S_IFCHR, 0) },
        0
    );
}

fn set_opaque(path: &Path) {
    let set = unsafe {
        libc::lsetxattr(
            c_path(path).unwrap().as_ptr(),
            OPAQUE.as_ptr(),
            c"y".as_ptr().cast(),
            1,
            0,
        )
    };
    assert_eq!(set, 0, "{}", std::io::Error::last_os_error());
}

#[test]
fn whiteouts_and_opaque_folders_survive_a_snapshot_and_a_restore() {
    let s = store();
    let location = location(&s.saves);
    let program = upper(&s.saves, Path::new("/var/lib/korri/programs/game"));
    std::fs::create_dir_all(program.join("assets/sub")).unwrap();
    std::fs::write(program.join("ico.o2r"), b"big").unwrap();
    std::fs::write(program.join("assets/sub/new"), b"after").unwrap();
    mknod_whiteout(&program.join("deleted"));
    mknod_whiteout(&program.join("assets/sub/gone"));
    set_opaque(&program.join("assets"));
    let before = tree(&s.saves.join(UPPER));
    let record = s
        .store
        .capture(PERSON, std::slice::from_ref(&location), template())
        .unwrap();
    let [SnapshotLocation { key, files, .. }] = record.locations.as_slice() else {
        panic!("one location");
    };
    assert_eq!(key, KEY);
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            MANIFEST,
            "var/lib/korri/programs/game/assets/sub/new",
            "var/lib/korri/programs/game/ico.o2r",
        ]
    );
    let id = s.store.put_record(PERSON, &record).unwrap();
    std::fs::remove_dir_all(s.saves.join(UPPER)).unwrap();
    s.store
        .materialize(
            PERSON,
            "game",
            &id,
            s.saves.to_str().unwrap(),
            std::slice::from_ref(&location),
        )
        .unwrap();
    assert_eq!(tree(&s.saves.join(UPPER)), before);
    // The same layer captures to the same snapshot, its objects stored once.
    let again = s
        .store
        .capture(PERSON, std::slice::from_ref(&location), template())
        .unwrap();
    assert_eq!(snapshot_id(&again).unwrap(), snapshot_id(&record).unwrap());
}

/// Issue #698, AYN Thor 2026-12-10: Metroid Dread left its companion socket
/// beside its program, so it landed in the layer and `korri end` failed with
/// "special file in save location". The layer's capture skips sockets,
/// FIFOs and device nodes that are not whiteouts; no snapshot names them,
/// and files and deletions capture and restore as before.
#[test]
fn the_layer_skips_sockets_fifos_and_device_nodes() {
    let s = store();
    let location = location(&s.saves);
    let program = upper(&s.saves, Path::new("/var/lib/korri/programs/game"));
    std::fs::create_dir_all(program.join("companion")).unwrap();
    std::fs::write(program.join("companion/state"), b"kept").unwrap();
    mknod_whiteout(&program.join("deleted"));
    // A socket path is short (SUN_LEN): bind near the store's root, then
    // move the socket into the layer.
    let short = tempfile::tempdir_in(s._root.path()).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(short.path().join("s")).unwrap();
    std::fs::rename(
        short.path().join("s"),
        program.join("companion/010093801237C000.sock"),
    )
    .unwrap();
    let fifo = c_path(&program.join("companion/pipe")).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let record = s
        .store
        .capture(PERSON, std::slice::from_ref(&location), template())
        .unwrap();
    let [SnapshotLocation { files, .. }] = record.locations.as_slice() else {
        panic!("one location");
    };
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        paths,
        [MANIFEST, "var/lib/korri/programs/game/companion/state"]
    );
    let id = s.store.put_record(PERSON, &record).unwrap();
    s.store
        .materialize(
            PERSON,
            "game",
            &id,
            s.saves.to_str().unwrap(),
            std::slice::from_ref(&location),
        )
        .unwrap();
    let restored = tree(&s.saves.join(UPPER));
    let prefix = "var/lib/korri/programs/game";
    assert_eq!(restored[&format!("{prefix}/companion/state")], "kept");
    assert_eq!(restored[&format!("{prefix}/deleted")], "whiteout");
    assert!(!restored.contains_key(&format!("{prefix}/companion/pipe")));
    assert!(!restored.contains_key(&format!("{prefix}/companion/010093801237C000.sock")));
}

#[test]
fn only_the_layer_may_hold_a_whiteout() {
    let s = store();
    let folder = s.saves.join("save");
    std::fs::create_dir_all(&folder).unwrap();
    mknod_whiteout(&folder.join("deleted"));
    let save = SaveLocation {
        key: "save".into(),
        kind: SaveKind::Save,
        path: folder.display().to_string(),
    };
    assert!(s
        .store
        .capture(PERSON, &[save], template())
        .unwrap_err()
        .to_string()
        .contains("special file"));
}

#[test]
fn a_manifest_names_only_paths_inside_the_layer() {
    for path in ["../out", "/etc/passwd", "", "a/../../b", MANIFEST] {
        let manifest = serde_json::json!({"whiteouts": [path], "opaque": []}).to_string();
        assert!(Deletions::read(manifest.as_bytes()).is_err(), "{path}");
    }
    let manifest = r#"{"whiteouts":["var/a"],"opaque":["var"]}"#;
    assert!(Deletions::read(manifest.as_bytes()).is_ok());
    let unknown = r#"{"whiteouts":[],"opaque":[],"more":[]}"#;
    assert!(Deletions::read(unknown.as_bytes()).is_err());
}

fn acl_bytes(entries: &[(u16, u16, u32)]) -> Vec<u8> {
    let mut bytes = 2u32.to_le_bytes().to_vec();
    for (tag, permissions, id) in entries {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(permissions.to_le_bytes());
        bytes.extend(id.to_le_bytes());
    }
    bytes
}

/// ADR 0015, 2026-12-09: a copy-up keeps the device's mode and no ACL
/// (`~/.config` is 0700), so the game user opens the layer to the save
/// folder's named users before korrid captures it. The owner's, group's and
/// others' bits stay; deletions and links are left alone.
#[test]
fn the_game_user_opens_its_layer_to_the_save_folders_named_users() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let upper = root.path().join("home/korri");
    std::fs::create_dir_all(upper.join(".config/game")).unwrap();
    std::fs::write(upper.join(".config/game/state"), b"s").unwrap();
    std::fs::write(upper.join("run.sh"), b"#!/bin/sh").unwrap();
    std::os::unix::fs::symlink("run.sh", upper.join("link")).unwrap();
    let korrid = 4242;
    let default = acl_bytes(&[
        (USER_OBJ, 7, NO_ID),
        (USER, 7, korrid),
        (GROUP_OBJ, 0, NO_ID),
        (MASK, 7, NO_ID),
        (OTHER, 0, NO_ID),
    ]);
    let path = c_path(&upper).unwrap();
    let name = c"system.posix_acl_default";
    let set = unsafe {
        libc::lsetxattr(
            path.as_ptr(),
            name.as_ptr(),
            default.as_ptr().cast(),
            default.len(),
            0,
        )
    };
    if set != 0 {
        eprintln!(
            "skipped: no POSIX ACLs here: {}",
            std::io::Error::last_os_error()
        );
        return;
    }
    let mode = |path: &str, mode: u32| {
        std::fs::set_permissions(upper.join(path), std::fs::Permissions::from_mode(mode)).unwrap()
    };
    mode(".config/game/state", 0o600);
    mode(".config/game", 0o700);
    mode(".config", 0o700);
    mode("run.sh", 0o750);
    unsafe {
        libc::mknod(
            c_path(&upper.join("gone")).unwrap().as_ptr(),
            libc::S_IFCHR,
            0,
        )
    };
    share(&upper).unwrap();
    let access = |path: &str| {
        get_acl(
            &c_path(&upper.join(path)).unwrap(),
            c"system.posix_acl_access",
        )
        .unwrap()
        .unwrap()
    };
    assert_eq!(
        access(".config"),
        [
            (USER_OBJ, 7, NO_ID),
            (USER, 7, korrid),
            (GROUP_OBJ, 0, NO_ID),
            (MASK, 7, NO_ID),
            (OTHER, 0, NO_ID)
        ]
    );
    assert_eq!(
        access(".config/game/state"),
        [
            (USER_OBJ, 6, NO_ID),
            (USER, 6, korrid),
            (GROUP_OBJ, 0, NO_ID),
            (MASK, 6, NO_ID),
            (OTHER, 0, NO_ID)
        ]
    );
    // The group keeps its execute bit: the mask holds it.
    assert!(access("run.sh").contains(&(MASK, 7, NO_ID)));
    assert!(access("run.sh").contains(&(GROUP_OBJ, 5, NO_ID)));
    // Sharing again changes nothing.
    share(&upper).unwrap();
    assert_eq!(access(".config/game").len(), 5);
}

/// Set the ACL `name` of `path`. False where the filesystem has no ACLs.
fn set_acl(path: &Path, name: &std::ffi::CStr, entries: &[(u16, u16, u32)]) -> bool {
    let bytes = acl_bytes(entries);
    let path = c_path(path).unwrap();
    let set = unsafe {
        libc::lsetxattr(
            path.as_ptr(),
            name.as_ptr(),
            bytes.as_ptr().cast(),
            bytes.len(),
            0,
        )
    };
    set == 0
}

/// 2026-12-09, AYN Thor: a copy-up also copies the lower folder's ACL, and
/// the device's `{account}/cubic-heroes/data` names korrid with `--x`. The
/// grant gives a named entry that is there already the rights it lacks, so
/// korrid can read the folder and `korri end` captures it. An entry with
/// full rights, and the owner's, group's and others' entries, stay; a
/// directory's default ACL stays as the copy-up left it.
#[test]
fn the_grant_completes_a_named_entry_the_copy_up_brought_with_fewer_rights() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let upper = root.path().join("users/a/cubic-heroes");
    std::fs::create_dir_all(upper.join("data/cache")).unwrap();
    std::fs::write(upper.join("data/game.log"), b"l").unwrap();
    std::fs::write(upper.join("data/cache/full.bin"), b"f").unwrap();
    std::fs::write(upper.join("data/cache/none.bin"), b"n").unwrap();
    let (korrid, korri) = (4242, 4343);
    let named_default = [
        (USER_OBJ, 7, NO_ID),
        (USER, 7, korrid),
        (USER, 7, korri),
        (GROUP_OBJ, 0, NO_ID),
        (MASK, 7, NO_ID),
        (OTHER, 0, NO_ID),
    ];
    if !set_acl(&upper, c"system.posix_acl_default", &named_default) {
        eprintln!(
            "skipped: no POSIX ACLs here: {}",
            std::io::Error::last_os_error()
        );
        return;
    }
    // The lower folder's ACL, as the Thor's `data` has it.
    let lower_access = [
        (USER_OBJ, 7, NO_ID),
        (USER, 1, korrid),
        (USER, 7, korri),
        (GROUP_OBJ, 7, NO_ID),
        (MASK, 7, NO_ID),
        (OTHER, 0, NO_ID),
    ];
    let lower_default = [
        (USER_OBJ, 7, NO_ID),
        (USER, 7, korri),
        (GROUP_OBJ, 7, NO_ID),
        (MASK, 7, NO_ID),
        (OTHER, 0, NO_ID),
    ];
    let data = upper.join("data");
    assert!(set_acl(&data, c"system.posix_acl_access", &lower_access));
    assert!(set_acl(&data, c"system.posix_acl_default", &lower_default));
    // A file whose entry has read only, and a mask that holds back write.
    let log = upper.join("data/game.log");
    let log_access = [
        (USER_OBJ, 6, NO_ID),
        (USER, 4, korrid),
        (GROUP_OBJ, 4, NO_ID),
        (MASK, 4, NO_ID),
        (OTHER, 0, NO_ID),
    ];
    assert!(set_acl(&log, c"system.posix_acl_access", &log_access));
    let full = upper.join("data/cache/full.bin");
    let full_access = [
        (USER_OBJ, 6, NO_ID),
        (USER, 6, korrid),
        (USER, 6, korri),
        (GROUP_OBJ, 0, NO_ID),
        (MASK, 6, NO_ID),
        (OTHER, 0, NO_ID),
    ];
    assert!(set_acl(&full, c"system.posix_acl_access", &full_access));
    let none = upper.join("data/cache/none.bin");
    std::fs::set_permissions(&none, std::fs::Permissions::from_mode(0o600)).unwrap();
    share(&upper).unwrap();
    let acl = |path: &Path, name: &std::ffi::CStr| get_acl(&c_path(path).unwrap(), name).unwrap();
    let access = |path: &Path| acl(path, c"system.posix_acl_access").unwrap();
    // The directory's `--x` entry gains read and write; the rest stays.
    assert_eq!(
        access(&data),
        [
            (USER_OBJ, 7, NO_ID),
            (USER, 7, korrid),
            (USER, 7, korri),
            (GROUP_OBJ, 7, NO_ID),
            (MASK, 7, NO_ID),
            (OTHER, 0, NO_ID)
        ]
    );
    assert_eq!(
        acl(&data, c"system.posix_acl_default").unwrap(),
        lower_default
    );
    // The file's `r--` entry gains write, and the mask lets it through.
    assert_eq!(
        access(&log),
        [
            (USER_OBJ, 6, NO_ID),
            (USER, 6, korrid),
            (USER, 6, korri),
            (GROUP_OBJ, 4, NO_ID),
            (MASK, 6, NO_ID),
            (OTHER, 0, NO_ID)
        ]
    );
    // An entry with full rights is left as it was.
    assert_eq!(access(&full), full_access);
    // A file with no named entry gets them.
    assert_eq!(
        access(&none),
        [
            (USER_OBJ, 6, NO_ID),
            (USER, 6, korrid),
            (USER, 6, korri),
            (GROUP_OBJ, 0, NO_ID),
            (MASK, 6, NO_ID),
            (OTHER, 0, NO_ID)
        ]
    );
}
