use crate::{process, storage};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::PathBuf, time::Duration};

mod folder;
pub use folder::substitute;

/// The systemd name of a plugin's own unit folder and state: a hash of its
/// id, so no plugin can name another's units.
pub fn unit_name(id: &str) -> String {
    format!(
        "korri-plugin-{}",
        hex::encode(Sha256::digest(id.as_bytes()))
    )
}

pub struct Units {
    pub systemctl: PathBuf,
    pub unit_directory: PathBuf,
    pub ownership_directory: PathBuf,
    pub firewall: crate::firewall::Firewall,
}

/// One unit the host writes for a plugin: its source and the host's policy
/// drop-in, which starts with the owner marker.
#[derive(Clone, Debug)]
struct ManagedUnit {
    name: String,
    source: String,
    policy: String,
    /// A service template (`name@.service`) runs only as instances that its
    /// socket starts: it is written and removed with the plugin, but never
    /// loaded, started, upheld or checked for activity by name.
    template: bool,
}

impl ManagedUnit {
    fn upheld(&self) -> bool {
        !self.template
    }
}

// org.freedesktop.systemd1.Service.ExecStopPost, from systemd's D-Bus treaty.
type ExecStatus = (String, Vec<String>, bool, u64, u64, u64, u64, u32, i32, i32);

impl Units {
    fn discard_after(&self, id: &str, units: &[ManagedUnit], error: String) -> String {
        match self.discard_written(id, units) {
            Ok(()) => error,
            Err(cleanup) => format!("{error}; staged-unit cleanup failed: {cleanup}"),
        }
    }

    fn cleanup_failed(&self, id: &str, error: String) -> String {
        match self.stop(id, false) {
            Ok(()) => error,
            Err(cleanup) => format!("{error}; activation cleanup failed: {cleanup}"),
        }
    }

    fn activate(
        &self,
        id: &str,
        ports: &crate::firewall::Ports,
        units: &[ManagedUnit],
    ) -> Result<(), String> {
        let connection = zbus::blocking::connection::Builder::system()
            .map_err(|e| e.to_string())?
            .method_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        let manager = zbus::blocking::Proxy::new(
            &connection,
            "org.freedesktop.systemd1",
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
        )
        .map_err(|e| e.to_string())?;
        for unit in units.iter().filter(|unit| unit.upheld()) {
            let object: zbus::zvariant::OwnedObjectPath = manager
                .call("LoadUnit", &unit.name)
                .map_err(|e| e.to_string())?;
            self.require_loaded_fragment(&connection, object.as_str(), &unit.name)?;
            manager
                .call::<_, _, ()>("RefUnit", &unit.name)
                .map_err(|e| e.to_string())?;
            manager
                .call::<_, _, ()>("ResetFailedUnit", &unit.name)
                .map_err(|e| e.to_string())?;
        }
        let mut start = vec!["start".to_owned()];
        start.extend(
            units
                .iter()
                .filter(|unit| unit.upheld())
                .map(|unit| unit.name.clone()),
        );
        self.checked(start)?;
        for unit in units.iter().filter(|unit| unit.upheld()) {
            self.checked(["is-active", "--quiet", unit.name.as_str()])?;
        }
        // Do not expose a competing listener while activation is pending.
        // Every selected unit must be active before the host opens ports.
        self.firewall.apply(id, ports)?;
        Ok(())
    }

