//! Read-only surface polls for the install line and Steam engine downloads.
use crate::{
    acquisition, line_state, plugin, plugin_policy::RegistrySource, steam_engine, surface,
    treaty_yield, AppState, InstallFacts, ServerMode, SteamEngineFacts,
};
use std::path::Path;

fn context(state: &AppState) -> Option<(&Path, RegistrySource)> {
    let (root, source) = match &state.mode {
        ServerMode::Host(host) => (host.route_root().ok()?, host.settings_registry_source()),
        ServerMode::Brain(brain) => (
            brain.local_storage_root.as_path(),
            brain.registry_source.clone(),
        ),
    };
    Some((root, source))
}

impl InstallFacts {
    pub(super) fn poll_line(&self) -> Vec<surface::installs::LineEntry> {
        use acquisition::{AcquireJobState as J, Member};
        use surface::installs::{LineEntry, LineState as L};
        if !self.state.acquisition.needs_line_status() {
            return Vec::new();
        }
        let Some((root, source)) = context(&self.state) else {
            return Vec::new();
        };
        let Some(registry) = self.inventory.registry(&source) else {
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

fn marks(root: &Path, artifacts: &[&plugin::ArtifactRecord]) -> String {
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
}

impl SteamEngineFacts {
    pub(super) fn poll_presence(&self) -> String {
        let context = context(&self.state);
        self.inventory
            .package(
                context.as_ref().map(|(_, source)| source),
                steam_engine::is_steam_plugin,
            )
            .map(|(package, registry)| {
                let downloads = context
                    .zip(registry)
                    .and_then(|((root, _), registry)| {
                        let plugin = steam_engine::steam_plugin(&registry)?;
                        let artifacts = registry
                            .artifacts_for_runner(&steam_engine::engine_runner(&plugin))
                            .ok()?;
                        Some(marks(root, &artifacts))
                    })
                    .unwrap_or_default();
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
    use super::marks;

    /// #654: the Steam card's presence moves when an engine download
    /// finishes without another inventory read.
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
        assert_eq!(marks(root.path(), &[&artifact]), "0");
        std::fs::create_dir_all(crate::acquisition::placement::ready_path(
            root.path(),
            &artifact,
        ))
        .unwrap();
        assert_eq!(marks(root.path(), &[&artifact]), "1");
    }
}
