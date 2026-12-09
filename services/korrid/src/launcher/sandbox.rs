//! ADR 0015, owner decision 2026-12-08: the per-launch sandbox.
//!
//! korrid owns the mechanism: it builds the bubblewrap mount view and checks
//! every mount in it. A launch asks for the sandbox with `sandbox` in its plan
//! ([`LaunchSandbox`]); a runner's `launch.prepare` or a modifier's
//! `launch.compose` may return it. Without it the launch keeps the host view
//! (`bubblewrap::mount_view`). The fields are a placeholder: the first-party
//! modifier `@korri:sandbox` will supply this policy later, and its shape is
//! decided then. Today korrid applies one built-in policy:
//!
//! - The whole device is read-only (`--ro-bind / /`). Submounts keep their
//!   own flags, so the game unit's hidden paths stay hidden. `/dev` is bound
//!   again with its device nodes usable, `/proc` again writable (a nested
//!   bubblewrap writes its user namespace's maps there), and `/tmp` is the
//!   unit's private one (`PrivateTmp=yes`), writable.
//! - Writable: the launch's saveRoot, which holds every save location; its
//!   cacheRoot, when it exists; a release program's own cache folder
//!   (ADR 0100), inside accountRoot and apart from the saves; the game folder (`game_folder`); and the
//!   unit's runtime folder, when `XDG_RUNTIME_DIR` names it.
//! - `XDG_DATA_HOME` and `XDG_CONFIG_HOME` are saveRoot and `XDG_CACHE_HOME`
//!   is cacheRoot, unless the plan sets or unsets them.
//! - A save bind mounts one save location at the folder inside the game
//!   folder where the program expects it.
//! - A release program (ADR 0100, `@korri:native`) runs in the sandbox by
//!   default (owner decision 2026-12-08), and its program's folder, its
//!   working folder and the runtime user's home folder ([`Home`]) are
//!   overlays ([`overlaid`]): the device is the lower
//!   layer and every write there lands in the game's layer,
//!   `{saves}/.layer`, the save location `layer` (`saves/layer.rs`). Its
//!   save folder stays a writable bind, outside the layer, so the save
//!   locations of `paths` are snapshotted as before. `/tmp` and the cache
//!   folders stay writable binds, outside the layer and never synced. The
//!   layer replaces save binds: a release program has none.
//! - The private folders in the home folder that a game unit hides
//!   (`~/.config/sunshine`, the viewer's keys) are hidden by the sandbox
//!   instead, over the overlay ([`Home`]).
//!
//! The binds are bubblewrap's own. Korri's bubblewrap opens the folders above
//! a bind's target with `O_PATH`, so the game user needs only to pass through
//! them (`/var/lib/korri` is `--x` for it, issue #660; upstream commit
//! c336e929, `bubblewrap.nix`).
use crate::saves::{layer, types::SaveLocation};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};
use typeshare::typeshare;

/// A launch's request for Korri's sandbox: the device read-only, its save,
/// cache and game folders writable. Without it a launch sees the host as it
/// is. A placeholder: the `@korri:sandbox` modifier will supply this policy,
/// and its final shape is decided then.
#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LaunchSandbox {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub save_binds: Vec<SaveBind>,
}

/// One of the plan's save locations, mounted at a folder inside the game
/// folder where the program reads and writes it.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SaveBind {
    /// The key of one of the plan's `saveLocations`.
    pub key: String,
    /// Where the program expects that save location.
    pub path: String,
}

/// In a view, the place of the unit's runtime folder. `bubblewrap-enter`
/// replaces it with a bind of `XDG_RUNTIME_DIR` (`expand`): only the unit
/// knows that folder.
pub(crate) const RUNTIME_DIR: &str = "--korri-runtime-dir";
/// The unit's `RuntimeDirectory=` (`host/systemd_unit.rs`).
const RUNTIME_PREFIX: &str = "/run/korri-game-";
/// No writable folder may be, or be under, these.
const RESERVED: [&str; 4] = ["/nix/store", "/proc", "/dev", "/sys"];

