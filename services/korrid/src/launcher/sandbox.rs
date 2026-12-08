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
//!   cacheRoot, when it exists; the game folder (`game_folder`); a release
//!   program's cache folder (ADR 0100, `PluginLaunchInput.paths.cache`); and
//!   the unit's runtime folder, when `XDG_RUNTIME_DIR` names it.
//! - `XDG_DATA_HOME` and `XDG_CONFIG_HOME` are saveRoot and `XDG_CACHE_HOME`
//!   is cacheRoot, unless the plan sets or unsets them.
//! - A save bind mounts one save location at the folder inside the game
//!   folder where the program expects it.
//!
//! The binds are bubblewrap's own. Korri's bubblewrap opens the folders above
//! a bind's target with `O_PATH`, so the game user needs only to pass through
//! them (`/var/lib/korri` is `--x` for it, issue #660; upstream commit
//! c336e929, `bubblewrap.nix`).
use crate::saves::types::SaveLocation;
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
    pub cwd: Option<&'a str>,
    pub save_locations: &'a [SaveLocation],
    /// ADR 0100: a release program's cache folder.
    pub game_cache: Option<&'a str>,
}

impl<'a> Launch<'a> {
    pub(crate) fn of(
        input: &'a super::plugin_launch::PluginLaunchInput,
        plan: &'a super::plugin_launch::PluginLaunchOutput,
    ) -> Self {
        Self {
            account_root: &input.account_root,
            save_root: &input.save_root,
            cache_root: &input.cache_root,
            cwd: plan.cwd.as_deref(),
            save_locations: &plan.save_locations,
            game_cache: input.paths.as_ref().map(|paths| paths.cache.as_str()),
        }
    }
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
    if RESERVED.iter().any(|reserved| result.starts_with(reserved)) {
        return Err(format!(
            "{what} must not be under /nix/store, /proc, /dev or /sys"
        ));
    }
    Ok(result)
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
    // Outer folders first, so a folder inside another stays bound over it.
    let mut writable = vec![("--bind", saves.clone()), ("--bind-try", cache)];
    writable.extend(game.clone().map(|game| ("--bind", game)));
    if let Some(cache) = launch.game_cache {
        let cache = resolve(cache, "the game's cache folder")?;
        let account = resolve(launch.account_root, "accountRoot")?;
        let all_saves = saves.parent().unwrap_or(&saves);
        if !cache.starts_with(&account) || cache == account || cache.starts_with(all_saves) {
            return Err(
                "the game's cache folder must be inside accountRoot and apart from the saves"
                    .into(),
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
/// `package` is the runner's plugin folder, for the warning.
pub(crate) fn apply(
    plan: &mut super::plugin_launch::PluginLaunchOutput,
    input: &super::plugin_launch::PluginLaunchInput,
    wrapped: Option<&[String]>,
    package: &Path,
) -> Result<Option<super::typed_settings::LaunchWarning>, String> {
    let Some(sandbox) = plan.sandbox.clone() else {
        return Ok(None);
    };
    let Some(runner_argv) = wrapped else {
        let bound: Vec<&str> = sandbox.save_binds.iter().map(|b| b.key.as_str()).collect();
        plan.save_locations
            .retain(|location| !bound.contains(&location.key.as_str()));
        plan.sandbox = None;
        return Ok(
            (!bound.is_empty()).then(|| super::typed_settings::LaunchWarning {
                setting: "sandbox".into(),
                runner_id: input.runner_id.clone(),
                build: package.display().to_string(),
                message: UNBOUND.into(),
            }),
        );
    };
    default_env(plan, &input.save_root, &input.cache_root);
    let view = view(&Launch::of(input, plan), &sandbox)?;
    super::bubblewrap::rewrap(plan, &view, runner_argv)?;
    Ok(None)
}

const UNBOUND: &str = "bubblewrap is off for this launch, so Korri did not mount its save binds; those save locations are not synced";

const CHANGED: &str = "the sandbox's folders changed between preparation and launch, or a modifier dropped the game under bubblewrap, so Korri did not start the game";

/// In the unit, before the launch of a `wrapped` runner: this launch's view,
/// checked again on this device, and the composed argv must end with the
/// runner under it.
pub(crate) fn check(
    wrapped: bool,
    input: &super::plugin_launch::PluginLaunchInput,
    plan: &super::plugin_launch::PluginLaunchOutput,
    runner_argv: &[String],
) -> Result<Option<Vec<String>>, String> {
    if !wrapped {
        return Ok(None);
    }
    super::bubblewrap::program()?;
    let view = match &plan.sandbox {
        Some(sandbox) => view(&Launch::of(input, plan), sandbox)?,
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

/// In the unit, before bubblewrap starts: make saveRoot, the bound save
/// locations and a release program's cache folder, which bubblewrap binds
/// and so need to exist, then start
/// bubblewrap once with this view.
pub(crate) fn probe(
    input: &super::plugin_launch::PluginLaunchInput,
    plan: &super::plugin_launch::PluginLaunchOutput,
    view: &[String],
) -> Result<(), String> {
    if let Some(sandbox) = &plan.sandbox {
        let bound = plan.save_locations.iter().filter(|location| {
            sandbox
                .save_binds
                .iter()
                .any(|bind| bind.key == location.key)
        });
        let cache = input.paths.iter().map(|paths| &paths.cache);
        for folder in std::iter::once(&input.save_root)
            .chain(bound.map(|l| &l.path))
            .chain(cache)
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
