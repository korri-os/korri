//! ADR 0014 and ADR 0015: the folders a runner declares for korrid to bind
//! into its launch's bubblewrap mount view.
//!
//! The declaration comes from the seven mounts that two plugins build by
//! hand in their own bubblewrap (korri-plugins-private, 2026-12-05):
//!
//! | Mount | Plugin | Here |
//! |---|---|---|
//! | the game folder at `$namespace/game` | `metroid-dread/package.nix` | none: in place |
//! | the save location over `$namespace/game/Metroid Dread_data/save` | `metroid-dread/package.nix` | [`SaveBind`] |
//! | the game folder at `$MKW_GAME_DIR` | `mkw-recomp/package.nix` | none: in place |
//! | `XDG_DATA_HOME` (saveRoot) | `mkw-recomp/package.nix` | none: in place |
//! | `XDG_CACHE_HOME` | `mkw-recomp/package.nix` | none: in place |
//! | `MKW_PROFILE_DIR` (its save location) | `mkw-recomp/package.nix` | none: in place |
//! | `${pkgs.glibc}/lib` read-only at `/lib64` | `mkw-recomp/package.nix` | [`RuntimeBind`] |
//!
//! Five of them bind a folder onto itself under a new name, only because the
//! plugin's own bubblewrap makes the root read-only (`--ro-bind / /`) and
//! needs fresh mount points. korrid's mount view is the host as it is,
//! writable where it is writable, so the plugin names those folders in place
//! (`env`, `args`, `cwd`). Two need a bind in any view: Metroid Dread's
//! runtime reads its saves only beside argv[0], and MKW's AppImage runtime
//! asks for the ELF loader at `/lib64`.
//!
//! The shapes copy `saveLocations` (`SaveLocation`: a stable `key` and a
//! folder `path`, `saves/types.rs`) and the absolute folder paths of
//! `directories` (`PluginLaunchOutput`). A save bind names its folder by the
//! save location's key, so it is always a whole folder inside saveRoot, as
//! ADR 0014 requires, and korrid snapshots the same folder it binds.
use crate::saves::types::SaveLocation;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use typeshare::typeshare;

/// A save location bound over the folder where the program reads and
/// writes its saves.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SaveBind {
    /// The key of one of this plan's `saveLocations`.
    pub key: String,
    /// Where the program expects this save location, as the program sees it.
    pub path: String,
}

/// A folder of the Nix store, bound read-only where the program expects it.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RuntimeBind {
    /// A path inside `/nix/store`.
    pub source: String,
    /// Where the program sees it.
    pub path: String,
}

const STORE: &str = "/nix/store";
/// No bind target may sit under these: korrid's helpers run from the store
/// inside the namespace, and the namespace depends on the kernel's views.
const RESERVED: [&str; 4] = [STORE, "/proc", "/dev", "/sys"];

