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
    /// The program's own save folder, as the program sees it.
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
    let mut targets = std::collections::BTreeSet::new();
    let mut target = |path: &str, what: &str| -> Result<(), String> {
        normal(path, what)?;
        let resolved = resolve(Path::new(path))?;
        // A bind over saveRoot, or over a folder that holds it, would hide
        // the person's saves from the program or replace them.
        if resolved.starts_with(&root) || root.starts_with(&resolved) {
            return Err(format!("{what} must be outside saveRoot"));
        }
        if resolved.exists() && !resolved.is_dir() {
            return Err(format!("{what} must be a whole folder"));
        }
        if !targets.insert(resolved) {
            return Err("two binds must not share a path".into());
        }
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

/// The bubblewrap arguments for a validated plan's binds, after the mount
/// view. Save binds are writable; runtime binds are read-only.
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
        arguments.extend(["--bind".into(), location.path.clone(), bind.path.clone()]);
    }
    for bind in runtime_binds {
        arguments.extend(["--ro-bind".into(), bind.source.clone(), bind.path.clone()]);
    }
    arguments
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
    runtime_binds.clear();
    save_locations.retain(|location| !bound.contains(&location.key));
    Some(if bound.is_empty() {
        "bubblewrap is off for this launch, so Korri did not bind the runner's runtime folders; the game may not start".into()
    } else {
        "bubblewrap is off for this launch, so Korri did not bind the runner's save folders; this game's saves are not synced".into()
    })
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
            "two binds must not share a path"
        );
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
            warning.ends_with("this game's saves are not synced"),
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