/// The folders of one launch, as korrid gave them and as its plan names them.
pub(crate) struct Launch<'a> {
    pub account_root: &'a str,
    pub save_root: &'a str,
    pub cache_root: &'a str,
    /// ADR 0100: a release program's own cache folder.
    pub program_cache: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub save_locations: &'a [SaveLocation],
    /// A release program's own folder and its working folder, which its
    /// layer covers.
    pub layer: Option<[&'a str; 2]>,
    /// The runtime user's home folder, which a release program's layer
    /// covers too.
    pub home: Option<&'a Home>,
}

impl<'a> Launch<'a> {
    pub(crate) fn of(
        input: &'a super::plugin_launch::PluginLaunchInput,
        plan: &'a super::plugin_launch::PluginLaunchOutput,
        home: Option<&'a Home>,
    ) -> Self {
        Self {
            account_root: &input.account_root,
            save_root: &input.save_root,
            cache_root: &input.cache_root,
            program_cache: input.paths.as_ref().map(|paths| paths.cache.as_str()),
            cwd: plan.cwd.as_deref(),
            save_locations: &plan.save_locations,
            layer: input.paths.as_ref().map(|paths| {
                let program = Path::new(&input.program).parent().and_then(Path::to_str);
                [program.unwrap_or("/"), paths.cwd.as_str()]
            }),
            home,
        }
    }
}

/// The runtime user's home folder, which a release program's layer covers,
/// and the folders in it that no game may see, which the game unit hides
/// with a mount each. The kernel refuses an overlay over a folder that holds
/// a mount the sandbox cannot remove, so the unit of a launch that layers
/// the home folder leaves those folders to the sandbox (`left_to_sandbox`),
/// and the sandbox hides them over the overlay: an empty read-only folder
/// that no one may open.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Home {
    pub folder: String,
    pub private: Vec<String>,
}

impl Home {
    /// A release program's under bubblewrap: the runtime user's home folder
    /// and the private folders the game unit hides in it
    /// (`SystemdLaunchUnitBackend::private_folders`).
    pub(crate) fn for_launch(
        input: &super::plugin_launch::PluginLaunchInput,
        wrapped: bool,
    ) -> Option<Self> {
        let folder = runtime_home().filter(|_| wrapped && input.paths.is_some())?;
        let private = crate::host::SystemdLaunchUnitBackend::default()
            .private_folders()
            .into_iter()
            .filter(|path| path.starts_with(&folder) && path != Path::new(&folder))
            .filter_map(|path| path.to_str().map(str::to_owned))
            .collect();
        Some(Self { folder, private })
    }
}

/// The private folders a game unit's command leaves to its sandbox to hide:
/// those of the home folder its launch layers ([`Home`]).
pub(crate) fn left_to_sandbox(command: &[String]) -> Vec<PathBuf> {
    let handoff = command.get(5).filter(|_| command[1] == "plugin-launch");
    handoff
        .and_then(|handoff| {
            serde_json::from_str::<super::plugin_launch::PreparedLaunch>(handoff).ok()
        })
        .and_then(|prepared| prepared.home)
        .map(|home| home.private.into_iter().map(PathBuf::from).collect())
        .unwrap_or_default()
}

/// The runtime user's home folder, from the user database. korrid prepares
/// a launch for its configured runtime user, and the unit runs as that user,
/// so both find the same folder (`host::configured_runtime_identity`).
fn runtime_home() -> Option<String> {
    let (uid, _) = crate::host::configured_runtime_identity();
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
    if status != 0 || found.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    let home = unsafe { std::ffi::CStr::from_ptr(entry.pw_dir) };
    home.to_str().ok().map(str::to_owned)
}

/// An absolute path other than `/`, without NUL and without an empty, `.`
/// or `..` segment.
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

/// The path with the symlinks of its existing part resolved: a launch is
/// prepared before its folders are made. korrid prepares as its own user,
/// which may only pass through a game's folders; the part it cannot see is
/// kept as written. The unit resolves the view again as the game user, and
/// a view that differs refuses the launch (`check`).
fn resolve(path: &str, what: &str) -> Result<PathBuf, String> {
    let result = real(path, what)?;
    if reserved(&result) {
        return Err(format!(
            "{what} must not be under /nix/store, /proc, /dev or /sys"
        ));
    }
    Ok(result)
}