/// A path whose existing part has its symlinks resolved, as
/// `validate_save_locations` resolves save paths: launch declarations come
/// before mkdir, so the rest may not exist yet.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    let mut result = PathBuf::new();
    for component in path.components() {
        result.push(component.as_os_str());
        match std::fs::symlink_metadata(&result) {
            Ok(_) => result = result.canonicalize().map_err(|e| e.to_string())?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(result)
}

/// An absolute path other than `/`, without NUL and without an empty, `.`
/// or `..` segment: bubblewrap gets it as written.
fn normal(path: &str, what: &str) -> Result<(), String> {
    let normal = !path.contains('\0')
        && path.strip_prefix('/').is_some_and(|rest| {
            rest.split('/')
                .all(|s| !s.is_empty() && s != "." && s != "..")
        });
    if normal {
        Ok(())
    } else {
        Err(format!(
            "{what} must be an absolute path other than /, without . or .."
        ))
    }
}

/// Check a plan's binds against its save locations, after
/// `validate_save_locations` accepted those.
pub fn validate(
    save_root: &str,
    save_locations: &[SaveLocation],
    save_binds: &[SaveBind],
    runtime_binds: &[RuntimeBind],
) -> Result<(), String> {
    if save_binds.is_empty() && runtime_binds.is_empty() {
        return Ok(());
    }
    let root = resolve(Path::new(save_root))?;
    let mut targets: Vec<std::path::PathBuf> = Vec::new();
    let mut target = |path: &str, what: &str| -> Result<(), String> {
        normal(path, what)?;
        let resolved = resolve(Path::new(path))?;
        // A bind over saveRoot, or over a folder that holds it, would hide
        // the person's saves from the program or replace them.
        if resolved.starts_with(&root) || root.starts_with(&resolved) {
            return Err(format!("{what} must be outside saveRoot"));
        }
        // A bind there would hide korrid's own helpers in the store, or the
        // kernel's views the namespace depends on.
        if RESERVED
            .iter()
            .any(|reserved| resolved.starts_with(reserved))
        {
            return Err(format!(
                "{what} must not be under /nix/store, /proc, /dev or /sys"
            ));
        }
        if resolved.exists() && !resolved.is_dir() {
            return Err(format!("{what} must be a whole folder"));
        }
        // bubblewrap would create a mount point for the inner bind inside the
        // outer bind's source on the host, or hide the outer one.
        if targets
            .iter()
            .any(|other| other.starts_with(&resolved) || resolved.starts_with(other))
        {
            return Err("two binds must not share or nest their paths".into());
        }
        targets.push(resolved);
        Ok(())
    };
    let mut keys = std::collections::BTreeSet::new();
    for bind in save_binds {
        if !save_locations
            .iter()
            .any(|location| location.key == bind.key)
        {
            return Err(format!(
                "save bind {:?} must name one of the plan's saveLocations",
                bind.key
            ));
        }
        if !keys.insert(&bind.key) {
            return Err("each save location is bound at most once".into());
        }
        target(&bind.path, "a save bind's path")?;
    }
    for bind in runtime_binds {
        normal(&bind.source, "a runtime bind's source")?;
        let source = resolve(Path::new(&bind.source))?;
        if !source.starts_with(STORE) || source == Path::new(STORE) || !source.exists() {
            return Err(
                "a runtime bind's source must be an existing path inside /nix/store".into(),
            );
        }
        target(&bind.path, "a runtime bind's path")?;
    }
    Ok(())
}

/// The `bubblewrap-exec` arguments for a validated plan's binds:
/// `--save-root ROOT`, then `--bind PATH TARGET` for each save bind (PATH
/// inside ROOT) and `--ro-bind PATH TARGET` for each runtime bind (PATH
/// inside `/nix/store`). An empty list for a plan without binds.
///
/// korrid makes these binds itself inside the namespace, not bubblewrap:
/// bubblewrap 0.12 opens every folder above a bind's target for reading
/// (`ensure_newroot_parents_at`), and the game user may only pass through
/// the folders above the account root (`/var/lib/korri` is `--x` for it,
/// issue #660). The strings here are not trusted: `bubblewrap-exec` opens
/// every folder once, from its anchor, checks those open folders, and binds
/// from them (`bind_all`).
pub fn arguments(
    save_root: &str,
    save_locations: &[SaveLocation],
    save_binds: &[SaveBind],
    runtime_binds: &[RuntimeBind],
) -> Vec<String> {
    if save_binds.is_empty() && runtime_binds.is_empty() {
        return Vec::new();
    }
    let mut arguments = vec![SAVE_ROOT.to_owned(), save_root.to_owned()];
    for bind in save_binds {
        let location = save_locations
            .iter()
            .find(|location| location.key == bind.key)
            .expect("validated save bind names a save location");
        arguments.extend([WRITABLE.into(), location.path.clone(), bind.path.clone()]);
    }
    for bind in runtime_binds {
        arguments.extend([READ_ONLY.into(), bind.source.clone(), bind.path.clone()]);
    }
    arguments
}

/// `bubblewrap-exec`'s flags: the anchor of save binds, a writable save
/// bind and a read-only runtime bind.
pub(crate) const SAVE_ROOT: &str = "--save-root";
pub(crate) const WRITABLE: &str = "--bind";
pub(crate) const READ_ONLY: &str = "--ro-bind";

// The new mount API (linux/mount.h). The syscall numbers are the same on
// every architecture Korri builds for.
const SYS_OPEN_TREE: libc::c_long = 428;
const SYS_MOVE_MOUNT: libc::c_long = 429;
const SYS_MOUNT_SETATTR: libc::c_long = 442;
const OPEN_TREE_CLONE: libc::c_uint = 1;
const AT_RECURSIVE: libc::c_uint = 0x8000;
const MOVE_MOUNT_F_EMPTY_PATH: libc::c_uint = 0x4;
const MOVE_MOUNT_T_EMPTY_PATH: libc::c_uint = 0x40;
const MOUNT_ATTR_RDONLY: u64 = 0x1;
const MOUNT_ATTR_NODEV: u64 = 0x4;

#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// A folder's device and inode.
type Id = (u64, u64);

fn owned(fd: libc::c_long) -> std::io::Result<OwnedFd> {
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) })
}

