//! ADR 0015, owner decision 2026-12-08: the overlay layer of a sandboxed
//! release program. Inside bubblewrap the game's program and working folders
//! are overlays: the device is the read-only lower layer and every write
//! lands in one upper folder per game, `{saves}/.layer`, which Korri
//! snapshots and restores as the save location `layer` (kind `save`).
//! `launcher/sandbox.rs` mounts it.
//!
//! Each overlaid folder has its own upper folder inside the layer at its own
//! absolute path (`.layer/var/lib/korri/programs/ico`), and its own work
//! folder at the same path under `{saves}/.layer-work`. The work folders sit
//! on the upper folders' filesystem, as overlayfs needs, and are never synced.
//!
//! A deletion in an overlay leaves an entry that is not a regular file: a
//! whiteout (a character device 0/0) for a deleted file, and a folder with
//! the `user.overlay.opaque` attribute for a folder that was deleted and made
//! again (bubblewrap mounts unprivileged overlays with `userxattr`). The save
//! store holds regular files only, so capture writes these entries into one
//! more file of the location, [`MANIFEST`], and restore makes them again.
//! The manifest sits at the layer's root, where no overlay can write: every
//! upper folder is deeper, at an absolute path.
use super::{record::invalid, types::SaveKind, types::SaveLocation, SaveError};
use serde::{Deserialize, Serialize};
use std::{
    ffi::CString,
    os::unix::{ffi::OsStrExt, fs::FileTypeExt, fs::MetadataExt},
    path::{Component, Path, PathBuf},
};

/// The save location key of the layer. korrid refuses a plan that declares
/// it itself.
pub const KEY: &str = "layer";
/// The layer's folder inside the game's save folder.
pub const UPPER: &str = ".layer";
/// The overlays' work folders, beside the layer and never synced.
pub const WORK: &str = ".layer-work";
/// The file of the `layer` location that lists its deletions.
pub(super) const MANIFEST: &str = ".korri-layer.json";
const OPAQUE: &std::ffi::CStr = c"user.overlay.opaque";

/// The layer's save location in this save folder.
pub fn location(save_root: &Path) -> SaveLocation {
    SaveLocation {
        key: KEY.into(),
        kind: SaveKind::Save,
        path: save_root.join(UPPER).display().to_string(),
    }
}

/// The upper folder of the overlaid `folder`, an absolute path.
pub fn upper(save_root: &Path, folder: &Path) -> PathBuf {
    save_root
        .join(UPPER)
        .join(folder.strip_prefix("/").unwrap_or(folder))
}

/// The work folder of the overlaid `folder`.
pub fn work(save_root: &Path, folder: &Path) -> PathBuf {
    save_root
        .join(WORK)
        .join(folder.strip_prefix("/").unwrap_or(folder))
}

/// The deletions in one capture of the layer, as paths relative to it.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Deletions {
    /// Deleted files: whiteouts.
    whiteouts: Vec<String>,
    /// Folders that hide everything below them in the lower layer.
    opaque: Vec<String>,
}

fn relative(root: &Path, path: &Path) -> Result<String, SaveError> {
    path.strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .filter(|relative| !relative.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| invalid("layer entry escaped its location"))
}

/// A path relative to the layer with only normal parts: a manifest comes
/// from any device.
fn normal(path: &str) -> Result<&Path, SaveError> {
    let normal = !path.is_empty()
        && !path.contains('\0')
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if normal && path != MANIFEST {
        Ok(Path::new(path))
    } else {
        Err(invalid("layer manifest path"))
    }
}

fn c_path(path: &Path) -> Result<CString, SaveError> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| invalid("layer path"))
}

impl Deletions {
    /// Record `path` when it is a whiteout. False for any other entry.
    pub(super) fn whiteout(
        &mut self,
        root: &Path,
        path: &Path,
        metadata: &std::fs::Metadata,
    ) -> Result<bool, SaveError> {
        if !metadata.file_type().is_char_device() || metadata.rdev() != 0 {
            return Ok(false);
        }
        self.whiteouts.push(relative(root, path)?);
        Ok(true)
    }