/// The path with its seen symlinks resolved, as `resolve` makes it, under
/// the store too.
fn real(path: &str, what: &str) -> Result<PathBuf, String> {
    normal(path, what)?;
    let mut result = PathBuf::new();
    let mut seen = true;
    for component in Path::new(path).components() {
        result.push(component.as_os_str());
        if !seen {
            continue;
        }
        match std::fs::symlink_metadata(&result) {
            Ok(_) => {
                result = result
                    .canonicalize()
                    .map_err(|error| format!("{what}: {error}"))?
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                seen = false
            }
            Err(error) => return Err(format!("{what}: {error}")),
        }
    }
    Ok(result)
}

fn reserved(path: &Path) -> bool {
    RESERVED.iter().any(|reserved| path.starts_with(reserved))
}

fn text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{} must be UTF-8", path.display()))
}

/// The game folder: the plan's `cwd`, when it is a folder inside
/// accountRoot (not accountRoot itself), not above saveRoot, and not inside
/// the folder that holds every game's saveRoot. A prepared game that keeps
/// its own files beside its program, such as Metroid Dread's, works from
/// there. Any other `cwd`, a store path for example, stays read-only.
pub(crate) fn game_folder(launch: &Launch) -> Result<Option<PathBuf>, String> {
    let Some(cwd) = launch.cwd.filter(|cwd| normal(cwd, "").is_ok()) else {
        return Ok(None);
    };
    let Ok(cwd) = resolve(cwd, "the game folder") else {
        return Ok(None);
    };
    let account = resolve(launch.account_root, "accountRoot")?;
    let saves = resolve(launch.save_root, "saveRoot")?;
    let inside = cwd.starts_with(&account) && cwd != account;
    // Every game's saveRoot sits in one folder (`linux_plugin.rs`): no game
    // folder may hold another game's saves.
    let all_saves = saves.parent().unwrap_or(&saves);
    let apart = !cwd.starts_with(all_saves) && !saves.starts_with(&cwd);
    Ok((inside && apart).then_some(cwd))
}

/// The sandbox's mount view for this launch, every mount checked.
pub(crate) fn view(launch: &Launch, sandbox: &LaunchSandbox) -> Result<Vec<String>, String> {
    let saves = resolve(launch.save_root, "saveRoot")?;
    let cache = resolve(launch.cache_root, "cacheRoot")?;
    let game = game_folder(launch)?;
    let mut view: Vec<String> = [
        "--ro-bind",
        "/",
        "/",
        "--dev-bind",
        "/dev",
        "/dev",
        "--bind",
        "/proc",
        "/proc",
        "--bind",
        "/tmp",
        "/tmp",
    ]
    .map(String::from)
    .to_vec();
    for folder in overlaid(launch)? {
        let save_root = Path::new(launch.save_root);
        let (upper, work) = (
            layer::upper(save_root, &folder),
            layer::work(save_root, &folder),
        );
        let folder = text(&folder)?;
        view.extend(["--overlay-src".into(), folder.clone(), "--overlay".into()]);
        view.extend([text(&upper)?, text(&work)?, folder]);
    }
    for private in launch.home.iter().flat_map(|home| &home.private) {
        normal(private, "a private folder")?;
        view.extend(
            [
                "--perms",
                "0000",
                "--tmpfs",
                private,
                "--remount-ro",
                private,
            ]
            .map(String::from),
        );
    }
    // Outer folders first, so a folder inside another stays bound over it.
    let mut writable = vec![("--bind", saves.clone()), ("--bind-try", cache)];
    // A release program's working folder is in its layer instead.
    let game = game.filter(|_| launch.layer.is_none());
    writable.extend(game.clone().map(|game| ("--bind", game)));
    if let Some(cache) = launch.program_cache {
        let cache = resolve(cache, "the program's cache")?;
        let account = resolve(launch.account_root, "accountRoot")?;
        let all_saves = saves.parent().unwrap_or(&saves);
        if !cache.starts_with(&account) || cache == account || cache.starts_with(all_saves) {
            return Err(
                "the program's cache must be inside accountRoot and apart from the saves".into(),
            );
        }
        writable.push(("--bind", cache));
    }
    writable.sort_by_key(|(_, path)| path.components().count());
    for (option, path) in writable {
        let path = text(&path)?;
        view.extend([option.to_owned(), path.clone(), path]);
    }
    view.push(RUNTIME_DIR.into());
    let mut keys = std::collections::BTreeSet::new();
    let mut targets: Vec<PathBuf> = Vec::new();
    for bind in &sandbox.save_binds {
        let location = launch
            .save_locations
            .iter()
            .find(|location| location.key == bind.key)
            .ok_or_else(|| {
                format!(
                    "save bind {:?} must name one of the plan's saveLocations",
                    bind.key
                )
            })?;
        if !keys.insert(&bind.key) {
            return Err("each save location is bound at most once".into());
        }
        if launch.layer.is_some() {
            return Err("a release program has no save binds: its layer holds every write".into());
        }
        let game = game.as_ref().ok_or(
            "a save bind needs a game folder: the plan's cwd, a folder inside accountRoot and apart from the saves",
        )?;
        let target = resolve(&bind.path, "a save bind's path")?;
        if !target.starts_with(game) || &target == game {
            return Err("a save bind's path must be inside the game folder".into());
        }
        if target.exists() && !target.is_dir() {
            return Err("a save bind's path must be a whole folder".into());
        }
        if targets
            .iter()
            .any(|other| other.starts_with(&target) || target.starts_with(other))
        {
            return Err("two save binds must not share or nest their paths".into());
        }
        let source = resolve(&location.path, "a save location")?;
        if !source.starts_with(&saves) {
            return Err("a save location must be inside saveRoot".into());
        }
        view.extend(["--bind".into(), text(&source)?, text(&target)?]);
        targets.push(target);
    }
    Ok(view)
}

