//! Port of `clients/portal/src/surface/starter-pack-onboarding.ts`: the
//! Starter pack offered once per setup session, installed from the official
//! plugin source (ADR 0107, plugin sources). No persisted state beyond the
//! plugin folder.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use korri_surface_treaty::{SurfaceAction, SurfaceStarterPack};

use super::{
    korrid::{ask, Korrid},
    owner_binding::Hook,
    Notify,
};
use crate::{
    plugin_admin::{PluginInstallRequest, PluginRepositoryRequest},
    LibraryFoldersSnapshotOutcome, LibraryFoldersState, PluginCatalogOutcome, PluginChangeOutcome,
    PluginRepositoriesOutcome,
};

const PACK_ID: &str = "@korri:starter-pack";
pub const INSTALL_ACTION: &str = "starter-pack-install";
const FAILURE: &str = "Could not install the Starter pack. Try again.";

#[derive(Default)]
struct Inner {
    state: Option<SurfaceStarterPack>,
    needed: bool,
    busy: bool,
    pack_installed: bool,
    generation: u64,
}

pub struct StarterPack {
    korrid: Korrid,
    inner: Mutex<Inner>,
    notify: Notify,
    on_installed: Hook,
    poll_interval: Duration,
    discovery_timeout: Duration,
}

fn failed() -> SurfaceStarterPack {
    SurfaceStarterPack::Failed {
        message: FAILURE.into(),
        actions: vec![SurfaceAction::new(INSTALL_ACTION, "Retry", true)],
    }
}

/// Whether the Starter pack's folder is on the device; `None` when korrid
/// cannot tell.
fn pack_installed(outcome: &PluginRepositoriesOutcome) -> Option<bool> {
    match outcome {
        PluginRepositoriesOutcome::Ok(repositories) => Some(
            repositories
                .repository_installs
                .iter()
                .any(|install| install.id == PACK_ID)
                || repositories
                    .other_installs
                    .iter()
                    .any(|install| install.id == PACK_ID),
        ),
        PluginRepositoriesOutcome::Err(_) => None,
    }
}

impl StarterPack {
    pub fn new(korrid: Korrid, notify: Notify, on_installed: Hook) -> Arc<Self> {
        Arc::new(Self {
            korrid,
            inner: Mutex::new(Inner::default()),
            notify,
            on_installed,
            poll_interval: Duration::from_millis(250),
            discovery_timeout: Duration::from_secs(60),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("starter pack poisoned")
    }

    pub fn snapshot(&self) -> Option<SurfaceStarterPack> {
        self.lock().state.clone()
    }

    fn publish(&self, next: Option<SurfaceStarterPack>) {
        self.lock().state = next;
        (self.notify)();
    }

    async fn wait_for_discovery(&self, initial: LibraryFoldersSnapshotOutcome) -> Result<(), ()> {
        let wait = async {
            let mut outcome = initial;
            loop {
                match &outcome {
                    LibraryFoldersSnapshotOutcome::Err(_) => return Err(()),
                    LibraryFoldersSnapshotOutcome::Ok(snapshot) => match snapshot.state {
                        LibraryFoldersState::Idle {} => return Ok(()),
                        LibraryFoldersState::Problem {} => return Err(()),
                        LibraryFoldersState::Scanning {} | LibraryFoldersState::Enriching {} => {}
                    },
                }
                tokio::time::sleep(self.poll_interval).await;
                outcome = self.korrid.library_folders_snapshot().await;
            }
        };
        tokio::time::timeout(self.discovery_timeout, wait)
            .await
            .unwrap_or(Err(()))
    }

    async fn install(self: Arc<Self>, retry: bool) {
        let current = {
            let mut inner = self.lock();
            if inner.busy {
                return;
            }
            inner.busy = true;
            inner.generation
        };
        let visible = |this: &Self| {
            let inner = this.lock();
            inner.needed && inner.generation == current
        };
        self.publish(Some(SurfaceStarterPack::Installing));
        let result: Result<(), ()> = async {
            // A lost install reply may still have committed. Retry reads the
            // folders before repeating that effect.
            if retry && !self.lock().pack_installed {
                let repositories = self.korrid.plugin_repositories().await;
                if matches!(repositories, PluginRepositoriesOutcome::Err(_)) {
                    return Err(());
                }
                self.lock().pack_installed = pack_installed(&repositories) == Some(true);
            }
            if !self.lock().pack_installed {
                self.install_from_official().await?;
                self.lock().pack_installed = true;
            }
            // Finishing setup hides this operation, but never cancels its effects.
            let rescanned = self.korrid.rescan_library_folders().await;
            self.wait_for_discovery(rescanned).await?;
            (self.on_installed)();
            Ok(())
        }
        .await;
        if visible(&self) {
            self.publish(Some(match result {
                Ok(()) => SurfaceStarterPack::Installed,
                Err(()) => failed(),
            }));
        }
        self.lock().busy = false;
    }

    /// The official source's Starter pack record, installed.
    async fn install_from_official(&self) -> Result<(), ()> {
        let PluginRepositoriesOutcome::Ok(repositories) = self.korrid.plugin_repositories().await
        else {
            return Err(());
        };
        let url = repositories.official.ok_or(())?;
        let PluginCatalogOutcome::Ok(catalog) = ask!(
            self.korrid,
            Route,
            PluginCatalog,
            PluginRepositoryRequest { url: url.clone() },
            PluginCatalogOutcome
        ) else {
            return Err(());
        };
        let entry = catalog
            .entries
            .into_iter()
            .find(|entry| entry.plugin_id == PACK_ID)
            .ok_or(())?;
        match ask!(
            self.korrid,
            Route,
            PluginInstall,
            PluginInstallRequest {
                url,
                plugin_id: PACK_ID.into(),
                release_version: entry.release_version,
            },
            PluginChangeOutcome
        ) {
            PluginChangeOutcome::Ok(_) => Ok(()),
            PluginChangeOutcome::Err(_) => Err(()),
        }
    }

    async fn read(self: Arc<Self>, current: u64) {
        let outcome = self.korrid.plugin_repositories().await;
        {
            let inner = self.lock();
            if !inner.needed || current != inner.generation {
                return;
            }
        }
        if pack_installed(&outcome) == Some(false) {
            self.lock().pack_installed = false;
            self.publish(Some(SurfaceStarterPack::Offered {
                actions: vec![SurfaceAction::new(INSTALL_ACTION, "Install", true)],
            }));
        }
    }

    pub fn set_needed(self: &Arc<Self>, next: bool) {
        let current = {
            let mut inner = self.lock();
            if inner.needed == next {
                return;
            }
            inner.needed = next;
            inner.generation += 1;
            inner.generation
        };
        self.publish(None);
        if next {
            tokio::spawn(Arc::clone(self).read(current));
        }
    }

    pub fn act(self: &Arc<Self>, id: &str) -> bool {
        if id != INSTALL_ACTION {
            return false;
        }
        let retry = {
            let inner = self.lock();
            match (&inner.state, inner.needed) {
                (Some(SurfaceStarterPack::Offered { .. }), true) => Some(false),
                (Some(SurfaceStarterPack::Failed { .. }), true) => Some(true),
                _ => None,
            }
        };
        if let Some(retry) = retry {
            tokio::spawn(Arc::clone(self).install(retry));
        }
        true
    }
}
