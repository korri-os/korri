use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

const OTHER_UID: u32 = 4_000_123;
const OTHER_GID: u32 = 4_000_456;

fn me() -> RuntimeUser {
    RuntimeUser {
        uid: unsafe { libc::geteuid() },
        groups: vec![unsafe { libc::getegid() }],
    }
}

fn other() -> RuntimeUser {
    RuntimeUser {
        uid: OTHER_UID,
        groups: vec![OTHER_GID],
    }
}

fn file(mode: u32, acl: Option<Vec<AclEntry>>) -> FileAccess {
    FileAccess {
        owner: 1,
        group: 2,
        mode,
        acl,
    }
}

fn user(uid: u32, groups: &[u32]) -> RuntimeUser {
    RuntimeUser {
        uid,
        groups: groups.to_vec(),
    }
}

/// The mode bits decide for owner, group and others when a file has no
/// ACL; the owner class wins even when it grants less than the others.
#[test]
fn mode_bits_decide_without_an_acl() {
    assert!(file(0o100, None).permits(&user(1, &[]), EXECUTE));
    assert!(!file(0o011, None).permits(&user(1, &[2]), EXECUTE));
    assert!(file(0o010, None).permits(&user(9, &[2]), EXECUTE));
    assert!(!file(0o001, None).permits(&user(9, &[2]), EXECUTE));
    assert!(file(0o001, None).permits(&user(9, &[3]), EXECUTE));
    assert!(!file(0o110, None).permits(&user(9, &[3]), EXECUTE));
}

/// acl(5): a named user entry wins over groups and others, limited by the
/// mask; a matching group that lacks the bit refuses, even when others have
/// it.
#[test]
fn an_acl_decides_by_named_user_then_groups_then_others() {
    use AclEntry::*;
    let acl = |entries: &[AclEntry]| Some(entries.to_vec());
    // The default ACLs on /var/lib/korri that hid ICO's program from `korri`
    // (issue #684): the runtime user named with no permission.
    let denied = file(
        0o775,
        acl(&[UserObj(7), User(9, 0), GroupObj(7), Mask(7), Other(5)]),
    );
    assert!(!denied.permits(&user(9, &[2]), EXECUTE));
    assert!(denied.permits(&user(8, &[]), EXECUTE));
    let masked = file(
        0o740,
        acl(&[UserObj(7), User(9, 7), GroupObj(7), Mask(6), Other(0)]),
    );
    assert!(!masked.permits(&user(9, &[]), EXECUTE));
    let groups = file(
        0o770,
        acl(&[UserObj(7), GroupObj(6), Group(5, 1), Mask(7), Other(1)]),
    );
    assert!(groups.permits(&user(9, &[2, 5]), EXECUTE));
    assert!(!groups.permits(&user(9, &[2]), EXECUTE));
    assert!(groups.permits(&user(9, &[3]), EXECUTE));
}

#[test]
fn a_version_two_acl_parses_and_anything_else_refuses() {
    let mut bytes = 2u32.to_le_bytes().to_vec();
    for (tag, bits, id) in [(1u16, 7u16, u32::MAX), (2, 5, 42), (0x10, 7, u32::MAX)] {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(bits.to_le_bytes());
        bytes.extend(id.to_le_bytes());
    }
    assert_eq!(
        parse_acl(&bytes).unwrap(),
        [
            AclEntry::UserObj(7),
            AclEntry::User(42, 5),
            AclEntry::Mask(7)
        ]
    );
    assert!(parse_acl(&1u32.to_le_bytes()).is_err());
    assert!(parse_acl(&bytes[..bytes.len() - 1]).is_err());
}

fn program(folder: &Path, mode: u32) -> PathBuf {
    let path = folder.join("game");
    fs::write(&path, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    path
}

/// The real files: a missing program, a folder and a file without execute
/// refuse with the reason; an executable file passes.
#[test]
fn a_program_must_be_an_executable_file() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing");
    let error = check_executable(&missing, &me()).unwrap_err();
    assert!(
        error.starts_with(&format!("program {} is unavailable:", missing.display())),
        "{error}"
    );
    let error = check_executable(root.path(), &me()).unwrap_err();
    assert!(error.ends_with("is not an executable file"), "{error}");
    let plain = program(root.path(), 0o644);
    let error = check_executable(&plain, &me()).unwrap_err();
    assert!(error.ends_with("it may not execute the file"), "{error}");
    fs::set_permissions(&plain, fs::Permissions::from_mode(0o755)).unwrap();
    check_executable(&plain, &me()).unwrap();
}

