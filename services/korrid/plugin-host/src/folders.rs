//! ADR 0117: the product plugin folders under `/var/lib/korri-plugins`, as
//! the root plugin host runs them: their services (unit files of their own
//! programs), ports and account sign-in. The host reads each folder itself,
//! with the code korrid uses (`plugin_folder.rs`). A folder runs with full
//! trust: nothing is approved and no unit is validated.
use crate::{firewall::Ports, plugin_folder, plugin_references::AccountDeclaration};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// One product plugin folder, read and evaluated.
#[derive(Clone, Debug)]
pub struct Folder {
    pub id: String,
    /// Each `<program>/<path key>` as its file on this device.
    pub files: BTreeMap<String, PathBuf>,
    /// The declared services in order: each unit's name and its file.
    pub services: Vec<(String, PathBuf)>,
    pub ports: Ports,
    pub account: Option<AccountDeclaration>,
}

/// The plugin id a folder's namespace record names, read without evaluating
/// the folder: a folder with a namespace supplies that id, also when the rest
/// of it is broken, so the host never runs a package's units in its place.
pub fn recorded_id(root: &Path, name: &str, owner: u32) -> Result<String, String> {
    let folder = root.join(name);
    plugin_folder::protected_directory(&folder, owner)?;
    let id = format!(
        "{}:{name}",
        plugin_folder::recorded_namespace(&folder, owner)?
    );
    crate::declaration::validate_id(&id)?;
    if id.starts_with("@dev:") {
        return Err(format!(
            "{id}: the @dev namespace is for development folders"
        ));
    }
    Ok(id)
}

/// The folder names under `root`, sorted. A missing root is none.
pub fn names(root: &Path, owner: u32) -> Result<Vec<String>, String> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", root.display())),
    };
    plugin_folder::protected_directory(root, owner)?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "plugin folder names must be UTF-8".to_owned())?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}

/// The ids that folders supply, by their namespace records. A folder without
/// a readable record supplies nothing.
pub fn supplied_ids(root: &Path, owner: u32) -> BTreeSet<String> {
    names(root, owner)
        .unwrap_or_default()
        .iter()
        .filter_map(|name| recorded_id(root, name, owner).ok())
        .collect()
}

/// Reads and evaluates one folder: its id, files, services, ports and
/// account.
pub fn read(root: &Path, name: &str, owner: u32) -> Result<Folder, String> {
    let id = recorded_id(root, name, owner)?;
    let folder = root.join(name);
    let source = folder.join(plugin_folder::SOURCE_FOLDER);
    plugin_folder::protected_directory(&source, owner)?;
    let sources = plugin_folder::sources(&source, owner)?;
    let resolved = plugin_folder::programs(&folder.join(plugin_folder::PROGRAMS_FILE), owner)?;
    let snapshot = crate::script::source::SourceSnapshot::package_plugin(
        &source,
        plugin_folder::ENTRY,
        &sources,
    )?;
    let json = crate::script::eval_plugin_snapshot(&snapshot)?;
    let declaration: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    if declaration["name"].as_str() != Some(name) {
        return Err(format!("{id}: plugin.ts must export name = \"{name}\""));
    }
    let files = plugin_folder::files(&id, declared_paths(&declaration)?, &resolved)?;
    let named: Vec<String> = serde_json::from_value(
        declaration
            .get("services")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([])),
    )
    .map_err(|e| format!("services: {e}"))?;
    let mut services = Vec::new();
    let mut units = BTreeSet::new();
    for service in &named {
        let (unit, file) = crate::plugin_references::service_unit(service, &files)?
            .ok_or_else(|| format!("service {service} must be <program>/<path key>"))?;
        if !units.insert(unit.clone()) {
            return Err(format!("service unit {unit} is named twice"));
        }
        services.push((unit, file));
    }
    let ports: Ports = match declaration.get("ports") {
        Some(ports) => serde_json::from_value(ports.clone()).map_err(|e| format!("ports: {e}"))?,
        None => Ports::default(),
    };
    ports.validate()?;
    let account = crate::plugin_references::account(&declaration, &files)?;
    Ok(Folder {
        id,
        files,
        services,
        ports,
        account,
    })
}

/// Each declared program's paths, as written: korrid checks their shape when
/// it admits the folder, and a path that is not in the build fails here when
/// the host reads its unit file.
fn declared_paths(
    declaration: &serde_json::Value,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, String> {
    let Some(programs) = declaration.get("programs").and_then(|p| p.as_object()) else {
        return Ok(BTreeMap::new());
    };
    programs
        .iter()
        .map(|(name, program)| {
            let paths = serde_json::from_value(
                program
                    .get("paths")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({})),
            )
            .map_err(|e| format!("program {name}: paths: {e}"))?;
            Ok((name.clone(), paths))
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    pub(crate) fn owner() -> u32 {
        unsafe { libc::geteuid() }
    }

    pub(crate) fn root() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
        root
    }

    /// A folder whose one program is `build`, a real directory standing in
    /// for its Nix build.
    pub(crate) fn write(root: &Path, name: &str, source: &str, build: &Path) {
        let folder = root.join(name);
        let plugin = folder.join("plugin");
        fs::create_dir_all(&plugin).unwrap();
        for dir in [&folder, &plugin] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(plugin.join("plugin.ts"), source).unwrap();
        fs::write(folder.join("namespace"), "@korri\n").unwrap();
        fs::write(
            folder.join("programs.json"),
            serde_json::json!({ "net": { "nix": build } }).to_string(),
        )
        .unwrap();
    }

    pub(crate) const NET: &str = "export const name = 'net'\n\
        export const programs = { net: { nix: { flake: 'path:/x#net' }, paths: {\n\
          daemon: 'bin/netd', unit: 'lib/netd.service', account: 'bin/net-account' } } }\n\
        export const services = ['net/unit']\n\
        export const ports = { allowedUDPPorts: [41641] }\n\
        export const account = { title: 'Net', program: 'net/account' }\n\
        export const runners = {}";

    #[test]
    fn a_folder_names_its_services_ports_and_account_by_program_path() {
        let root = root();
        let build = PathBuf::from("/nix/store/abc-net");
        write(root.path(), "net", NET, &build);
        let folder = read(root.path(), "net", owner()).unwrap();
        assert_eq!(folder.id, "@korri:net");
        assert_eq!(
            folder.services,
            [("netd.service".to_owned(), build.join("lib/netd.service"))]
        );
        assert_eq!(folder.ports.allowed_udp_ports, [41641]);
        assert_eq!(folder.account.unwrap().program, "net/account");
        assert_eq!(folder.files["net/daemon"], build.join("bin/netd"));
        assert_eq!(
            supplied_ids(root.path(), owner()),
            BTreeSet::from(["@korri:net".to_owned()])
        );
    }

    #[test]
    fn a_broken_folder_still_supplies_its_recorded_id() {
        let root = root();
        write(
            root.path(),
            "net",
            "export const name = 'other'",
            Path::new("/nix/store/a"),
        );
        let error = read(root.path(), "net", owner()).unwrap_err();
        assert!(error.contains("must export name"), "{error}");
        assert!(supplied_ids(root.path(), owner()).contains("@korri:net"));
        assert!(supplied_ids(&root.path().join("missing"), owner()).is_empty());
    }

    #[test]
    fn a_service_must_be_a_unit_file_of_the_folders_program() {
        let root = root();
        let source = NET.replace("['net/unit']", "['net/daemon']");
        write(root.path(), "net", &source, Path::new("/nix/store/a"));
        let error = read(root.path(), "net", owner()).unwrap_err();
        assert!(error.contains("must be a unit file"), "{error}");
    }
}