fn id_of(fd: &OwnedFd) -> std::io::Result<Id> {
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((stat.st_dev as u64, stat.st_ino as u64))
}

/// What `name` in `parent` is now, without following a symlink.
fn id_at(parent: &OwnedFd, name: &std::ffi::CStr) -> std::io::Result<(Id, bool)> {
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            &mut stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok((
        (stat.st_dev as u64, stat.st_ino as u64),
        stat.st_mode & libc::S_IFMT == libc::S_IFLNK,
    ))
}

/// One folder directly inside `parent`, never through a symlink. A single
/// name with `O_NOFOLLOW` and plain `openat`, deliberately not `openat2`:
/// the game unit's RestrictSUIDSGID= seccomp filter answers `openat2` with
/// ENOSYS (measured on aka, #660).
fn open_child(parent: &OwnedFd, name: &std::ffi::CStr) -> std::io::Result<OwnedFd> {
    if matches!(name.to_bytes(), b"" | b"." | b"..") {
        return Err(std::io::Error::from_raw_os_error(libc::EINVAL));
    }
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        let error = std::io::Error::last_os_error();
        // O_NOFOLLOW with O_DIRECTORY answers a symlink with ENOTDIR.
        return Err(match id_at(parent, name) {
            Ok((_, true)) => std::io::Error::from_raw_os_error(libc::ELOOP),
            _ => error,
        });
    }
    owned(fd as libc::c_long)
}

/// A folder opened one name at a time from its anchor, with every folder
/// on the way held open and its identity recorded.
pub(crate) struct Walk {
    path: String,
    /// The anchor first, then each folder with the name it was opened by.
    steps: Vec<(OwnedFd, Option<std::ffi::CString>, Id)>,
}

impl Walk {
    fn message(&self, error: std::io::Error) -> String {
        let path = &self.path;
        match error.raw_os_error() {
            Some(libc::ELOOP) => format!("{path}: a bind's path must not pass through a symlink"),
            Some(libc::ENOTDIR) => format!("{path}: a bind's path must be a whole folder"),
            Some(libc::EINVAL) => format!("{path}: a bind's path must be a plain path"),
            _ => format!("{path}: {error}"),
        }
    }

