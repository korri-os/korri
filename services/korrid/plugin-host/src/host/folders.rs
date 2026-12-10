//! ADR 0117: the host runs the services, ports and account sign-in of the
//! product plugin folders, and a folder wins over a package with the same id
//! (ADR 0107): the package's native effects below are left out while a folder
//! supplies its id, so disabling or removing the package never stops the
//! folder's units or deletes its state.
use super::Host;
use crate::plugin_admin::PluginRefusal as Refusal;
use crate::{folders, package::Report};
use std::collections::BTreeSet;

impl Host {
    /// The ids the product plugin folders supply.
    fn folder_ids(&self) -> BTreeSet<String> {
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

    pub(super) fn units_owned(&self, id: &str) -> Result<bool, Refusal> {
        if self.folder_supplies(id) {
            return Ok(false);
        }
        #[cfg(test)]
        if let Some(runtime) = &self.test_runtime {
            return Ok(runtime.owned.borrow().contains(id));
        }
        self.units.has_owned_units(id).map_err(Refusal::from)
    }

    pub(super) fn units_stop(&self, id: &str, purge: bool) -> Result<(), Refusal> {
        if self.folder_supplies(id) {
            return Ok(());
        }
        #[cfg(test)]
        if let Some(runtime) = &self.test_runtime {
            runtime
                .events
                .borrow_mut()
                .push(format!("stop:{id}:{purge}"));
            // Model retained runtime ownership, not just whether a daemon is
            // running. Failed ExecStopPost may need its required daemon too.
            let target = runtime
                .owned_packages
                .borrow()
                .get(id)
                .cloned()
                .or_else(|| self.receipt(id).ok().flatten().map(|r| r.package));
            if let Some(target) = target {
                for (parent, path) in runtime.owned_packages.borrow().iter() {
                    if parent == id {
                        continue;
                    }
                    let order = crate::dependencies::dependency_order_with::<Refusal>(
                        [path.clone()],
                        |path| self.selection_requires(path),
                    )
                    .unwrap();
                    if order.contains(&target) {
                        runtime
                            .unsafe_stops
                            .borrow_mut()
                            .push(format!("stop:{id} while {parent} owns effects"));
                    }
                }
            }
            if runtime.fail_stop.borrow().as_deref() == Some(id) {
                return Err(format!("injected stop failure for {id}").into());
            }
            runtime.running.borrow_mut().remove(id);
            runtime.owned.borrow_mut().remove(id);
            runtime.owned_packages.borrow_mut().remove(id);
            return Ok(());
        }
        self.units.stop(id, purge).map_err(Refusal::from)
    }

    pub(super) fn units_start(&self, report: &Report) -> Result<(), Refusal> {
        if self.folder_supplies(&report.id) {
            return Ok(());
        }
        #[cfg(test)]
        if let Some(runtime) = &self.test_runtime {
            runtime
                .events
                .borrow_mut()
                .push(format!("start:{}", report.id));
            if runtime.fail_start.borrow().as_deref() == Some(report.id.as_str())
                || runtime.fail_start_package.borrow().as_deref() == Some(report.package.as_path())
            {
                return Err(format!("injected start failure for {}", report.id).into());
            }
            runtime.running.borrow_mut().insert(report.id.clone());
            runtime.owned.borrow_mut().insert(report.id.clone());
            runtime
                .owned_packages
                .borrow_mut()
                .insert(report.id.clone(), report.package.clone());
            return Ok(());
        }
        self.units.start(report).map_err(Refusal::from)
    }

    pub(super) fn units_start_all(&self, reports: &[&Report]) -> Vec<Result<(), Refusal>> {
        #[cfg(test)]
        if let Some(runtime) = &self.test_runtime {
            let ids: Vec<&str> = reports.iter().map(|report| report.id.as_str()).collect();
            runtime
                .events
                .borrow_mut()
                .push(format!("start-batch:{}", ids.join(",")));
            return reports
                .iter()
                .map(|report| self.units_start(report))
                .collect();
        }
        let supplied = self.folder_ids();
        let packages: Vec<&Report> = reports
            .iter()
            .copied()
            .filter(|report| !supplied.contains(&report.id))
            .collect();
        let mut started = self.units.start_all(&packages).into_iter();
        reports
            .iter()
            .map(|report| match supplied.contains(&report.id) {
                true => Ok(()),
                false => started.next().unwrap_or(Ok(())).map_err(Refusal::from),
            })
            .collect()
    }

    pub(super) fn units_matches_running(&self, report: &Report) -> Result<bool, Refusal> {
        if self.folder_supplies(&report.id) {
            return Ok(true);
        }
        #[cfg(test)]
        if let Some(runtime) = &self.test_runtime {
            return Ok(runtime.running.borrow().contains(&report.id));
        }
        self.units.matches_running(report).map_err(Refusal::from)
    }

    pub(super) fn firewall_apply(&self, report: &Report) -> Result<(), Refusal> {
        if self.folder_supplies(&report.id) {
            return Ok(());
        }
        #[cfg(test)]
        if self.test_runtime.is_some() {
            return Ok(());
        }
        self.units
            .firewall
            .apply(&report.id, &report.ports)
            .map_err(Refusal::from)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        cleanup_program, cold_boot, install, permitted_policy, report, runtime,
    };
    use super::Host;
    use std::fs;

    #[test]
    fn a_folder_with_a_packages_id_keeps_the_package_from_its_units() {
        let root = tempfile::tempdir().unwrap();
        let nix = cleanup_program(root.path(), "exit 0");
        let ssh = report("@test:ssh", "ssh-package");
        let clock = report("@test:clock", "clock-package");
        let runtime = runtime(&[ssh.clone(), clock.clone()]);
        let host = Host::for_test(root.path(), nix, permitted_policy(), runtime.clone()).unwrap();
        for selected in [&ssh, &clock] {
            install(&host, selected.clone());
            host.set_enabled(&selected.id, true).unwrap();
        }
        // The folder records its namespace: it supplies @test:ssh.
        let folder = root.path().join("folders/ssh");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("namespace"), "@test\n").unwrap();
        cold_boot(&runtime);
        runtime.events.borrow_mut().clear();

        host.restore_all().unwrap();
        host.set_enabled(&ssh.id, false).unwrap();
        host.remove(&ssh.id, true).unwrap();

        let events = runtime.events.borrow().clone();
        assert!(
            events.contains(&"start:@test:clock".to_owned()),
            "{events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| event.starts_with("start:@test:ssh")
                    || event.starts_with("stop:@test:ssh")),
            "{events:?}"
        );
    }
}