    fn units_match_running(&self, id: &str, units: &[ManagedUnit]) -> Result<bool, String> {
        if units.is_empty() {
            return Ok(true);
        }
        if self.read_owned_units(id)?
            != units
                .iter()
                .map(|unit| unit.name.clone())
                .collect::<Vec<_>>()
        {
            return Ok(false);
        }
        for unit in units {
            if unit.upheld()
                && fs::read_link(self.uphold(&unit.name)).ok() != Some(uphold_target(&unit.name))
            {
                return Ok(false);
            }
            match fs::read_to_string(self.unit_path(&unit.name)) {
                Ok(source) if source == unit.source => {}
                Ok(_) => return Ok(false),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(e.to_string()),
            }
            if fs::read_to_string(self.drop_in(&unit.name)).ok().as_deref()
                != Some(unit.policy.as_str())
            {
                return Ok(false);
            }
            if unit.template {
                continue;
            }
            let fragment =
                self.checked(["show", "--property=FragmentPath", "--value", &unit.name])?;
            if fragment.trim() != self.unit_path(&unit.name).to_string_lossy().as_ref() {
                return Err(format!(
                    "native unit {} is shadowed by a host unit",
                    unit.name
                ));
            }
            if !process::run(
                &self.systemctl,
                ["is-active", "--quiet", unit.name.as_str()],
                Duration::from_secs(10),
            )?
            .success
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn stop(&self, id: &str, purge: bool) -> Result<(), String> {
        let firewall = self.firewall.remove(id);
        let service = self.stop_service(id, purge);
        match (firewall, service) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(a), Err(b)) => Err(format!("{a}; {b}")),
            (Err(error), _) | (_, Err(error)) => Err(error),
        }
    }

    fn stop_service(&self, id: &str, purge: bool) -> Result<(), String> {
        let units = self.read_owned_units(id)?;
        if units.is_empty() {
            return Ok(());
        }
        for unit in &units {
            self.require_owned_unit(id, unit)?;
        }
        // Keep manager references while stopping. Otherwise systemd can unload
        // an inactive service before its cleanup exit status is read.
        let connection = zbus::blocking::connection::Builder::system()
            .map_err(|e| e.to_string())?
            .method_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        let manager = zbus::blocking::Proxy::new(
            &connection,
            "org.freedesktop.systemd1",
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
        )
        .map_err(|e| e.to_string())?;
        let mut objects = Vec::new();
        for unit in units.iter().filter(|unit| !is_template(unit)) {
            manager
                .call::<_, _, ()>("RefUnit", unit)
                .map_err(|e| e.to_string())?;
            let object: zbus::zvariant::OwnedObjectPath =
                manager.call("GetUnit", unit).map_err(|e| e.to_string())?;
            self.require_loaded_fragment(&connection, object.as_str(), unit)?;
            objects.push((unit, object));
        }
        // Block concurrent settings-change restarts as well as automatic
        // starts. The barrier stays loaded until the stopped unit is removed;
        // enabled staging replaces the policy and clears it.
        for unit in &units {
            self.refuse_manual_start(unit)?;
            self.remove_uphold(unit)?;
        }
        self.checked(["daemon-reload"])?;
        // A template stops as the pattern of its running instances.
        let mut stop = vec!["stop".to_owned()];
        stop.extend(
            units
                .iter()
                .map(|unit| match unit.strip_suffix("@.service") {
                    Some(base) => format!("{base}@*.service"),
                    None => unit.clone(),
                }),
        );
        self.checked(stop)?;
        for (unit, object) in &objects {
            if !unit.ends_with(".service") {
                continue;
            }
            let service = zbus::blocking::Proxy::new(
                &connection,
                "org.freedesktop.systemd1",
                object.as_str(),
                "org.freedesktop.systemd1.Service",
            )
            .map_err(|e| e.to_string())?;
            let cleanup: Vec<ExecStatus> = service
                .get_property("ExecStopPost")
                .map_err(|e| e.to_string())?;
            let main_started: u64 = service
                .get_property("ExecMainStartTimestampMonotonic")
                .map_err(|e| e.to_string())?;
            // A staged unit may never have started. Only that case can omit
            // cleanup. A daemon that ran must have a successful cleanup result.
            if cleanup.iter().any(|command| {
                let never_ran =
                    main_started == 0 && command.3 == 0 && command.4 == 0 && command.7 == 0;
                !never_ran && (command.8 != libc::CLD_EXITED || command.9 != 0)
            }) {
                return Err(format!(
                    "{unit} cleanup did not succeed; keep the plugin installed"
                ));
            }
        }
        if purge {
            for unit in units
                .iter()
                .filter(|unit| unit.ends_with(".service") && !is_template(unit))
            {
                self.checked(["clean", "--what=state", unit.as_str()])?;
            }
        }
        for unit in &units {
            storage::remove(&self.unit_path(unit))?;
            self.remove_drop_in(unit)?;
        }
        storage::remove(&self.ownership_path(id))?;
        self.checked(["daemon-reload"])?;
        Ok(())
    }

