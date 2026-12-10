//! Whether the runtime user can run a program (issue #684, point 2).
//!
//! korrid runs as its own unprivileged user, and a game runs as the runtime
//! user (`host::configured_runtime_identity`). korrid cannot switch users,
//! so it reads each file's owner, mode and POSIX access ACL and applies the
//! kernel's access check (acl(5), "Access check algorithm") for the runtime
//! user: search on every folder on the way to the program, and execute on
//! the program itself. A path korrid itself cannot read is refused with
//! korrid's own error.
use std::{
    ffi::CString,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

const EXECUTE: u16 = 1;

/// The user a program runs as: its uid and every group it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RuntimeUser {
    pub uid: u32,
    pub groups: Vec<u32>,
}

impl RuntimeUser {
    /// The configured runtime user with its primary and supplementary
    /// groups from the user database. A uid with no user entry holds only
    /// its configured primary group.
    pub(crate) fn configured() -> Self {
        let (uid, gid) = crate::host::configured_runtime_identity();
        Self {
            uid,
            groups: groups(uid, gid),
        }
    }
}

fn groups(uid: u32, gid: u32) -> Vec<u32> {
    let mut buffer = vec![0 as libc::c_char; 16 * 1024];
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found = std::ptr::null_mut();
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            &mut entry,
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() {
        return vec![gid];
    }
    let mut count: libc::c_int = 64;
    loop {
        let mut list = vec![0 as libc::gid_t; count as usize];
        let wanted = count;
        let result =
            unsafe { libc::getgrouplist(entry.pw_name, gid, list.as_mut_ptr(), &mut count) };
        if result >= 0 {
            list.truncate(count as usize);
            if !list.contains(&gid) {
                list.push(gid);
            }
            return list;
        }
        if count <= wanted {
            return vec![gid];
        }
    }
}

/// One entry of a POSIX access ACL (`system.posix_acl_access`, version 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AclEntry {
    UserObj(u16),
    User(u32, u16),
    GroupObj(u16),
    Group(u32, u16),
    Mask(u16),
    Other(u16),
}

/// The owner, group and mode of one file, and its access ACL if it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileAccess {
    pub owner: u32,
    pub group: u32,
    pub mode: u32,
    pub acl: Option<Vec<AclEntry>>,
}

impl FileAccess {
    /// Whether `user` has every permission bit in `want` (read 4, write 2,
    /// execute or search 1), by the kernel's ACL access check.
    pub(crate) fn permits(&self, user: &RuntimeUser, want: u16) -> bool {
        let has = |bits: u16| bits & want == want;
        let class = |shift: u32| ((self.mode >> shift) & 7) as u16;
        if user.uid == self.owner {
            return has(class(6));
        }
        let Some(acl) = &self.acl else {
            if user.groups.contains(&self.group) {
                return has(class(3));
            }
            return has(class(0));
        };
        let mask = acl
            .iter()
            .find_map(|entry| match entry {
                AclEntry::Mask(bits) => Some(*bits),
                _ => None,
            })
            .unwrap_or(7);
        if let Some(bits) = acl.iter().find_map(|entry| match entry {
            AclEntry::User(id, bits) if *id == user.uid => Some(*bits),
            _ => None,
        }) {
            return has(bits & mask);
        }
        let mut matched = false;
        for entry in acl {
            let bits = match entry {
                AclEntry::GroupObj(bits) if user.groups.contains(&self.group) => *bits,
                AclEntry::Group(id, bits) if user.groups.contains(id) => *bits,
                _ => continue,
            };
            matched = true;
            if has(bits & mask) {
                return true;
            }
        }
        if matched {
            return false;
        }
        acl.iter()
            .any(|entry| matches!(entry, AclEntry::Other(bits) if has(*bits)))
    }
}

/// Parse a `system.posix_acl_access` value.
pub(crate) fn parse_acl(bytes: &[u8]) -> Result<Vec<AclEntry>, String> {
    let entries = bytes
        .strip_prefix(&2u32.to_le_bytes())
        .filter(|rest| rest.len() % 8 == 0)
        .ok_or("the access ACL is not a version 2 ACL")?;
    entries
        .chunks_exact(8)
        .map(|entry| {
            let tag = u16::from_le_bytes([entry[0], entry[1]]);
            let bits = u16::from_le_bytes([entry[2], entry[3]]) & 7;
            let id = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
            Ok(match tag {
                0x01 => AclEntry::UserObj(bits),
                0x02 => AclEntry::User(id, bits),
                0x04 => AclEntry::GroupObj(bits),
                0x08 => AclEntry::Group(id, bits),
                0x10 => AclEntry::Mask(bits),
                0x20 => AclEntry::Other(bits),
                _ => return Err(format!("the access ACL has an unknown tag {tag:#x}")),
            })
        })
        .collect()
}

/// The access facts of `path`, following symlinks.
fn file_access(path: &Path) -> Result<(std::fs::Metadata, FileAccess), std::io::Error> {
    let metadata = std::fs::metadata(path)?;
    let name = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let mut bytes = vec![0u8; 4096];
    let length = unsafe {
        libc::getxattr(
            name.as_ptr(),
            c"system.posix_acl_access".as_ptr(),
            bytes.as_mut_ptr().cast(),
            bytes.len(),
        )
    };
    let acl = if length < 0 {
        let error = std::io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::ENODATA) | Some(libc::EOPNOTSUPP) => None,
            _ => return Err(error),
        }
    } else {
        bytes.truncate(length as usize);
        Some(parse_acl(&bytes).map_err(std::io::Error::other)?)
    };
    let access = FileAccess {
        owner: metadata.uid(),
        group: metadata.gid(),
        mode: metadata.mode(),
        acl,
    };
    Ok((metadata, access))
}

/// The folders a lookup of `path` searches: every ancestor, root first.
fn folders(path: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = path.ancestors().skip(1).map(Path::to_path_buf).collect();
    folders.reverse();
    folders
}

/// Refuses, with the reason, unless `user` can run the regular file at the
/// absolute `program`: search on every folder on the way, as written and
/// after symlinks, and execute on the file.
pub(crate) fn check_executable(program: &Path, user: &RuntimeUser) -> Result<(), String> {
    let shown = program.display();
    let unavailable = |cause: std::io::Error| format!("program {shown} is unavailable: {cause}");
    let real = std::fs::canonicalize(program).map_err(unavailable)?;
    let mut searched = folders(program);
    searched.extend(folders(&real));
    for folder in searched {
        let (_, access) = file_access(&folder).map_err(unavailable)?;
        if !access.permits(user, EXECUTE) {
            return Err(format!(
                "the runtime user (uid {}) cannot run program {shown}: it cannot open the folder {}",
                user.uid,
                folder.display()
            ));
        }
    }
    let (metadata, access) = file_access(&real).map_err(unavailable)?;
    if !metadata.is_file() {
        return Err(format!("program {shown} is not an executable file"));
    }
    if !access.permits(user, EXECUTE) {
        return Err(format!(
            "the runtime user (uid {}) cannot run program {shown}: it may not execute the file",
            user.uid
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "program_access_tests.rs"]
mod tests;