/// A program korrid's user can run but the runtime user cannot reach is
/// refused, through a folder and through a symlink's target folder. The
/// runtime user here is another uid, so the folders above the test's must
/// let every user search them; where none do, the test has nothing to check.
#[test]
fn a_program_is_checked_as_the_runtime_user() {
    let Some(root) = shared_tempdir() else {
        eprintln!("no folder every user may search; skipping");
        return;
    };
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
    let folder = root.path().join("programs");
    fs::create_dir(&folder).unwrap();
    let game = program(&folder, 0o755);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    check_executable(&game, &other()).unwrap();

    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    check_executable(&game, &me()).unwrap();
    let error = check_executable(&game, &other()).unwrap_err();
    assert_eq!(
        error,
        format!(
            "the runtime user (uid {OTHER_UID}) cannot run program {}: it cannot open the folder {}",
            game.display(),
            folder.display()
        )
    );
    let link = root.path().join("link");
    std::os::unix::fs::symlink(&game, &link).unwrap();
    let error = check_executable(&link, &other()).unwrap_err();
    assert!(
        error.contains(&format!("it cannot open the folder {}", folder.display())),
        "{error}"
    );

    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&game, fs::Permissions::from_mode(0o744)).unwrap();
    let error = check_executable(&game, &other()).unwrap_err();
    assert!(error.ends_with("it may not execute the file"), "{error}");
}

/// A folder whose ancestors every user may search, so that a user other
/// than this process reaches it; `None` where there is none.
fn shared_tempdir() -> Option<tempfile::TempDir> {
    [std::env::temp_dir(), "/tmp".into(), "/dev/shm".into()]
        .into_iter()
        .filter(|base| base.is_dir())
        .find(|base| {
            folders(&base.join("x"))
                .iter()
                .all(|f| file_access(f).is_ok_and(|(_, a)| a.permits(&other(), EXECUTE)))
        })
        .and_then(|base| tempfile::tempdir_in(base).ok())
}

/// A named-user ACL entry that grants nothing hides the program from the
/// runtime user, as `/var/lib/korri`'s default ACLs did (issue #684). Where
/// the file system has no ACLs, the test has nothing to check.
#[test]
fn an_acl_that_names_the_runtime_user_refuses_it() {
    let Some(root) = shared_tempdir() else {
        eprintln!("no folder every user may search; skipping");
        return;
    };
    let folder = root.path().join("programs");
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    let game = program(&folder, 0o755);
    check_executable(&game, &other()).unwrap();
    let mut acl = 2u32.to_le_bytes().to_vec();
    for (tag, bits, id) in [
        (1u16, 7u16, u32::MAX),
        (2, 0, OTHER_UID),
        (4, 5, u32::MAX),
        (0x10, 7, u32::MAX),
        (0x20, 5, u32::MAX),
    ] {
        acl.extend(tag.to_le_bytes());
        acl.extend(bits.to_le_bytes());
        acl.extend(id.to_le_bytes());
    }
    let name = CString::new(folder.as_os_str().as_bytes()).unwrap();
    let set = unsafe {
        libc::setxattr(
            name.as_ptr(),
            c"system.posix_acl_access".as_ptr(),
            acl.as_ptr().cast(),
            acl.len(),
            0,
        )
    };
    if set != 0 {
        eprintln!(
            "no ACLs here: {}; skipping",
            std::io::Error::last_os_error()
        );
        return;
    }
    check_executable(&game, &me()).unwrap();
    check_executable(&game, &user(OTHER_UID + 1, &[OTHER_GID])).unwrap();
    let error = check_executable(&game, &other()).unwrap_err();
    assert!(error.contains("it cannot open the folder"), "{error}");
}