/// The folders a release program's layer covers, real paths, none inside
/// another: its program's folder, its working folder and the runtime user's
/// home folder. A folder inside the
/// saves of any game, inside a cache folder or under the store is left out:
/// it is writable already, or must stay read-only. A folder that holds the
/// game's saves cannot be an overlay's lower layer, which overlayfs refuses
/// to share with its upper layer.
pub(crate) fn overlaid(launch: &Launch) -> Result<Vec<PathBuf>, String> {
    let Some(folders) = launch.layer else {
        return Ok(Vec::new());
    };
    let saves = resolve(launch.save_root, "saveRoot")?;
    let all_saves = saves.parent().unwrap_or(&saves).to_owned();
    let mut apart = vec![all_saves, resolve(launch.cache_root, "cacheRoot")?];
    if let Some(cache) = launch.program_cache {
        apart.push(resolve(cache, "the program's cache")?);
    }
    let mut result: Vec<PathBuf> = Vec::new();
    let home = launch.home.map(|home| home.folder.as_str());
    for folder in folders.into_iter().chain(home) {
        let folder = real(folder, "a folder of the layer")?;
        if reserved(&folder) || apart.iter().any(|other| folder.starts_with(other)) {
            continue;
        }
        if saves.starts_with(&folder) {
            return Err(format!(
                "{} holds the game's saves, so Korri cannot put it in the game's layer",
                folder.display()
            ));
        }
        result.push(folder);
    }
    result.sort_by_key(|folder| folder.components().count());
    let mut outer: Vec<PathBuf> = Vec::new();
    for folder in result {
        if !outer.iter().any(|other| folder.starts_with(other)) {
            outer.push(folder);
        }
    }
    Ok(outer)
}

/// Refuse an overlaid folder that holds a mount: the overlay would show the
/// folder below it, which the unit may hide on purpose.
fn no_mount_inside(folders: &[PathBuf]) -> Result<(), String> {
    let table = std::fs::read_to_string("/proc/self/mountinfo")
        .map_err(|error| format!("cannot read the mount table: {error}"))?;
    for line in table.lines() {
        let Some(point) = line.split(' ').nth(4) else {
            continue;
        };
        let point = PathBuf::from(unescape(point));
        if let Some(folder) = folders
            .iter()
            .find(|folder| point.starts_with(folder) && &&point != folder)
        {
            return Err(format!(
                "{} holds a mount, so Korri cannot put it in the game's layer",
                folder.display()
            ));
        }
    }
    Ok(())
}