    /// Record the folder `path` when overlayfs marked it opaque. Refuses a
    /// mark this store cannot restore.
    pub(super) fn folder(&mut self, root: &Path, path: &Path) -> Result<(), SaveError> {
        if path == root {
            return Ok(());
        }
        let mut value = [0u8; 8];
        let read = unsafe {
            libc::lgetxattr(
                c_path(path)?.as_ptr(),
                OPAQUE.as_ptr(),
                value.as_mut_ptr().cast(),
                value.len(),
            )
        };
        if read < 0 {
            let error = std::io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::ENODATA | libc::EOPNOTSUPP) => Ok(()),
                _ => Err(SaveError::Storage(error.to_string())),
            };
        }
        if &value[..read as usize] != b"y" {
            return Err(invalid("unsupported overlay mark in the layer"));
        }
        self.opaque.push(relative(root, path)?);
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.whiteouts.is_empty() && self.opaque.is_empty()
    }

    /// The manifest's bytes, the same for the same deletions.
    pub(super) fn to_bytes(&mut self) -> Vec<u8> {
        self.whiteouts.sort();
        self.opaque.sort();
        serde_json::to_vec(self).expect("deletions serialize")
    }

    pub(super) fn read(input: impl std::io::Read) -> Result<Self, SaveError> {
        let deletions: Self =
            serde_json::from_reader(input).map_err(|error| invalid(&error.to_string()))?;
        for path in deletions.whiteouts.iter().chain(&deletions.opaque) {
            normal(path)?;
        }
        Ok(deletions)
    }

    /// Make the deletions again in a restored layer at `stage`. `folder`
    /// makes a folder and its missing parents as restore makes them.
    pub(super) fn restore(
        &self,
        stage: &Path,
        folder: &dyn Fn(&Path) -> Result<(), SaveError>,
    ) -> Result<(), SaveError> {
        let storage = |error: std::io::Error| SaveError::Storage(error.to_string());
        for path in &self.opaque {
            let path = stage.join(normal(path)?);
            folder(&path)?;
            let set = unsafe {
                libc::lsetxattr(
                    c_path(&path)?.as_ptr(),
                    OPAQUE.as_ptr(),
                    c"y".as_ptr().cast(),
                    1,
                    0,
                )
            };
            if set != 0 {
                return Err(storage(std::io::Error::last_os_error()));
            }
        }
        for path in &self.whiteouts {
            let path = stage.join(normal(path)?);
            folder(path.parent().ok_or_else(|| invalid("layer path"))?)?;
            // Linux lets any user make a whiteout (5.8).
            if unsafe { libc::mknod(c_path(&path)?.as_ptr(), libc::S_IFCHR, 0) } != 0 {
                return Err(storage(std::io::Error::last_os_error()));
            }
        }
        Ok(())
    }
}

/// POSIX ACL entry tags (`<linux/posix_acl_xattr.h>`), in the order an ACL
/// lists them.
const USER_OBJ: u16 = 1;
const USER: u16 = 2;
const GROUP_OBJ: u16 = 4;
const GROUP: u16 = 8;
const MASK: u16 = 16;
const OTHER: u16 = 32;
const NO_ID: u32 = u32::MAX;

/// An ACL as `(tag, permissions, id)` entries, or `None` when there is none.
fn get_acl(
    path: &CString,
    name: &std::ffi::CStr,
) -> Result<Option<Vec<(u16, u16, u32)>>, SaveError> {
    let mut bytes = vec![0u8; 4 + 8 * 64];
    let read = unsafe {
        libc::lgetxattr(
            path.as_ptr(),
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
        )
    };
    if read < 0 {
        let error = std::io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ENODATA | libc::EOPNOTSUPP) => Ok(None),
            _ => Err(SaveError::Storage(error.to_string())),
        };
    }
    let bytes = &bytes[..read as usize];
    if bytes.len() < 4 || bytes[..4] != 2u32.to_le_bytes() || (bytes.len() - 4) % 8 != 0 {
        return Err(invalid("unsupported ACL in the layer"));
    }
    let entry = |e: &[u8]| {
        let id = u32::from_le_bytes([e[4], e[5], e[6], e[7]]);
        (
            u16::from_le_bytes([e[0], e[1]]),
            u16::from_le_bytes([e[2], e[3]]),
            id,
        )
    };
    Ok(Some(bytes[4..].chunks_exact(8).map(entry).collect()))
}