    /// `/`, then each folder of the absolute `path`.
    pub(crate) fn open(path: &str, create: bool) -> Result<Self, String> {
        let root = owned(unsafe {
            libc::open(
                c"/".as_ptr(),
                libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        } as libc::c_long)
        .map_err(|error| format!("/: {error}"))?;
        let id = id_of(&root).map_err(|error| format!("/: {error}"))?;
        let Some(relative) = path.strip_prefix('/') else {
            return Err(format!("{path}: a bind's path must be absolute"));
        };
        let walk = Self {
            path: path.to_owned(),
            steps: vec![(root, None, id)],
        };
        walk.descend(relative, path, create)
    }

    /// A folder inside this one, by a relative `path` that must not leave it.
    fn beneath(&self, path: &str) -> Result<Self, String> {
        let base = format!("{}/", self.path.trim_end_matches('/'));
        let relative = path
            .strip_prefix(&base)
            .ok_or_else(|| format!("{path}: a bind's source must be inside {}", self.path))?;
        let last = self.steps.last().expect("a walk holds its anchor");
        let anchor = last.0.try_clone().map_err(|error| self.message(error))?;
        Self {
            path: path.to_owned(),
            steps: vec![(anchor, None, last.2)],
        }
        .descend(relative, path, false)
    }

    fn descend(mut self, relative: &str, path: &str, create: bool) -> Result<Self, String> {
        for component in relative.split('/') {
            let name = std::ffi::CString::new(component)
                .map_err(|_| format!("{path}: a bind's path must not contain NUL"))?;
            let parent = &self.steps.last().expect("a walk holds its anchor").0;
            let opened = match open_child(parent, &name) {
                Err(error) if create && error.raw_os_error() == Some(libc::ENOENT) => {
                    let made = unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o755) };
                    let error = std::io::Error::last_os_error();
                    if made != 0 && error.raw_os_error() != Some(libc::EEXIST) {
                        Err(error)
                    } else {
                        open_child(parent, &name)
                    }
                }
                other => other,
            };
            let fd = opened.map_err(|error| self.message(error))?;
            let id = id_of(&fd).map_err(|error| self.message(error))?;
            self.steps.push((fd, Some(name), id));
        }
        Ok(self)
    }

    fn id(&self) -> Id {
        self.steps.last().expect("a walk holds its anchor").2
    }

    fn passes(&self, id: Id) -> bool {
        self.steps.iter().any(|(_, _, step)| *step == id)
    }

    /// Each held folder is still the one its parent holds under its name:
    /// nothing on the way was moved, replaced or turned into a symlink
    /// since it was opened.
    pub(crate) fn verify(&self) -> Result<(), String> {
        for pair in self.steps.windows(2) {
            let (parent, _, _) = &pair[0];
            let (_, name, id) = &pair[1];
            let name = name.as_ref().expect("a step below the anchor has a name");
            match id_at(parent, name) {
                Ok((now, false)) if now == *id => {}
                _ => {
                    return Err(format!(
                        "{}: a folder on the bind's path changed while Korri bound it",
                        self.path
                    ))
                }
            }
        }
        Ok(())
    }

    fn fd(&self) -> &OwnedFd {
        &self.steps.last().expect("a walk holds its anchor").0
    }
}

/// One bind as `bubblewrap-exec` received it.
pub(crate) struct Request<'a> {
    pub source: &'a str,
    pub target: &'a str,
    pub read_only: bool,
}

/// Open and check every bind of a launch, the same open folders that
/// `bind_all` then binds. A save bind's source is opened from saveRoot, a
/// runtime bind's from `/nix/store`; a target from `/`, its missing folders
/// made. A target must not be saveRoot, inside it, or above it, nor under
/// `/nix/store`, `/proc`, `/dev` or `/sys`, nor share or nest with another
/// target: by the identities of the open folders, not their names.
pub(crate) fn open_all(
    save_root: &str,
    requests: &[Request],
) -> Result<Vec<(Walk, Walk, bool)>, String> {
    let saves = Walk::open(save_root, false)?;
    let store = Walk::open(STORE, false)?;
    let reserved: Vec<Id> = RESERVED
        .iter()
        .map(|path| Walk::open(path, false).map(|walk| walk.id()))
        .collect::<Result<_, _>>()?;
    let mut opened: Vec<(Walk, Walk, bool)> = Vec::new();
    for request in requests {
        let anchor = if request.read_only { &store } else { &saves };
        let source = anchor.beneath(request.source)?;
        let target = Walk::open(request.target, true)?;
        let what = if request.read_only {
            "a runtime bind's path"
        } else {
            "a save bind's path"
        };
        if target.passes(saves.id()) || saves.passes(target.id()) {
            return Err(format!(
                "{}: {what} must be outside saveRoot",
                request.target
            ));
        }
        if reserved.iter().any(|id| target.passes(*id)) {
            return Err(format!(
                "{}: {what} must not be under /nix/store, /proc, /dev or /sys",
                request.target
            ));
        }
        if opened
            .iter()
            .any(|(_, other, _)| other.passes(target.id()) || target.passes(other.id()))
        {
            return Err("two binds must not share or nest their paths".into());
        }
        opened.push((source, target, request.read_only));
    }
    Ok(opened)
}

