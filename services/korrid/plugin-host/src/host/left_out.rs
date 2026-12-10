//! #680, ADR 0117: a receipt this host cannot read never stops the restore.
use super::{Host, Receipt};
use std::path::PathBuf;

impl Host {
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
}
