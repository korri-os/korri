//! Issue #719: a game can make a folder with mode 0700 (or a file with mode
//! 0600) in its save location. korrid reads a save location through its
//! named ACL entry, and on a file with an ACL the mode's group bits are the
//! ACL mask, so such a folder hides its files from the capture. The runtime
//! user owns what the game made. `korrid save-access`, run as the runtime
//! user before each capture, gives the group bits back: the capture reads
//! the folder and the snapshot keeps it. A restore makes its folders with
//! korrid's own modes, so the game's private mode is not save content.
use super::SaveError;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

/// The `korrid` subcommand that runs this as the runtime user.
pub const STEP: &str = "save-access";

/// Give group read and write back (and search, on a folder) to every folder
/// and regular file under each of `paths` that this process's user owns.
/// Symlinks and special files stay as they are, and a missing path is
/// skipped. Returns how many entries changed.
pub fn open_to_daemon(paths: &[&Path]) -> Result<usize, SaveError> {
    let uid = unsafe { libc::geteuid() };
    let mut changed = 0;
    for path in paths {
        open(path, uid, &mut changed, true)?;
    }
    Ok(changed)
}

fn open(path: &Path, uid: u32, changed: &mut usize, top: bool) -> Result<(), SaveError> {
    let io = |error: std::io::Error| SaveError::Storage(format!("{}: {error}", path.display()));
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if top && error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io(error)),
    };
    let wanted = if metadata.is_dir() {
        0o070
    } else if metadata.is_file() {
        0o060
    } else {
        return Ok(());
    };
    let mode = metadata.permissions().mode() & 0o7777;
    if metadata.uid() == uid && mode & wanted != wanted {
        fs::set_permissions(path, fs::Permissions::from_mode(mode | wanted)).map_err(io)?;
        *changed += 1;
    }
    if metadata.is_dir() {
        for entry in fs::read_dir(path).map_err(io)? {
            open(&entry.map_err(io)?.path(), uid, changed, false)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, DirBuilderExt};

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    /// DKC Returns HD and Tropical Freeze make `profile/savestates` with mode
    /// 0700 in every session; a file inside may be 0600. Both get their group
    /// bits back and keep their other bits; a symlink's target is untouched.
    #[test]
    fn private_folders_and_files_get_their_group_access_back() {
        let root = tempfile::tempdir().unwrap();
        let save = root.path().join("save");
        let states = save.join("profile/savestates");
        fs::create_dir_all(save.join("profile")).unwrap();
        fs::DirBuilder::new().mode(0o700).create(&states).unwrap();
        fs::write(states.join("state.bin"), b"state").unwrap();
        fs::set_permissions(states.join("state.bin"), fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(save.join("open.dat"), b"open").unwrap();
        fs::set_permissions(save.join("open.dat"), fs::Permissions::from_mode(0o664)).unwrap();
        let outside = root.path().join("outside");
        fs::write(&outside, b"x").unwrap();
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&outside, save.join("link")).unwrap();

        let missing = root.path().join("missing");
        let changed = open_to_daemon(&[&save, &missing]).unwrap();

        assert_eq!(mode(&states), 0o770);
        assert_eq!(mode(&states.join("state.bin")), 0o660);
        assert_eq!(mode(&save.join("open.dat")), 0o664);
        assert_eq!(mode(&outside), 0o600);
        assert!(changed >= 2, "{changed}");
        assert_eq!(open_to_daemon(&[&save]).unwrap(), 0);
    }
}