/// Bind every opened source over its opened target in this mount
/// namespace. It needs CAP_SYS_ADMIN in the namespace's user namespace and
/// only search permission on the folders above both paths.
///
/// Each bind is a copy of the whole tree of the source folder, mounts
/// inside it included, made `nodev` (as bubblewrap's `--bind` was) and, for
/// a runtime bind, read-only, all of it, before it is attached at the
/// target folder. Right before that, both paths are checked unchanged.
pub(crate) fn bind_all(opened: &[(Walk, Walk, bool)]) -> Result<(), String> {
    for (source, target, read_only) in opened {
        let failed = |what: &str| {
            format!(
                "{}: {what}: {}",
                target.path,
                std::io::Error::last_os_error()
            )
        };
        let tree = owned(unsafe {
            libc::syscall(
                SYS_OPEN_TREE,
                source.fd().as_raw_fd(),
                c"".as_ptr(),
                OPEN_TREE_CLONE
                    | libc::O_CLOEXEC as libc::c_uint
                    | libc::AT_EMPTY_PATH as libc::c_uint
                    | AT_RECURSIVE,
            )
        })
        .map_err(|error| format!("{}: {error}", source.path))?;
        let attributes = MountAttr {
            attr_set: MOUNT_ATTR_NODEV | if *read_only { MOUNT_ATTR_RDONLY } else { 0 },
            attr_clr: 0,
            propagation: 0,
            userns_fd: 0,
        };
        if unsafe {
            libc::syscall(
                SYS_MOUNT_SETATTR,
                tree.as_raw_fd(),
                c"".as_ptr(),
                libc::AT_EMPTY_PATH as libc::c_uint | AT_RECURSIVE,
                &attributes,
                std::mem::size_of::<MountAttr>(),
            )
        } != 0
        {
            return Err(failed("cannot restrict the bind"));
        }
        source.verify()?;
        target.verify()?;
        if unsafe {
            libc::syscall(
                SYS_MOVE_MOUNT,
                tree.as_raw_fd(),
                c"".as_ptr(),
                target.fd().as_raw_fd(),
                c"".as_ptr(),
                MOVE_MOUNT_F_EMPTY_PATH | MOVE_MOUNT_T_EMPTY_PATH,
            )
        } != 0
        {
            return Err(failed("cannot attach the bind"));
        }
    }
    Ok(())
}