/// A mount point as the kernel writes it: space, tab, newline and backslash
/// as three octal digits.
fn unescape(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let octal = bytes
            .get(index + 1..index + 4)
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        match (bytes[index], octal) {
            (b'\\', Some(byte)) => {
                out.push(byte);
                index += 4;
            }
            (byte, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Replace the view's runtime folder token with a writable bind of `dir`,
/// when it is the unit's own runtime folder, or drop it. Only options before
/// bubblewrap's `--` are bubblewrap's.
pub(crate) fn expand(arguments: &[OsString], dir: Option<&OsStr>) -> Vec<OsString> {
    let dir = dir.filter(|dir| {
        dir.to_str()
            .and_then(|dir| dir.strip_prefix(RUNTIME_PREFIX))
            .is_some_and(|name| !name.is_empty() && !name.contains('/'))
            && Path::new(dir).is_dir()
    });
    let mut expanded = Vec::with_capacity(arguments.len() + 2);
    let mut options = true;
    for argument in arguments {
        if options && argument == "--" {
            options = false;
        }
        if options && argument == RUNTIME_DIR {
            if let Some(dir) = dir {
                expanded.extend(["--bind".into(), dir.to_owned(), dir.to_owned()]);
            }
            continue;
        }
        expanded.push(argument.clone());
    }
    expanded
}

/// After bubblewrap has ended: let korrid capture what the game wrote in
/// each overlay's upper folder of `arguments`, a view (`layer::share`). A
/// failure is reported, not returned: the capture that follows refuses an
/// entry it cannot read, and the game's own end stays as it was.
pub(crate) fn share_layers(arguments: &[OsString]) {
    let options = arguments.split(|argument| argument == "--").next();
    let overlays = options.into_iter().flat_map(|options| options.windows(2));
    for pair in overlays.filter(|pair| pair[0] == "--overlay") {
        if let Err(error) = layer::share(Path::new(&pair[1])) {
            eprintln!("korrid: cannot open the game's layer to korrid: {error}");
        }
    }
}

/// The XDG folders of a sandboxed launch, unless the plan sets or unsets
/// them.
fn default_env(plan: &mut super::plugin_launch::PluginLaunchOutput, save: &str, cache: &str) {
    for (key, value) in [
        ("XDG_DATA_HOME", save),
        ("XDG_CONFIG_HOME", save),
        ("XDG_CACHE_HOME", cache),
    ] {
        if !plan.env_unset.iter().any(|unset| unset == key) {
            plan.env
                .entry(key.into())
                .or_insert_with(|| value.to_owned());
        }
    }
}

/// After composition: put a sandboxed launch's view in place of the host
/// view korrid wrapped the runner in, or, for a launch without bubblewrap,
/// drop its save binds and the save locations only they bring to the
/// program, with a warning. `wrapped` is the runner argv when it is wrapped;
/// `package` is the runner's plugin folder, for the warning; `home` is the
/// home folder a release program's layer covers (`Home::for_launch`).
pub(crate) fn apply(
    plan: &mut super::plugin_launch::PluginLaunchOutput,
    input: &super::plugin_launch::PluginLaunchInput,
    wrapped: Option<&[String]>,
    package: &Path,
    home: Option<&Home>,
) -> Result<Option<super::typed_settings::LaunchWarning>, String> {
    let release = input.paths.is_some();
    let Some(runner_argv) = wrapped else {
        let bound: Vec<String> = plan
            .sandbox
            .take()
            .map(|sandbox| sandbox.save_binds.into_iter().map(|b| b.key).collect())
            .unwrap_or_default();
        plan.save_locations
            .retain(|location| !bound.contains(&location.key));
        let message = match (release, bound.is_empty()) {
            (true, _) => NO_LAYER,
            (false, false) => UNBOUND,
            (false, true) => return Ok(None),
        };
        return Ok(Some(super::typed_settings::LaunchWarning {
            setting: "sandbox".into(),
            runner_id: input.runner_id.clone(),
            build: package.display().to_string(),
            message: message.into(),
        }));
    };
    // A release program runs in the sandbox unless bubblewrap is off.
    let default = release.then(LaunchSandbox::default);
    let Some(sandbox) = plan.sandbox.clone().or(default) else {
        return Ok(None);
    };
    default_env(plan, &input.save_root, &input.cache_root);
    if release {
        if plan.save_locations.iter().any(|l| l.key == layer::KEY) {
            return Err(format!("the save location key {} is Korri's", layer::KEY));
        }
        let location = layer::location(Path::new(&input.save_root));
        plan.save_locations.push(location);
    }
    plan.sandbox = Some(sandbox.clone());
    let view = view(&Launch::of(input, plan, home), &sandbox)?;
    super::bubblewrap::rewrap(plan, &view, runner_argv)?;
    Ok(None)
}

const UNBOUND: &str = "bubblewrap is off for this launch, so Korri did not mount its save binds; those save locations are not synced";

const NO_LAYER: &str = "bubblewrap is off for this launch, so Korri did not mount the game's layer; what the game writes beside its program is not synced";

const CHANGED: &str = "the sandbox's folders changed between preparation and launch, or a modifier dropped the game under bubblewrap, so Korri did not start the game";

/// In the unit, before the launch of a `wrapped` runner: this launch's view,
/// checked again on this device, and the composed argv must end with the
/// runner under it. `home` is the prepared launch's.
pub(crate) fn check(
    wrapped: bool,
    input: &super::plugin_launch::PluginLaunchInput,
    plan: &super::plugin_launch::PluginLaunchOutput,
    runner_argv: &[String],
    home: Option<&Home>,
) -> Result<Option<Vec<String>>, String> {
    if !wrapped {
        return Ok(None);
    }
    super::bubblewrap::program()?;
    let view = match &plan.sandbox {
        Some(sandbox) => view(&Launch::of(input, plan, home), sandbox)?,
        None => super::bubblewrap::mount_view(),
    };
    let argv: Vec<String> = std::iter::once(plan.command.clone())
        .chain(plan.args.iter().cloned())
        .collect();
    if !super::bubblewrap::holds(&argv, &view, runner_argv) {
        return Err(match plan.sandbox {
            Some(_) => CHANGED.into(),
            None => super::bubblewrap::DROPPED.into(),
        });
    }
    Ok(Some(view))
}

/// In the unit, before bubblewrap starts: refuse a layer over a folder that
/// holds a mount, make saveRoot, the bound save locations, a release
/// program's cache and its layer's folders, which bubblewrap mounts and so
/// need to exist, then start bubblewrap once with this view.
pub(crate) fn probe(
    input: &super::plugin_launch::PluginLaunchInput,
    plan: &super::plugin_launch::PluginLaunchOutput,
    view: &[String],
    home: Option<&Home>,
) -> Result<(), String> {
    if let Some(sandbox) = &plan.sandbox {
        let bound = plan.save_locations.iter().filter(|location| {
            sandbox
                .save_binds
                .iter()
                .any(|bind| bind.key == location.key)
        });
        let cache = input.paths.iter().map(|paths| PathBuf::from(&paths.cache));
        // A release program's layer: an upper and a work folder for each
        // overlaid folder.
        let overlaid = overlaid(&Launch::of(input, plan, home))?;
        no_mount_inside(&overlaid)?;
        let save_root = Path::new(&input.save_root);
        let layer = overlaid.iter().flat_map(|folder| {
            [
                layer::upper(save_root, folder),
                layer::work(save_root, folder),
            ]
        });
        for folder in std::iter::once(save_root.to_owned())
            .chain(bound.map(|l| PathBuf::from(&l.path)))
            .chain(cache)
            .chain(layer)
        {
            std::fs::create_dir_all(folder)
                .map_err(|error| format!("cannot make the save folder for the sandbox: {error}"))?;
        }
    }
    let runtime = if plan.env_unset.iter().any(|key| key == "XDG_RUNTIME_DIR") {
        None
    } else {
        plan.env
            .get("XDG_RUNTIME_DIR")
            .map(OsString::from)
            .or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))
    };
    super::bubblewrap::probe(view, runtime.as_deref())
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
