//! Read projections only. Never use a poll snapshot to authorize or launch.
//! Check metadata synchronously: a poll need not wait for a watcher, and
//! cannot miss a change because a watch was lost or a root was absent.
use super::{log_changes, registry_from, PluginRegistry, RegistrySource};
use crate::{
    dev_plugins::{self, folder, Namespace},
    plugin_installation::EnabledPackage,
};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(crate) struct PollInventory {
    product: PathBuf,
    dev: PathBuf,
    owner: u32,
    last: Mutex<Option<(Revision, Snapshot)>>,
}

impl Default for PollInventory {
    fn default() -> Self {
        Self {
            product: dev_plugins::PRODUCT_DIRECTORY.into(),
            dev: dev_plugins::DIRECTORY.into(),
            owner: 0,
            last: Mutex::default(),
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    packages: Arc<Vec<EnabledPackage>>,
    registry: Option<Arc<PluginRegistry>>,
}

impl PollInventory {
    pub(crate) fn package(
        &self,
        source: Option<&RegistrySource>,
        matches: fn(&str) -> bool,
    ) -> Option<(EnabledPackage, Option<Arc<PluginRegistry>>)> {
        let snapshot = self.read(|packages| {
            matches!(source, Some(RegistrySource::Installed))
                && packages.iter().any(|p| matches(&p.id))
        });
        let package = snapshot.packages.iter().find(|p| matches(&p.id))?;
        let registry = match source {
            Some(RegistrySource::Selected(registry)) => Some(registry.clone()),
            _ => snapshot.registry,
        };
        Some((package.clone(), registry))
    }

    pub(crate) fn registry(&self, source: &RegistrySource) -> Option<Arc<PluginRegistry>> {
        match source {
            RegistrySource::Selected(registry) => Some(registry.clone()),
            RegistrySource::Installed => self.read(|_| true).registry,
        }
    }

    fn read(&self, need_registry: impl Fn(&[EnabledPackage]) -> bool) -> Snapshot {
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cached = last.take().filter(|(revision, _)| revision.unchanged());
        let mut stable = true;
        let (revision, packages) = if let Some((revision, snapshot)) = cached {
            if snapshot.registry.is_some() || !need_registry(&snapshot.packages) {
                *last = Some((revision, snapshot.clone()));
                return snapshot;
            }
            (revision, snapshot.packages)
        } else {
            let mut revision = Revision::default();
            stable = revision.observe(&self.product).is_ok() && revision.observe(&self.dev).is_ok();
            let (packages, errors) =
                dev_plugins::scan(&self.product, self.owner, Namespace::Recorded);
            stable &= errors.is_empty() && revision.complete(&self.product, packages.len());
            for (name, error) in errors {
                eprintln!(
                    "korrid plugins: {}/{name} left out: {error}",
                    self.product.display()
                );
            }
            (revision, Arc::new(packages))
        };
        let need_registry = need_registry(&packages);
        let registry = if need_registry {
            let (dev, errors) = dev_plugins::scan(
                &self.dev,
                self.owner,
                Namespace::Fixed(dev_plugins::NAMESPACE),
            );
            stable &= errors.is_empty() && revision.complete(&self.dev, dev.len());
            for (name, error) in errors {
                eprintln!("korrid dev plugins: {name} left out: {error}");
            }
            registry_from((*packages).clone(), dev)
                .ok()
                .map(|(registry, lines)| {
                    stable &= lines.is_empty();
                    log_changes(lines);
                    Arc::new(registry)
                })
        } else {
            None
        };
        let snapshot = Snapshot { packages, registry };
        // A racing edit can affect this scan just as on a fresh read, but
        // must never make that mixed result reusable on a later poll.
        if stable && (!need_registry || snapshot.registry.is_some()) && revision.unchanged() {
            *last = Some((revision, snapshot.clone()));
        }
        snapshot
    }
}

#[derive(Default)]
struct Revision(Vec<(PathBuf, Option<Stamp>)>);

#[derive(PartialEq)]
struct Stamp {
    device: u64,
    inode: u64,
    owner: u32,
    group: u32,
    mode: u32,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<fs::Metadata> for Stamp {
    fn from(m: fs::Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            owner: m.uid(),
            group: m.gid(),
            mode: m.mode(),
            size: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}

impl Revision {
    fn observe(&mut self, root: &Path) -> io::Result<()> {
        let mut pending = vec![root.to_owned()];
        while let Some(path) = pending.pop() {
            let metadata = match fs::symlink_metadata(&path) {
                Err(e) if path == root && e.kind() == io::ErrorKind::NotFound => {
                    self.0.push((path, None));
                    continue;
                }
                result => result?,
            };
            if metadata.is_dir() {
                let package = path.parent() == Some(root);
                for entry in fs::read_dir(&path)? {
                    let child = entry?.path();
                    if !package
                        || [
                            folder::SOURCE_FOLDER,
                            folder::NAMESPACE_FILE,
                            folder::PROGRAMS_FILE,
                        ]
                        .iter()
                        .any(|name| child.ends_with(name))
                    {
                        pending.push(child);
                    }
                }
            }
            self.0.push((path, Some(metadata.into())));
        }
        Ok(())
    }

    fn complete(&self, root: &Path, loaded: usize) -> bool {
        self.0
            .iter()
            .filter(|(path, _)| path.parent() == Some(root))
            .count()
            == loaded
    }

    fn unchanged(&self) -> bool {
        self.0
            .iter()
            .all(|(path, before)| match fs::symlink_metadata(path) {
                Ok(m) => before.as_ref() == Some(&Stamp::from(m)),
                Err(e) => before.is_none() && e.kind() == io::ErrorKind::NotFound,
            })
    }
}

#[cfg(test)]
mod tests;