/// ADR 0015: a launch without bubblewrap gets none of its binds. The save
/// locations that only a save bind brings to the program are left out too, so
/// korrid neither restores them before the launch nor snapshots them after:
/// the program never sees them. Returns the warning for the person, or
/// `None` when the plan declares no bind.
pub fn drop_unwrapped(
    save_locations: &mut Vec<SaveLocation>,
    save_binds: &mut Vec<SaveBind>,
    runtime_binds: &mut Vec<RuntimeBind>,
) -> Option<String> {
    if save_binds.is_empty() && runtime_binds.is_empty() {
        return None;
    }
    let bound: Vec<String> = save_binds.drain(..).map(|bind| bind.key).collect();
    let had_runtime = !runtime_binds.is_empty();
    runtime_binds.clear();
    save_locations.retain(|location| !bound.contains(&location.key));
    let saves = "this game's save locations are not synced";
    let runtime = "the game may not start";
    Some(format!(
        "bubblewrap is off for this launch, so Korri did not bind the runner's folders; {}",
        match (bound.is_empty(), had_runtime) {
            (false, true) => format!("{saves}, and {runtime}"),
            (false, false) => saves.to_owned(),
            (true, _) => runtime.to_owned(),
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saves::types::SaveKind;

    fn location(key: &str, path: &Path) -> SaveLocation {
        SaveLocation {
            key: key.into(),
            kind: SaveKind::Save,
            path: path.display().to_string(),
        }
    }

    fn save(key: &str, path: &Path) -> SaveBind {
        SaveBind {
            key: key.into(),
            path: path.display().to_string(),
        }
    }

    /// The bubblewrap package korrid is built with: a store path on every
    /// machine that runs these tests.
    fn store_path() -> String {
        let bwrap = option_env!("KORRID_BWRAP")
            .expect("korrid tests need KORRID_BWRAP (nix run .#korrid-test)");
        let mut path = PathBuf::from("/");
        for component in Path::new(bwrap).components().skip(1).take(3) {
            path.push(component);
        }
        path.display().to_string()
    }

    #[test]
    fn a_save_bind_names_a_save_location_and_binds_it_writable_over_the_programs_folder() {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves/md");
        let game = root.path().join("games/md/Metroid Dread_data/save");
        let locations = [location("save", &saves.join("Metroid Dread_data/save"))];
        let binds = [save("save", &game)];
        validate(saves.to_str().unwrap(), &locations, &binds, &[]).unwrap();
        assert_eq!(
            arguments(saves.to_str().unwrap(), &locations, &binds, &[]),
            [
                "--save-root",
                saves.to_str().unwrap(),
                "--bind",
                locations[0].path.as_str(),
                game.to_str().unwrap()
            ]
        );
    }

    fn request<'a>(source: &'a str, target: &'a str) -> Request<'a> {
        Request {
            source,
            target,
            read_only: false,
        }
    }

    /// The source opens from saveRoot and the target from `/`, never through
    /// a symlink: one swapped in after validation, on the way or as the
    /// last folder, is refused, not followed (#660).
    #[test]
    fn a_folder_swapped_for_a_symlink_after_validation_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().to_str().unwrap().to_owned();
        let saves = format!("{base}/saves/md");
        let (source, target) = (format!("{saves}/save"), format!("{base}/games/md/save"));
        for folder in [&source, &target, &format!("{base}/elsewhere/save")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        validate(
            &saves,
            &[location("save", Path::new(&source))],
            &[save("save", Path::new(&target))],
            &[],
        )
        .unwrap();
        assert!(open_all(&saves, &[request(&source, &target)]).is_ok());
        let symlink = |at: &str, to: &str| {
            std::fs::rename(at, format!("{at}.moved")).unwrap();
            std::os::unix::fs::symlink(to, at).unwrap();
        };
        let refused = |path: &str| format!("{path}: a bind's path must not pass through a symlink");
        // An ancestor of the target.
        symlink(&format!("{base}/games/md"), &format!("{base}/elsewhere"));
        assert_eq!(
            open_all(&saves, &[request(&source, &target)]).err(),
            Some(refused(&target))
        );
        // The target's own last folder.
        std::fs::remove_file(format!("{base}/games/md")).unwrap();
        std::fs::rename(format!("{base}/games/md.moved"), format!("{base}/games/md")).unwrap();
        symlink(&target, &format!("{base}/elsewhere/save"));
        assert_eq!(
            open_all(&saves, &[request(&source, &target)]).err(),
            Some(refused(&target))
        );
        // The source's last folder.
        std::fs::remove_file(&target).unwrap();
        std::fs::rename(format!("{target}.moved"), &target).unwrap();
        symlink(&source, &format!("{base}/elsewhere/save"));
        assert_eq!(
            open_all(&saves, &[request(&source, &target)]).err(),
            Some(refused(&source))
        );
    }

    /// A held folder renamed away after it was opened, with another folder
    /// put at its name, fails the check right before the bind.
    #[test]
    fn a_folder_moved_after_it_was_opened_fails_the_check_before_the_bind() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().to_str().unwrap().to_owned();
        let target = format!("{base}/games/md/save");
        std::fs::create_dir_all(&target).unwrap();
        let walk = Walk::open(&target, false).unwrap();
        walk.verify().unwrap();
        std::fs::rename(format!("{base}/games"), format!("{base}/old-games")).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        assert_eq!(
            walk.verify().unwrap_err(),
            format!("{target}: a folder on the bind's path changed while Korri bound it")
        );
        // A missing target is made, folder by folder.
        let fresh = format!("{base}/fresh/a/b");
        Walk::open(&fresh, true).unwrap().verify().unwrap();
        assert!(Path::new(&fresh).is_dir());
    }

    /// The boundaries hold by the identity of the open folders.
    #[test]
    fn opened_binds_stay_out_of_save_root_and_apart() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().to_str().unwrap().to_owned();
        let saves = format!("{base}/saves/md");
        let source = format!("{saves}/save");
        std::fs::create_dir_all(&source).unwrap();
        for target in [format!("{saves}/inner"), format!("{base}/saves")] {
            assert_eq!(
                open_all(&saves, &[request(&source, &target)]).err(),
                Some(format!(
                    "{target}: a save bind's path must be outside saveRoot"
                ))
            );
        }
        let (outer, inner) = (format!("{base}/games"), format!("{base}/games/save"));
        assert_eq!(
            open_all(
                &saves,
                &[request(&source, &inner), request(&source, &outer)]
            )
            .err(),
            Some("two binds must not share or nest their paths".into())
        );
        // A source must be inside saveRoot.
        let outside = format!("{base}/other");
        assert_eq!(
            open_all(&saves, &[request(&outside, &inner)]).err(),
            Some(format!("{outside}: a bind's source must be inside {saves}"))
        );
    }

    #[test]
    fn a_save_bind_must_name_a_save_location_and_stay_out_of_save_root() {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves/md");
        let saves_text = saves.to_str().unwrap();
        let locations = [location("save", &saves.join("save"))];
        let other = root.path().join("games/save");
        let refusal =
            |binds: &[SaveBind]| validate(saves_text, &locations, binds, &[]).unwrap_err();
        assert_eq!(
            refusal(&[save("other", &other)]),
            "save bind \"other\" must name one of the plan's saveLocations"
        );
        // Inside saveRoot, or over a folder that holds it.
        for path in [saves.join("elsewhere"), root.path().join("saves")] {
            assert_eq!(
                refusal(&[save("save", &path)]),
                "a save bind's path must be outside saveRoot"
            );
        }
        // Through a symlink that leads into saveRoot.
        std::fs::create_dir_all(&saves).unwrap();
        std::os::unix::fs::symlink(&saves, root.path().join("link")).unwrap();
        assert_eq!(
            refusal(&[save("save", &root.path().join("link/inner"))]),
            "a save bind's path must be outside saveRoot"
        );
        for path in [
            "relative/save",
            "/",
            "/games/../save",
            "/games/./save",
            "/games//save",
            "/games/",
        ] {
            assert!(refusal(&[SaveBind {
                key: "save".into(),
                path: path.into()
            }])
            .starts_with("a save bind's path must be an absolute path"));
        }
        // A file is not a folder (ADR 0014: no single-file binds).
        std::fs::write(root.path().join("file"), b"").unwrap();
        assert_eq!(
            refusal(&[save("save", &root.path().join("file"))]),
            "a save bind's path must be a whole folder"
        );
        assert_eq!(
            refusal(&[save("save", &other), save("save", &root.path().join("b"))]),
            "each save location is bound at most once"
        );
    }

    #[test]
    fn a_runtime_bind_is_a_store_path_bound_read_only() {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves/md");
        let saves_text = saves.to_str().unwrap();
        let source = store_path();
        let bind = |source: &str, path: &str| RuntimeBind {
            source: source.into(),
            path: path.into(),
        };
        let binds = [bind(&source, "/lib64")];
        validate(saves_text, &[], &[], &binds).unwrap();
        assert_eq!(
            arguments(saves_text, &[], &[], &binds),
            [
                "--save-root",
                saves_text,
                "--ro-bind",
                source.as_str(),
                "/lib64"
            ]
        );
        let outside = root.path().display().to_string();
        for source in [
            outside.as_str(),
            "/nix/store",
            "/nix/store/korri-test-missing",
        ] {
            assert_eq!(
                validate(saves_text, &[], &[], &[bind(source, "/lib64")]).unwrap_err(),
                "a runtime bind's source must be an existing path inside /nix/store"
            );
        }
        assert_eq!(
            validate(saves_text, &[], &[], &[bind(&source, saves_text)]).unwrap_err(),
            "a runtime bind's path must be outside saveRoot"
        );
        assert_eq!(
            validate(
                saves_text,
                &[],
                &[],
                &[bind(&source, "/lib64"), bind(&source, "/lib64")]
            )
            .unwrap_err(),
            "two binds must not share or nest their paths"
        );
        // Under the store, /proc, /dev or /sys: korrid's helpers and the
        // namespace's kernel views must stay visible.
        for path in [
            format!("{source}/bin"),
            "/proc/korri".into(),
            "/dev/korri".into(),
            "/sys/korri".into(),
        ] {
            assert_eq!(
                validate(saves_text, &[], &[], &[bind(&source, &path)]).unwrap_err(),
                "a runtime bind's path must not be under /nix/store, /proc, /dev or /sys"
            );
        }
    }

    #[test]
    fn binds_must_not_nest_inside_each_other() {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves/md");
        let saves_text = saves.to_str().unwrap();
        let locations = [location("save", &saves.join("save"))];
        let game = root.path().join("games/save");
        let runtime = |path: &Path| RuntimeBind {
            source: store_path(),
            path: path.to_str().unwrap().into(),
        };
        // A runtime bind inside a save bind would make bubblewrap create its
        // mount point in the person's save location on the host; one above a
        // save bind would hide it.
        for path in [game.join("rt"), root.path().join("games")] {
            assert_eq!(
                validate(
                    saves_text,
                    &locations,
                    &[save("save", &game)],
                    &[runtime(&path)]
                )
                .unwrap_err(),
                "two binds must not share or nest their paths"
            );
        }
        // Side by side is fine.
        validate(
            saves_text,
            &locations,
            &[save("save", &game)],
            &[runtime(&root.path().join("lib"))],
        )
        .unwrap();
    }

    #[test]
    fn a_launch_without_bubblewrap_drops_every_bind_and_the_save_locations_they_carry() {
        let root = tempfile::tempdir().unwrap();
        let mut locations = vec![
            location("save", &root.path().join("saves/save")),
            location("states", &root.path().join("saves/states")),
        ];
        let mut saves = vec![save("save", &root.path().join("games/save"))];
        let mut runtime = vec![RuntimeBind {
            source: store_path(),
            path: "/lib64".into(),
        }];
        let warning = drop_unwrapped(&mut locations, &mut saves, &mut runtime).unwrap();
        assert!(
            warning
                .ends_with("this game's save locations are not synced, and the game may not start"),
            "{warning}"
        );
        assert!(saves.is_empty() && runtime.is_empty());
        // A save location the program writes in place still syncs.
        assert_eq!(locations.len(), 1);
        assert_eq!(locations[0].key, "states");
        let mut runtime = vec![RuntimeBind {
            source: store_path(),
            path: "/lib64".into(),
        }];
        let warning = drop_unwrapped(&mut locations, &mut Vec::new(), &mut runtime).unwrap();
        assert!(warning.ends_with("the game may not start"), "{warning}");
        assert_eq!(locations.len(), 1);
        assert_eq!(
            drop_unwrapped(&mut locations, &mut Vec::new(), &mut Vec::new()),
            None
        );
    }
}