/// Let the save folder's named users read and change every entry of the
/// upper folder `upper` that this user owns, so korrid can capture and
/// restore it. overlayfs copies a file up with the device's mode and no
/// ACL, and a game makes its files with its own mode, so either can leave
/// korrid out (`~/.config` is 0700). The grant adds the named entries of the
/// upper folder's default ACL, which it has from the save folder, and opens
/// the ACL mask; the owner's, group's and others' entries stay. bubblewrap's
/// parent runs it as the game user once bubblewrap has ended. An entry
/// korrid restored is its own and readable already.
pub fn share(upper: &Path) -> Result<(), SaveError> {
    let Some(default) = get_acl(&c_path(upper)?, c"system.posix_acl_default")? else {
        return Ok(());
    };
    let named: Vec<_> = default
        .into_iter()
        .filter(|e| matches!(e.0, USER | GROUP))
        .collect();
    let me = unsafe { libc::geteuid() };
    let mut pending = vec![upper.to_owned()];
    while let Some(path) = pending.pop() {
        let metadata = std::fs::symlink_metadata(&path).map_err(storage)?;
        if metadata.is_dir() {
            grant(&path, &metadata, me, &named)?;
            for entry in std::fs::read_dir(&path).map_err(storage)? {
                pending.push(entry.map_err(storage)?.path());
            }
        } else if metadata.is_file() {
            grant(&path, &metadata, me, &named)?;
        }
    }
    Ok(())
}

/// Give the `named` entries their rights in the access ACL of `path`, when
/// `me` owns it. An entry that is there already keeps its rights and gains
/// the missing ones: a copy-up also copies the lower folder's ACL, and the
/// device's `{account}` folders name korrid with `--x` only. A directory's
/// default ACL stays as it is: share runs after every session, so a file
/// the game makes later gets its rights then.
fn grant(
    path: &Path,
    metadata: &std::fs::Metadata,
    me: u32,
    named: &[(u16, u16, u32)],
) -> Result<(), SaveError> {
    if metadata.uid() != me {
        return Ok(());
    }
    let full = if metadata.is_dir() { 7 } else { 6 };
    let c = c_path(path)?;
    let mode = metadata.mode() as u16;
    let mut acl = get_acl(&c, c"system.posix_acl_access")?.unwrap_or_else(|| {
        let bits = |shift: u16| (mode >> shift) & 7;
        vec![
            (USER_OBJ, bits(6), NO_ID),
            (GROUP_OBJ, bits(3), NO_ID),
            (OTHER, bits(0), NO_ID),
        ]
    });
    for &(tag, permissions, id) in named {
        match acl.iter_mut().find(|e| e.0 == tag && e.2 == id) {
            Some(entry) => entry.1 |= permissions & full,
            None => acl.push((tag, permissions & full, id)),
        }
    }
    let group = acl.iter().find(|e| e.0 == GROUP_OBJ).map_or(0, |e| e.1);
    let old_mask = acl.iter().position(|e| e.0 == MASK);
    let mask = old_mask.map_or(group, |at| acl.remove(at).1) | full;
    acl.push((MASK, mask, NO_ID));
    acl.sort_by_key(|e| (e.0, e.2));
    let mut bytes = 2u32.to_le_bytes().to_vec();
    for (tag, permissions, id) in acl {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(permissions.to_le_bytes());
        bytes.extend(id.to_le_bytes());
    }
    let name = c"system.posix_acl_access";
    let set = unsafe {
        libc::lsetxattr(
            c.as_ptr(),
            name.as_ptr(),
            bytes.as_ptr().cast(),
            bytes.len(),
            0,
        )
    };
    if set != 0 {
        return Err(storage(std::io::Error::last_os_error()));
    }
    Ok(())
}

fn storage(error: std::io::Error) -> SaveError {
    SaveError::Storage(error.to_string())
}

#[cfg(test)]
#[path = "layer_tests.rs"]
mod tests;
