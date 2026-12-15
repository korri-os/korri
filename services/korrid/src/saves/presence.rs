//! Whether a game's save folder holds any file, before korrid asks the
//! game's plan which save locations it declares (the baseline capture).
//!
//! A running game makes folders of its own in its save folder that korrid
//! cannot read and that hold no save: overlayfs makes each `work` folder
//! under `{saves}/.layer-work` with mode 000, and PulseAudio makes `pulse`
//! with mode 0700, which also sets the ACL mask to `---` and so removes
//! korrid's ACL entry. Neither is save content, so the probe skips
//! `.layer-work` and every folder below the save folder that korrid is not
//! allowed to read. Capture reads only the declared locations.
use super::{layer, SaveError};
use std::{io::ErrorKind, path::Path};

/// True when `save_root` holds a regular file korrid can see.
pub fn has_files(save_root: &Path) -> Result<bool, SaveError> {
    walk(save_root, true)
}

fn walk(path: &Path, root: bool) -> Result<bool, SaveError> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(value) => value,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(SaveError::Storage(error.to_string())),
    };
    if metadata.file_type().is_symlink() {
        return Err(SaveError::Invalid("symlink in save root".into()));
    }
    if metadata.is_file() {
        return Ok(true);
    }
    if !metadata.is_dir() {
        // Issue #698: sockets, FIFOs and whiteouts are not save content.
        return Ok(false);
    }
    let entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        // The save folder itself must be readable; a game's own private
        // folder inside it holds nothing korrid could capture.
        Err(error) if !root && error.kind() == ErrorKind::PermissionDenied => return Ok(false),
        Err(error) => return Err(SaveError::Storage(error.to_string())),
    };
    for entry in entries {
        let entry = entry.map_err(|e| SaveError::Storage(e.to_string()))?;
        if root && entry.file_name() == layer::WORK {
            continue;
        }
        if walk(&entry.path(), false)? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn lock(path: &Path) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
    }

    fn unlock(path: &Path) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    // Root reads every folder whatever its mode; the probe's refusals are
    // only observable as another user.
    fn as_root() -> bool {
        unsafe { libc::geteuid() == 0 }
    }

    #[test]
    fn a_missing_or_empty_save_folder_has_no_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_files(&dir.path().join("missing")).unwrap());
        assert!(!has_files(dir.path()).unwrap());
    }

    #[test]
    fn a_file_at_any_depth_counts() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sram/deep")).unwrap();
        std::fs::write(dir.path().join("sram/deep/smw.sav"), b"x").unwrap();
        assert!(has_files(dir.path()).unwrap());
    }

    #[test]
    fn overlay_work_folders_are_not_save_content() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join(".layer-work/home/korri/work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("stale"), b"x").unwrap();
        assert!(!has_files(dir.path()).unwrap());
    }

    #[test]
    fn unreadable_runtime_folders_are_skipped_beside_saves() {
        if as_root() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        // aka: overlayfs's mode-000 work folder (castlevania).
        let work = dir
            .path()
            .join(".layer-work/var/lib/korri/programs/game/work");
        std::fs::create_dir_all(&work).unwrap();
        lock(&work);
        // asama: PulseAudio's 0700 `pulse` with its cookie.
        let pulse = dir.path().join("pulse");
        std::fs::create_dir(&pulse).unwrap();
        std::fs::write(pulse.join("cookie"), b"x").unwrap();
        lock(&pulse);
        let empty = has_files(dir.path());
        std::fs::create_dir(dir.path().join("sram")).unwrap();
        std::fs::write(dir.path().join("sram/smw.sav"), b"x").unwrap();
        let saved = has_files(dir.path());
        unlock(&pulse);
        unlock(&work);
        assert!(!empty.unwrap());
        assert!(saved.unwrap());
    }

    #[test]
    fn an_unreadable_save_folder_is_still_an_error() {
        if as_root() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("game");
        std::fs::create_dir(&root).unwrap();
        lock(&root);
        let result = has_files(&root);
        unlock(&root);
        assert!(matches!(result, Err(SaveError::Storage(_))));
    }

    #[test]
    fn a_symlink_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/etc", dir.path().join("link")).unwrap();
        assert!(matches!(has_files(dir.path()), Err(SaveError::Invalid(_))));
    }
}