    fn write(&self, id: &str, units: &[ManagedUnit]) -> Result<(), String> {
        storage::directory(&self.ownership_directory)?;
        for unit in units {
            let runtime_present = path_present(&self.unit_path(&unit.name))?
                || path_present(&self.drop_in(&unit.name))?
                || path_present(&self.uphold(&unit.name))?;
            if runtime_present {
                self.require_owned_unit(id, &unit.name).map_err(|_| {
                    format!(
                        "native unit {} already exists and is not owned by {id}",
                        unit.name
                    )
                })?;
            } else if process::run(
                &self.systemctl,
                ["cat", unit.name.as_str()],
                Duration::from_secs(10),
            )?
            .success
            {
                return Err(format!(
                    "native unit {} conflicts with an existing host unit",
                    unit.name
                ));
            }
        }
        let mut ownership = units
            .iter()
            .map(|unit| unit.name.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        ownership.push('\n');
        storage::write_atomic(&self.ownership_path(id), ownership.as_bytes())?;
        for unit in units {
            let drop_in = self.drop_in(&unit.name);
            storage::directory(drop_in.parent().ok_or("invalid drop-in path")?)?;
            // The host writes policy and ownership before exposing source.
            // Plugin packages cannot ship drop-ins into this directory.
            storage::write_atomic(&drop_in, unit.policy.as_bytes())?;
            storage::write_atomic(&self.unit_path(&unit.name), unit.source.as_bytes())?;
            if unit.upheld() {
                self.write_uphold(&unit.name)?;
            }
        }
        Ok(())
    }

    fn discard_written(&self, id: &str, units: &[ManagedUnit]) -> Result<(), String> {
        let mut errors = Vec::new();
        for unit in units {
            if self.owner_matches(id, &unit.name) {
                if let Err(error) = self.remove_uphold(&unit.name) {
                    errors.push(error);
                }
                if let Err(error) = storage::remove(&self.unit_path(&unit.name)) {
                    errors.push(error);
                }
                if let Err(error) = self.remove_drop_in(&unit.name) {
                    errors.push(error);
                }
            }
        }
        if let Err(error) = storage::remove(&self.ownership_path(id)) {
            errors.push(error);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn require_owned_unit(&self, id: &str, unit: &str) -> Result<(), String> {
        let metadata = fs::symlink_metadata(self.unit_path(unit))
            .map_err(|error| format!("cannot inspect managed unit {unit}: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("managed unit {unit} must be a regular file"));
        }
        if !self.owner_matches(id, unit) {
            return Err(format!("managed unit {unit} has a different owner"));
        }
        Ok(())
    }

    fn owner_matches(&self, id: &str, unit: &str) -> bool {
        fs::read_to_string(self.drop_in(unit))
            .is_ok_and(|policy| policy.starts_with(&owner_marker(id)))
    }

    fn read_owned_units(&self, id: &str) -> Result<Vec<String>, String> {
        let path = self.ownership_path(id);
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("cannot read native unit ownership: {error}")),
        };
        let units = source.lines().map(str::to_owned).collect::<Vec<_>>();
        let unique = units.iter().collect::<BTreeSet<_>>();
        if units.is_empty()
            || units.len() > 64
            || unique.len() != units.len()
            || units.iter().any(|unit| !valid_owned_unit_name(unit))
        {
            return Err("native unit ownership metadata is invalid".into());
        }
        Ok(units)
    }

    fn unit_path(&self, unit: &str) -> PathBuf {
        self.unit_directory.join(unit)
    }

    // systemd's native .upholds directory expresses Enabled intent without
    // modifying either the shipped unit source or korrid's NixOS fragment.
    fn uphold(&self, unit: &str) -> PathBuf {
        self.unit_directory
            .join("korrid.service.upholds")
            .join(unit)
    }

    fn write_uphold(&self, unit: &str) -> Result<(), String> {
        let path = self.uphold(unit);
        let parent = path.parent().ok_or("invalid uphold path")?;
        match fs::create_dir(parent) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if !fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.is_dir()) {
                    return Err("plugin uphold directory must be a real directory".into());
                }
            }
            Err(error) => return Err(error.to_string()),
        }
        let target = uphold_target(unit);
        if path_present(&path)? {
            if fs::read_link(&path).ok().as_ref() != Some(&target) {
                return Err(format!(
                    "plugin uphold relation for {unit} conflicts with a host entry"
                ));
            }
            return Ok(());
        }
        storage::root_link(&path, &target)
    }

    fn remove_uphold(&self, unit: &str) -> Result<(), String> {
        let path = self.uphold(unit);
        if !path_present(&path)? {
            return Ok(());
        }
        if fs::read_link(&path).ok() != Some(uphold_target(unit)) {
            return Err(format!(
                "plugin uphold relation for {unit} conflicts with a host entry"
            ));
        }
        storage::remove(&path)
    }

    fn refuse_manual_start(&self, unit: &str) -> Result<(), String> {
        const BARRIER: &str = "\n[Unit]\nRefuseManualStart=yes\n";
        let path = self.drop_in(unit);
        let mut policy = fs::read_to_string(&path).map_err(|error| error.to_string())?;
        if !policy.ends_with(BARRIER) {
            policy.push_str(BARRIER);
            storage::write_atomic(&path, policy.as_bytes())?;
        }
        Ok(())
    }

    fn drop_in(&self, unit: &str) -> PathBuf {
        self.unit_directory
            .join(format!("{unit}.d"))
            .join("zzzz-korri-policy.conf")
    }

    fn remove_drop_in(&self, unit: &str) -> Result<(), String> {
        let path = self.drop_in(unit);
        storage::remove(&path)?;
        match fs::remove_dir(path.parent().ok_or("invalid drop-in path")?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn ownership_path(&self, id: &str) -> PathBuf {
        self.ownership_directory
            .join(format!("{}.units", unit_name(id)))
    }

    pub fn path(&self, id: &str) -> PathBuf {
        self.unit_directory
            .join(format!("{}.service", unit_name(id)))
    }

    pub fn has_owned_units(&self, id: &str) -> Result<bool, String> {
        Ok(!self.read_owned_units(id)?.is_empty())
    }

    fn require_loaded_fragment(
        &self,
        connection: &zbus::blocking::Connection,
        object: &str,
        unit: &str,
    ) -> Result<(), String> {
        let loaded = zbus::blocking::Proxy::new(
            connection,
            "org.freedesktop.systemd1",
            object,
            "org.freedesktop.systemd1.Unit",
        )
        .map_err(|e| e.to_string())?;
        let fragment: String = loaded
            .get_property("FragmentPath")
            .map_err(|e| e.to_string())?;
        if fragment != self.unit_path(unit).to_string_lossy().as_ref() {
            return Err(format!(
                "native unit {unit} is shadowed by a host unit: {fragment}"
            ));
        }
        Ok(())
    }

    fn checked<I, S>(&self, args: I) -> Result<String, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        process::checked(&self.systemctl, args, Duration::from_secs(75))
    }
}

