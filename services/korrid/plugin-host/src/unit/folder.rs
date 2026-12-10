//! ADR 0117: a plugin folder's units. Each unit file runs as written, with
//! `{program:<program>/<path key>}` replaced by that file's path. The host
//! adds only the plugin's state and runtime folders, named after the plugin
//! id as before, so a plugin that moves from a package to a folder keeps its
//! state. The account socket and template are ADR 0089's.
use super::{account_pair, owner_marker, ManagedUnit, Units};
use crate::folders::Folder;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const FOLDER_POLICY: &str =
    "folder-v1: ADR 0117 plugin folder; the unit file as written, with full trust; the host adds only the plugin's state and runtime folders";
const TOKEN: &str = "{program:";

/// Replaces each `{program:<program>/<path key>}` in a unit file with the
/// path of that file of the plugin's own programs.
pub fn substitute(text: &str, files: &BTreeMap<String, PathBuf>) -> Result<String, String> {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(TOKEN) {
        output.push_str(&rest[..start]);
        let after = &rest[start + TOKEN.len()..];
        let end = after
            .find('}')
            .ok_or_else(|| format!("{TOKEN} has no closing }}"))?;
        let key = &after[..end];
        let path = files
            .get(key)
            .filter(|_| key.contains('/'))
            .ok_or_else(|| format!("{TOKEN}{key}}} names no path of this plugin's programs"))?;
        output.push_str(path.to_str().ok_or("a program path must be UTF-8")?);
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    Ok(output)
}

/// The units the host writes for `folder`: each declared unit file, read
/// with `read` and substituted, then the account socket and template.
pub(super) fn folder_units(
    folder: &Folder,
    read: impl Fn(&Path) -> Result<String, String>,
) -> Result<Vec<ManagedUnit>, String> {
    let owner = owner_marker(&folder.id);
    let directory = crate::package::unit_name(&folder.id);
    let mut units = Vec::new();
    for (name, file) in &folder.services {
        let source = substitute(&read(file)?, &folder.files)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        let policy = if name.ends_with(".service") {
            format!("{owner}# {FOLDER_POLICY}\n[Service]\nStateDirectory={directory}\nStateDirectoryMode=0700\nRuntimeDirectory={directory}\nRuntimeDirectoryMode=0700\n")
        } else {
            format!("{owner}# {FOLDER_POLICY}\n")
        };
        units.push(ManagedUnit {
            name: name.clone(),
            source,
            policy,
            template: false,
        });
    }
    if let Some(account) = &folder.account {
        let names: Vec<String> = units.iter().map(|unit| unit.name.clone()).collect();
        let service_name = crate::plugin_references::account_service(&names)
            .filter(|name| names.first() == Some(name))
            .ok_or("an account needs the plugin's first service to be a .service unit")?;
        let service = &units[0].source;
        let program = folder.files[&account.program]
            .to_str()
            .ok_or("account program path must be UTF-8")?;
        if program.contains(|c: char| c.is_whitespace() || "%\\\"'$;".contains(c)) {
            return Err("account program must be a plain path".into());
        }
        let credentials: Vec<String> = service_lines(service)
            .filter(|line| {
                line.starts_with("LoadCredential=") || line.starts_with("LoadCredentialEncrypted=")
            })
            .map(str::to_owned)
            .collect();
        let identity = identity(&service_name, service);
        units.extend(account_pair(
            &folder.id,
            &service_name,
            &identity,
            program,
            &directory,
            &credentials,
        ));
    }
    Ok(units)
}

/// The lines of a unit's `[Service]` section, trimmed.
fn service_lines(source: &str) -> impl Iterator<Item = &str> {
    let mut section = "";
    source.lines().filter_map(move |line| {
        let line = line.trim();
        if line.starts_with('[') {
            section = line;
            return None;
        }
        (section == "[Service]").then_some(line)
    })
}

/// The account program runs as its service runs: the same dynamic user, the
/// same named user, or root.
fn identity(service_name: &str, service: &str) -> String {
    let mut dynamic = false;
    let mut user = None;
    for line in service_lines(service) {
        if let Some(value) = line.strip_prefix("DynamicUser=") {
            dynamic = matches!(value.trim(), "yes" | "true" | "on" | "1");
        } else if let Some(value) = line.strip_prefix("User=") {
            user = Some(value.trim().to_owned()).filter(|user| !user.is_empty());
        }
    }
    let base = service_name
        .strip_suffix(".service")
        .unwrap_or(service_name);
    match (dynamic, user) {
        (true, user) => format!(
            "DynamicUser=yes\nUser={}\n",
            user.as_deref().unwrap_or(base)
        ),
        (false, Some(user)) => format!("User={user}\n"),
        (false, None) => String::new(),
    }
}

fn read_unit(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

impl Units {
    /// Runs `folder`'s units and opens its ports, replacing whatever units its
    /// id owned before: a package's, or the folder's previous ones. Unchanged
    /// running units are left alone.
    pub fn start_folder(&self, folder: &Folder) -> Result<(), String> {
        let units = folder_units(folder, read_unit)?;
        if self.units_match_running(&folder.id, &units)? {
            return self.firewall.apply(&folder.id, &folder.ports);
        }
        self.stop(&folder.id, false)?;
        if units.is_empty() {
            return self.firewall.apply(&folder.id, &folder.ports);
        }
        if let Err(error) = self.write(&folder.id, &units) {
            let error = self.discard_after(&folder.id, &units, error);
            return Err(self.cleanup_failed(&folder.id, error));
        }
        self.checked(["daemon-reload"])
            .and_then(|_| self.activate(&folder.id, &folder.ports, &units))
            .map_err(|error| self.cleanup_failed(&folder.id, error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{firewall::Ports, folders::Folder, plugin_references::AccountDeclaration};

    fn folder(account: bool) -> Folder {
        let build = PathBuf::from("/nix/store/abc-net");
        Folder {
            id: "@korri:net".into(),
            files: BTreeMap::from([
                ("net/daemon".into(), build.join("bin/netd")),
                ("net/unit".into(), build.join("lib/netd.service")),
                ("net/socket".into(), build.join("lib/netd.socket")),
                ("net/account".into(), build.join("bin/net-account")),
            ]),
            services: vec![
                ("netd.service".into(), build.join("lib/netd.service")),
                ("netd.socket".into(), build.join("lib/netd.socket")),
            ],
            ports: Ports::default(),
            account: account.then(|| AccountDeclaration {
                title: "Net".into(),
                program: "net/account".into(),
                offer: None,
                logo: None,
            }),
        }
    }

    fn read(path: &Path) -> Result<String, String> {
        Ok(match path.extension().and_then(|e| e.to_str()) {
            Some("service") => "[Unit]\nDescription=Net\n\n[Service]\nDynamicUser=yes\nExecStart={program:net/daemon} --state=${STATE_DIRECTORY}/net.state\nLoadCredentialEncrypted=authkey:net.authkey\n".into(),
            _ => "[Socket]\nListenStream=/run/netd.sock\n".into(),
        })
    }

    #[test]
    fn a_unit_file_runs_as_written_with_its_program_paths() {
        let units = folder_units(&folder(false), read).unwrap();
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].name, "netd.service");
        assert_eq!(
            units[0].source,
            "[Unit]\nDescription=Net\n\n[Service]\nDynamicUser=yes\nExecStart=/nix/store/abc-net/bin/netd --state=${STATE_DIRECTORY}/net.state\nLoadCredentialEncrypted=authkey:net.authkey\n"
        );
        // The host adds the state and runtime folders the plugin id names,
        // and nothing else: no hardening.
        let directory = crate::package::unit_name("@korri:net");
        assert_eq!(
            units[0].policy,
            format!("# korri-plugin-owner: @korri:net\n# {FOLDER_POLICY}\n[Service]\nStateDirectory={directory}\nStateDirectoryMode=0700\nRuntimeDirectory={directory}\nRuntimeDirectoryMode=0700\n")
        );
        assert_eq!(
            units[1].policy,
            format!("# korri-plugin-owner: @korri:net\n# {FOLDER_POLICY}\n")
        );
    }

    #[test]
    fn an_unknown_program_path_token_is_refused_with_its_name() {
        let files = folder(false).files;
        assert_eq!(
            substitute("ExecStart={program:net/missing}", &files).unwrap_err(),
            "{program:net/missing} names no path of this plugin's programs"
        );
        assert!(substitute("ExecStart={program:net/daemon", &files)
            .unwrap_err()
            .contains("no closing"));
        assert_eq!(
            substitute("A={program:net/daemon} B={program:net/account}", &files).unwrap(),
            "A=/nix/store/abc-net/bin/netd B=/nix/store/abc-net/bin/net-account"
        );
    }

    #[test]
    fn an_account_runs_beside_the_first_service_as_its_user_with_its_credentials() {
        let units = folder_units(&folder(true), read).unwrap();
        let base = crate::plugin_references::account_unit("@korri:net");
        assert_eq!(units[2].name, format!("{base}.socket"));
        assert_eq!(units[3].name, format!("{base}@.service"));
        let template = &units[3].source;
        assert!(template.contains("Requisite=netd.service\n"), "{template}");
        assert!(template.contains("ExecStart=/nix/store/abc-net/bin/net-account\n"));
        assert!(
            template.contains("DynamicUser=yes\nUser=netd\n"),
            "{template}"
        );
        assert!(template.contains("LoadCredentialEncrypted=authkey:net.authkey\n"));
        let directory = crate::package::unit_name("@korri:net");
        assert!(template.contains(&format!("RUNTIME_DIRECTORY=/run/{directory}\n")));

        assert_eq!(
            identity("sshd.service", "[Service]\nUser=root\n"),
            "User=root\n"
        );
        assert_eq!(identity("sshd.service", "[Service]\nExecStart=x\n"), "");
        let mut socket_first = folder(true);
        socket_first.services.reverse();
        assert!(folder_units(&socket_first, read)
            .unwrap_err()
            .contains("first service"));
    }
}
