//! ADR 0117: the host runs the services, ports and account sign-in of the
//! product plugin folders.
use super::Host;
use crate::folders;
use crate::plugin_admin::PluginRefusal as Refusal;
use std::collections::BTreeSet;

impl Host {
    /// The ids the product plugin folders supply.
    pub(super) fn folder_ids(&self) -> BTreeSet<String> {
        folders::supplied_ids(&self.paths.folders, self.owner_uid)
    }

    pub(super) fn folder_supplies(&self, id: &str) -> bool {
        self.folder_ids().contains(id)
    }

    /// Runs one folder's units and opens its ports, in place of whatever its
    /// id ran before. Unchanged running units stay as they are.
    pub fn folder_start(&self, name: &str) -> Result<(), Refusal> {
        let folder = folders::read(&self.paths.folders, name, self.owner_uid)
            .map_err(|error| format!("{name}: {error}"))?;
        self.units
            .start_folder(&folder)
            .map_err(|error| format!("{}: {error}", folder.id).into())
    }

    /// Stops one folder's units and closes its ports. Its state stays.
    pub fn folder_stop(&self, name: &str) -> Result<(), Refusal> {
        let id = folders::recorded_id(&self.paths.folders, name, self.owner_uid)?;
        self.units
            .stop(&id, false)
            .map_err(|error| format!("{id}: {error}").into())
    }

    /// Starts every folder at boot and after a change. One folder that fails
    /// is reported and never keeps the others from starting.
    pub fn restore_folders(&self) -> Result<(), Refusal> {
        let mut errors = Vec::new();
        for name in folders::names(&self.paths.folders, self.owner_uid)? {
            if let Err(error) = self.folder_start(&name) {
                eprintln!("korri-plugin: plugin folder {name} not started: {error}");
                errors.push(error.to_string());
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; ").into())
        }
    }
}
