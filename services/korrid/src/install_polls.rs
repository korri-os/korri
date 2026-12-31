//! Read-only surface polls for the install line and Steam engine downloads.
use crate::{acquisition, plugin, plugin_policy, steam_engine, surface, treaty_yield, line_state, InstallFacts, SteamEngineFacts};
use std::path::PathBuf;

impl InstallFacts {
    pub(super) fn poll_line(&self) -> Vec<surface::installs::LineEntry> {
        use acquisition::{AcquireJobState as J, Member};
        use surface::installs::{LineEntry, LineState as L};
        let Ok((root, registry)) = self.state.acquisition_context() else {
            return Vec::new();
        };
        let coordinator = &self.state.acquisition;
        let artifacts = coordinator
            .status(root, &registry, None)
            .map(|snapshot| snapshot.artifacts)
            .unwrap_or_default();
        let line = coordinator.line();
        let pace = coordinator.install_yield().map(treaty_yield);
        let mut entries: Vec<LineEntry> = line
            .iter()
            .filter_map(|member| match member {
                Member::Artifact(id) => {
                    let artifact = artifacts.iter().find(|artifact| artifact.id == *id)?;
                    let state = match line_state(&artifact.state, pace)? {
                        L::Waiting { .. } => L::Waiting {
                            bytes: artifact.bytes_total,
                        },
                        state => state,
                    };
                    Some(LineEntry {
                        member: member.clone(),
                        title: Some(artifact.title.clone()),
                        state,
                    })
                }
                Member::Job(id) => {
                    if let Some(status) = coordinator.pieces().status(id) {
                        let state = match status.state {
                            acquisition::pieces::DeviceInstallState::Waiting => {
                                L::Waiting { bytes: None }
                            }
                            acquisition::pieces::DeviceInstallState::Installing {
                                bytes_done,
                                bytes_total,
                            } => L::Running {
                                done: bytes_done,
                                total: Some(bytes_total),
                                bytes_per_second: None,
                                yielding: status.yielding.map(treaty_yield),
                            },
                            _ => return None,
                        };
                        return Some(LineEntry {
                            member: member.clone(),
                            title: None,
                            state,
                        });
                    }
                    let job = coordinator.acquire_status(id).ok()?;
                    let state = match job.state {
                        J::Queued => L::Waiting { bytes: None },
                        J::Resolving | J::Unpacking | J::Placing => L::Running {
                            done: 0,
                            total: None,
                            bytes_per_second: None,
                            yielding: job.yielding.map(treaty_yield),
                        },
                        J::Downloading {
                            bytes_done,
                            bytes_total,
                            bytes_per_second,
                        } => L::Running {
                            done: bytes_done,
                            total: bytes_total,
                            bytes_per_second,
                            yielding: job.yielding.map(treaty_yield),
                        },
                        J::Imported { .. } | J::Failed { .. } | J::Cancelled => return None,
                    };
                    Some(LineEntry {
                        member: member.clone(),
                        title: Some(job.file_name.unwrap_or(job.id)),
                        state,
                    })
                }
            })
            .collect();
        // An artifact whose last try failed has left the line; it shows
        // until it is thrown away or fetched again.
        for artifact in &artifacts {
            if let acquisition::ArtifactState::Failed { reason } = &artifact.state {
                let member = Member::Artifact(artifact.id.clone());
                if !line.contains(&member) {
                    entries.push(LineEntry {
                        member,
                        title: Some(artifact.title.clone()),
                        state: L::Failed {
                            reason: reason.message.clone(),
                        },
                    });
                }
            }
        }
        entries
    }
}

/// The engine runner's artifacts, so `presence` can see their downloads
/// finish. Settings showed "not downloaded yet" after the download ended,
/// until the Steam plugin was turned off and on (#654). They are read once
/// per Steam package: a registry read is too slow for every presence poll.
#[derive(Default)]
pub(super) struct EngineDownloads(std::sync::Mutex<Option<(PathBuf, PathBuf, Vec<plugin::ArtifactRecord>)>>);

impl EngineDownloads {
    /// One mark per artifact of this Steam package's engine runner: `1`
    /// once it is downloaded. `read` gives the storage root and those
    /// artifacts; it runs again only for another package, or after it failed.
    fn marks(
        &self,
        package: &std::path::Path,
        read: impl FnOnce() -> Option<(PathBuf, Vec<plugin::ArtifactRecord>)>,
    ) -> String {
        let mut known = self.0.lock().expect("engine downloads poisoned");
        if known.as_ref().map(|(seen, _, _)| seen.as_path()) != Some(package) {
            *known = read().map(|(root, artifacts)| (package.to_owned(), root, artifacts));
        }
        known
            .as_ref()
            .map(|(_, root, artifacts)| {
                artifacts
                    .iter()
                    .map(|artifact| {
                        if acquisition::placement::is_ready_artifact(root, artifact) {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl SteamEngineFacts {
    pub(super) fn poll_presence(&self) -> String {
        plugin_policy::installed_packages()
            .into_iter()
            .find(|package| steam_engine::is_steam_plugin(&package.id))
            .map(|package| {
                let downloads = self.downloads.marks(&package.package, || {
                    let (root, registry) = self.state.acquisition_context().ok()?;
                    let artifacts = steam_engine::steam_plugin(&registry)
                        .and_then(|plugin| {
                            registry
                                .artifacts_for_runner(&steam_engine::engine_runner(&plugin))
                                .ok()
                        })
                        .map(|artifacts| artifacts.into_iter().cloned().collect())
                        .unwrap_or_default();
                    Some((root.to_owned(), artifacts))
                });
                // The engine state moves when a host reports one, or when
                // the files it was found on change, and its downloads move
                // when one finishes: read the account again.
                format!(
                    "{}|{}|{}|{downloads}",
                    package.package.display(),
                    package.files.contains_key(steam_engine::HOST_FILE),
                    steam_engine::health().generation()
                )
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod engine_downloads_tests {
    use super::EngineDownloads;
    use std::{cell::Cell, path::Path};

    /// #654: the Steam card's presence moves when an engine download
    /// finishes, and the artifact list is read once per Steam package.
    #[test]
    fn a_finished_engine_download_changes_the_marks_without_a_new_read() {
        let root = tempfile::tempdir().unwrap();
        let artifact = crate::plugin::ArtifactRecord {
            id: "@korri:steam/engine".into(),
            version: "v1".into(),
            files: vec![],
            unpack: None,
            title: None,
        };
        let downloads = EngineDownloads::default();
        let reads = Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            Some((root.path().to_owned(), vec![artifact.clone()]))
        };
        let package = Path::new("/nix/store/steam-a");
        assert_eq!(downloads.marks(package, read), "0");
        std::fs::create_dir_all(crate::acquisition::placement::ready_path(
            root.path(),
            &artifact,
        ))
        .unwrap();
        assert_eq!(downloads.marks(package, read), "1");
        assert_eq!(reads.get(), 1);
        downloads.marks(Path::new("/nix/store/steam-b"), read);
        assert_eq!(reads.get(), 2, "another package is read again");
    }
}