fn is_template(unit: &str) -> bool {
    unit.ends_with("@.service")
}

fn valid_owned_unit_name(unit: &str) -> bool {
    if let Some(base) = unit.strip_suffix("@.service") {
        return crate::declaration::valid_name(base);
    }
    [".service", ".socket"].iter().any(|suffix| {
        unit.strip_suffix(suffix)
            .is_some_and(crate::declaration::valid_name)
    })
}

/// The user and group korrid's service runs as on every product device
/// (`services/korrid/nixos-module.nix`, `serviceUser` and `serviceGroup`).
/// Only it may connect to a plugin's account socket.
pub const KORRID_USER: &str = "korrid";
pub const KORRID_GROUP: &str = "korrid";
/// The longest one account job runs: a QR sign-in waits up to 15 minutes in
/// korrid, and this bounds a program that does not end with its input.
pub const ACCOUNT_RUNTIME_MAX: &str = "20min";
const ACCOUNT_POLICY: &str = "account-policy-v1: host-generated account sign-in socket for korrid only; the declared program as the plugin's first service's dynamic user, reading its runtime directory and with its approved credentials; no capabilities; Unix sockets only; system-service calls; two connections; bounded runtime";

/// ADR 0089's account socket and its service template, for `id`'s program
/// beside `service_name`: the identity lines, the service's runtime
/// directory name and its credential directives come from the caller.
fn account_pair(
    id: &str,
    service_name: &str,
    identity: &str,
    program: &str,
    runtime_directory: &str,
    credentials: &[String],
) -> Vec<ManagedUnit> {
    let base = crate::plugin_references::account_unit(id);
    let owner = owner_marker(id);
    let policy = format!("{owner}# {ACCOUNT_POLICY}\n");
    let socket = format!(
        "[Unit]\nDescription=Account sign-in for {id}\n\n[Socket]\nListenStream={path}\nSocketUser={KORRID_USER}\nSocketGroup={KORRID_GROUP}\nSocketMode=0600\nAccept=yes\nMaxConnections=2\nRemoveOnStop=yes\n",
        path = crate::plugin_references::account_socket(id).display(),
    );
    let mut template = format!(
        "[Unit]\nDescription=Account sign-in for {id}\nRequisite={service_name}\nAfter={service_name}\n\n[Service]\nType=simple\nExecStart={program}\nStandardInput=socket\nStandardOutput=socket\nStandardError=journal\nRuntimeMaxSec={ACCOUNT_RUNTIME_MAX}\nRestart=no\nKillMode=control-group\nTimeoutStopSec=10\n{identity}Environment=RUNTIME_DIRECTORY=/run/{runtime_directory}\nUMask=0077\nNoNewPrivileges=yes\nProtectSystem=strict\nProtectHome=yes\nPrivateTmp=yes\nPrivateDevices=yes\nDevicePolicy=closed\nProtectKernelTunables=yes\nProtectKernelModules=yes\nProtectKernelLogs=yes\nProtectControlGroups=yes\nProtectProc=invisible\nRestrictSUIDSGID=yes\nRestrictRealtime=yes\nRestrictNamespaces=yes\nLockPersonality=yes\nRestrictAddressFamilies=AF_UNIX\nSystemCallFilter=@system-service\nCapabilityBoundingSet=\nAmbientCapabilities=\n",
    );
    for credential in credentials {
        template.push_str(credential);
        template.push('\n');
    }
    vec![
        ManagedUnit {
            name: format!("{base}.socket"),
            source: socket,
            policy: policy.clone(),
            template: false,
        },
        ManagedUnit {
            name: format!("{base}@.service"),
            source: template,
            policy,
            template: true,
        },
    ]
}

fn uphold_target(unit: &str) -> PathBuf {
    PathBuf::from("..").join(unit)
}

fn owner_marker(id: &str) -> String {
    format!("# korri-plugin-owner: {id}\n")
}

fn path_present(path: &std::path::Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}
