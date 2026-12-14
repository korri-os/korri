//! #680, ADR 0117: a receipt this host cannot read never stops the restore.
use super::{Host, Receipt, RestorePlan};
use std::path::PathBuf;

impl Host {
    /// True when the restore's stop pass must leave this plugin out: the
    /// host cannot load its package (for example an old manifest with
    /// `hosts` or with derived ids), so it cannot stop or clean it up. As in
    /// restore, nothing of it is stopped or released, and the pass goes on.
    pub(super) fn leave_out_of_stop(&self, receipt: &Receipt, plan: &RestorePlan) -> bool {
        let Some(Err(why)) = &plan.report else {
            return false;
        };
        eprintln!("korri-plugin: stop left out {}: {why}", receipt.id);
        true
    }

    /// Takes out of `receipts` each one whose required plugins cannot be
    /// read, and each one that requires a plugin taken out: its id, its
    /// package and why.
    pub(super) fn leave_out_unreadable(
        &self,
        receipts: &mut Vec<Receipt>,
        released: &std::collections::BTreeSet<PathBuf>,
    ) -> Vec<(String, PathBuf, String)> {
        let mut left_out: Vec<(String, PathBuf, String)> = Vec::new();
        let mut gone = std::collections::BTreeSet::new();
        loop {
            let before = left_out.len();
            receipts.retain(|receipt| {
                if released.contains(&receipt.package) {
                    return true;
                }
                let why = match self.runtime_requires(receipt) {
                    Err(error) => error.to_string(),
                    Ok(requires) => match requires.iter().find(|path| gone.contains(*path)) {
                        Some(path) => format!("it requires {}, which was left out", path.display()),
                        None => return true,
                    },
                };
                gone.insert(receipt.package.clone());
                left_out.push((receipt.id.clone(), receipt.package.clone(), why));
                false
            });
            if left_out.len() == before {
                return left_out;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        cleanup_program, cold_boot, install, permitted_policy, published, report, runtime,
    };
    use super::Host;

    #[test]
    fn an_unreadable_receipt_is_left_out_and_never_stops_the_restore() {
        // #680, ADR 0117: an old package whose manifest this host refuses
        // (here: no report for it) leaves out that plugin and the one that
        // requires it; the independent plugin still starts.
        let root = tempfile::tempdir().unwrap();
        let nix = cleanup_program(root.path(), "exit 0");
        let clock = report("@test:clock", "clock-unreadable");
        let old = report("@test:old", "old-unreadable");
        let mut user = report("@test:user", "user-unreadable");
        user.requires = vec![old.package.clone()];
        let runtime = runtime(&[clock.clone(), old.clone(), user.clone()]);
        let host = Host::for_test(root.path(), nix, permitted_policy(), runtime.clone()).unwrap();
        for selected in [&clock, &old, &user] {
            install(&host, selected.clone());
        }
        host.set_enabled(&clock.id, true).unwrap();
        cold_boot(&runtime);
        runtime.reports.borrow_mut().remove(&old.package);
        runtime.events.borrow_mut().clear();

        host.restore_all().unwrap();

        let events = runtime.events.borrow();
        assert!(
            events
                .iter()
                .any(|event| event.starts_with("start-batch:") && event.contains("@test:clock")),
            "{events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| event.contains("@test:old") || event.contains("@test:user")),
            "{events:?}"
        );
        assert_eq!(published(&host).1, ["@test:clock"]);
    }

    #[test]
    fn an_enabled_unreadable_receipt_never_refuses_the_stop_of_another() {
        // tabs6, 2026-12-14: the enabled @korri:pico8 package carried `hosts`.
        // Restore left it out, but every other plugin's stop check read it
        // again and failed, so the host refused to start.
        let root = tempfile::tempdir().unwrap();
        let nix = cleanup_program(root.path(), "exit 0");
        let clock = report("@test:clock", "clock-enabled-unreadable");
        let old = report("@test:old", "old-enabled-unreadable");
        let runtime = runtime(&[clock.clone(), old.clone()]);
        let host = Host::for_test(root.path(), nix, permitted_policy(), runtime.clone()).unwrap();
        for selected in [&clock, &old] {
            install(&host, selected.clone());
            host.set_enabled(&selected.id, true).unwrap();
        }
        cold_boot(&runtime);
        runtime.reports.borrow_mut().remove(&old.package);
        runtime.events.borrow_mut().clear();

        host.restore_all().unwrap();

        let events = runtime.events.borrow();
        assert!(
            events
                .iter()
                .any(|event| event.starts_with("start-batch:") && event.contains("@test:clock")),
            "{events:?}"
        );
        assert!(
            !events.iter().any(|event| event.contains("@test:old")),
            "{events:?}"
        );
        assert_eq!(published(&host).1, ["@test:clock"]);
    }

    #[test]
    fn a_package_the_host_cannot_load_is_left_out_of_the_stop_pass() {
        // tabs6, 2026-12-14: old catalog packages whose required plugins still
        // read but whose manifests no longer load (`id is derived`). Their
        // stop failed and refused the whole host start.
        let root = tempfile::tempdir().unwrap();
        let nix = cleanup_program(root.path(), "exit 0");
        let clock = report("@test:clock", "clock-unloadable");
        let old = report("@test:old", "old-unloadable");
        let runtime = runtime(&[clock.clone(), old.clone()]);
        let host = Host::for_test(root.path(), nix, permitted_policy(), runtime.clone()).unwrap();
        for selected in [&clock, &old] {
            install(&host, selected.clone());
            host.set_enabled(&selected.id, true).unwrap();
        }
        cold_boot(&runtime);
        runtime.unloadable.borrow_mut().insert(
            old.package.clone(),
            "control openMenu: id is derived; remove it".into(),
        );
        runtime.events.borrow_mut().clear();

        host.restore_all().unwrap();

        let events = runtime.events.borrow();
        assert!(
            events
                .iter()
                .any(|event| event.starts_with("start-batch:") && event.contains("@test:clock")),
            "{events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| event.starts_with("stop:@test:old")
                    || (event.starts_with("start-batch:") && event.contains("@test:old"))),
            "{events:?}"
        );
        assert_eq!(published(&host).1, ["@test:clock"]);
    }
}
