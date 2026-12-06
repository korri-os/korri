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

/// The `bubblewrap-exec` arguments for a validated plan's binds. Save binds
/// are writable; runtime binds are read-only.
///
/// korrid makes these binds itself inside the namespace, not bubblewrap:
/// bubblewrap 0.12 opens every folder above a bind's target for reading
/// (`ensure_newroot_parents_at`), and the game user may only pass through
/// the folders above the account root (`/var/lib/korri` is `--x` for it,
/// issue #660). mount(2) by path needs only that search permission.
pub fn arguments(
    save_locations: &[SaveLocation],
    save_binds: &[SaveBind],
    runtime_binds: &[RuntimeBind],
) -> Vec<String> {
    let mut arguments = Vec::new();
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

/// A bind's flag for `bubblewrap-exec`: writable or read-only.
pub(crate) const WRITABLE: &str = "--bind";
pub(crate) const READ_ONLY: &str = "--ro-bind";

/// The path `/proc/self/fd/N` of an open file, for mount(2).
fn fd_path(fd: &std::os::fd::OwnedFd) -> std::ffi::CString {
    use std::os::fd::AsRawFd;
    std::ffi::CString::new(format!("/proc/self/fd/{}", fd.as_raw_fd())).expect("no NUL")
}

fn open_folder(path: &Path, follow: bool) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::unix::{ffi::OsStrExt, io::FromRawFd};
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let flags = libc::O_PATH
        | libc::O_DIRECTORY
        | libc::O_CLOEXEC
        | if follow { 0 } else { libc::O_NOFOLLOW };
    let fd = unsafe { libc::open(path.as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

/// Bind the folder `source` over the folder `target` in this mount
/// namespace, as `bubblewrap-exec` does before the program starts. It needs
/// CAP_SYS_ADMIN in the namespace's user namespace and only search
/// permission on the folders above both paths. A missing target is made,
/// as bubblewrap made it; a target that is a symlink is refused, as
/// bubblewrap refuses it.
pub(crate) fn mount(source: &str, target: &str, read_only: bool) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{target}: {error}");
    let source_fd = open_folder(Path::new(source), true)
        .map_err(|error| format!("{source}: {error}"))?;
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(target)
        .map_err(failed)?;
    let target_fd = open_folder(Path::new(target), false).map_err(|error| {
        if error.raw_os_error() == Some(libc::ELOOP) {
            format!("{target}: a bind's path must not be a symlink")
        } else {
            failed(error)
        }
    })?;
    let (from, onto) = (fd_path(&source_fd), fd_path(&target_fd));
    let result = unsafe {
        libc::mount(
            from.as_ptr(),
            onto.as_ptr(),
            std::ptr::null(),
            libc::MS_BIND | libc::MS_REC,
            std::ptr::null(),
        )
    };
    if result != 0 {
        return Err(failed(std::io::Error::last_os_error()));
    }
    if read_only {
        // The new mount, not the folder under it. A remount in a user
        // namespace must keep the flags the kernel locked on the source.
        let mounted = open_folder(Path::new(target), false).map_err(failed)?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        use std::os::fd::AsRawFd;
        if unsafe { libc::fstatvfs(mounted.as_raw_fd(), &mut stat) } != 0 {
            return Err(failed(std::io::Error::last_os_error()));
        }
        let kept = [
            (libc::ST_NOSUID, libc::MS_NOSUID),
            (libc::ST_NODEV, libc::MS_NODEV),
            (libc::ST_NOEXEC, libc::MS_NOEXEC),
            (libc::ST_NOATIME, libc::MS_NOATIME),
            (libc::ST_NODIRATIME, libc::MS_NODIRATIME),
            (libc::ST_RELATIME, libc::MS_RELATIME),
        ]
        .into_iter()
        .filter(|(st, _)| stat.f_flag & *st != 0)
        .fold(0, |flags, (_, ms)| flags | ms);
        let onto = fd_path(&mounted);
        let result = unsafe {
            libc::mount(
                std::ptr::null(),
                onto.as_ptr(),
                std::ptr::null(),
                libc::MS_REMOUNT | libc::MS_BIND | libc::MS_RDONLY | kept,
                std::ptr::null(),
            )
        };
        if result != 0 {
            return Err(failed(std::io::Error::last_os_error()));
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
            arguments(&locations, &binds, &[]),
            ["--bind", locations[0].path.as_str(), game.to_str().unwrap()]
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
            arguments(&[], &[], &binds),
            ["--ro-bind", source.as_str(), "/lib64"]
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
