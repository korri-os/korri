//! korrid's plugin settings over plugin sources (ADR 0107, plugin sources):
//! what a source offers this device, what installing one record brings, and
//! which plugin folders came from which source. The admin socket serves
//! these; `sources.rs` performs the install and the update.
use super::{
    sources::{declaration, fetch_archive, fetch_index, unpack},
    Host,
};
use crate::{
    folders,
    plugin_admin::{
        PluginCatalog, PluginCatalogEntry, PluginInspection, PluginInstalledState,
        PluginOtherInstall, PluginPorts, PluginPublisher, PluginPublisherState,
        PluginRefusal as Refusal, PluginRepositoryInstall,
    },
    plugin_folder,
    provenance::current_platform,
    sources,
};
use std::path::Path;
use url::Url;

/// A source's records carry no signature (ADR 0107, plugin sources): every
/// publisher is shown as unsigned until the security pass.
fn unsigned(plugin_id: &str) -> PluginPublisher {
    PluginPublisher {
        namespace: plugin_id
            .split_once(':')
            .map_or(plugin_id, |(namespace, _)| namespace)
            .to_owned(),
        state: PluginPublisherState::Unsigned,
        fingerprint: None,
        previous_fingerprint: None,
        disclosure: None,
        public_key: None,
    }
}

/// Whether every program of `record` has a build for `system`. A record
/// without one cannot be installed here, so this device does not offer it.
fn installable(record: &sources::Record, system: &str) -> bool {
    record
        .programs
        .values()
        .all(|builds| builds.contains_key(system))
}

/// The installed plugin folders: those from a source, then the others
/// (image seeds, `korri-plugin-dev --install`). A folder is on while it is
/// on the device.
pub struct FolderInstalls {
    pub from_sources: Vec<PluginRepositoryInstall>,
    pub others: Vec<PluginOtherInstall>,
}

impl Host {
    /// `Catalog`: the latest record of each plugin the source offers this
    /// device, with whether its folder is installed.
    pub fn source_catalog(&self, curl: &Path, source: &Url) -> Result<PluginCatalog, Refusal> {
        let work = tempfile::tempdir().map_err(|e| e.to_string())?;
        let index = fetch_index(curl, source, work.path())?;
        let entries = index
            .records
            .iter()
            .filter(|record| installable(record, current_platform()))
            .map(|record| PluginCatalogEntry {
                plugin_id: record.plugin_id.clone(),
                title: record.title.clone(),
                description: record.description.clone(),
                release_version: record.release_version.clone(),
                installed: self
                    .folder_supplies(&record.plugin_id)
                    .then_some(PluginInstalledState::Enabled),
                publisher: unsigned(&record.plugin_id),
            })
            .collect();
        Ok(PluginCatalog { entries })
    }

    /// `Inspect`: the record's folder source, fetched by hash and evaluated
    /// without installing it, so a person sees what it declares first.
    pub fn source_inspection(
        &self,
        curl: &Path,
        source: &Url,
        id: &str,
        release: &str,
    ) -> Result<PluginInspection, Refusal> {
        crate::declaration::validate_id(id)?;
        let work = tempfile::tempdir().map_err(|e| e.to_string())?;
        let index = fetch_index(curl, source, work.path())?;
        let record = index
            .record(id)
            .ok_or_else(|| format!("{source} has no {id}"))?;
        current_release(record, release)?;
        let archive = fetch_archive(curl, source, record, work.path())?;
        let staged = work.path().join("plugin");
        unpack(&archive, &staged)?;
        let declared = declaration(&staged)?;
        let ports = &declared["ports"];
        let numbers = |key: &str| -> Vec<u16> {
            ports[key]
                .as_array()
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| value.as_u64())
                        .filter_map(|value| u16::try_from(value).ok())
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(PluginInspection {
            publisher: unsigned(id),
            id: id.to_owned(),
            title: declared["title"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| record.title.clone()),
            warning: String::new(),
            ports: PluginPorts {
                allowed_tcp_ports: numbers("allowedTCPPorts"),
                allowed_udp_ports: numbers("allowedUDPPorts"),
            },
            native_units: declared["services"]
                .as_array()
                .map(|services| {
                    services
                        .iter()
                        .filter_map(|service| service.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            brings: Vec::new(),
        })
    }

    /// `Install`: the record the person inspected, if the source still
    /// offers that release.
    pub fn source_install_release(
        &self,
        curl: &Path,
        source: &Url,
        id: &str,
        release: &str,
    ) -> Result<(), Refusal> {
        crate::declaration::validate_id(id)?;
        let work = tempfile::tempdir().map_err(|e| e.to_string())?;
        let index = fetch_index(curl, source, work.path())?;
        let record = index
            .record(id)
            .ok_or_else(|| format!("{source} has no {id}"))?;
        current_release(record, release)?;
        self.source_install(
            curl,
            Some(source.as_str()),
            id,
            super::sources::SourceIntent::Install,
        )
    }

    /// `Update`: the release the person saw, from the folder's own source.
    pub fn source_update_release(
        &self,
        curl: &Path,
        id: &str,
        release: &str,
    ) -> Result<(), Refusal> {
        crate::declaration::validate_id(id)?;
        let name = id.split_once(':').map_or(id, |(_, name)| name);
        let installed = self
            .source_record(name)?
            .ok_or_else(|| format!("{id} is not installed from a plugin source"))?;
        let source = sources::parse_source(&installed.source_url)?;
        let work = tempfile::tempdir().map_err(|e| e.to_string())?;
        let index = fetch_index(curl, &source, work.path())?;
        let record = index
            .record(id)
            .ok_or_else(|| format!("{source} has no {id}"))?;
        current_release(record, release)?;
        self.source_install(curl, None, id, super::sources::SourceIntent::Update)
    }

    /// The installed plugin folders, split by where they came from.
    pub fn folder_installs(&self) -> Result<FolderInstalls, Refusal> {
        let mut installs = FolderInstalls {
            from_sources: Vec::new(),
            others: Vec::new(),
        };
        for name in folders::names(&self.paths.folders, self.owner_uid)? {
            let Ok(id) = folders::recorded_id(&self.paths.folders, &name, self.owner_uid) else {
                continue;
            };
            match self.source_record(&name)? {
                Some(record) => installs.from_sources.push(PluginRepositoryInstall {
                    id,
                    source_url: record.source_url,
                    release_version: record.release_version,
                    enabled: true,
                    // korrid reads a folder's account itself (account_sign_ins.rs).
                    account: None,
                }),
                None => installs.others.push(PluginOtherInstall {
                    title: self.folder_title(&name),
                    id,
                    enabled: true,
                    account: None,
                }),
            }
        }
        Ok(installs)
    }

    /// Whether `id` names an installed plugin folder.
    pub fn folder_installed(&self, id: &str) -> bool {
        self.folder_supplies(id)
    }

    fn folder_title(&self, name: &str) -> Option<String> {
        let source = self
            .paths
            .folders
            .join(name)
            .join(plugin_folder::SOURCE_FOLDER);
        declaration(&source).ok()?["title"]
            .as_str()
            .map(str::to_owned)
    }
}

/// A source holds one record per plugin, its latest. A release the person
/// saw earlier and the source has since replaced is refused, so what is
/// installed is what was shown.
fn current_release(record: &sources::Record, release: &str) -> Result<(), Refusal> {
    if record.release_version != release {
        return Err(format!(
            "{} is now {} in this source; check it again",
            record.plugin_id, record.release_version
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(programs: serde_json::Value) -> sources::Record {
        serde_json::from_value(serde_json::json!({
            "plugin_id": "@a:b",
            "release_version": "build-1",
            "archive_url": "b.tar",
            "archive_sha256": "0".repeat(64),
            "programs": programs,
        }))
        .unwrap()
    }

    #[test]
    fn a_record_is_offered_only_where_every_program_has_a_build() {
        let nix = serde_json::json!({ "nix": { "store_path": "/nix/store/x" } });
        assert!(installable(&record(serde_json::json!({})), "aarch64-linux"));
        let one = record(serde_json::json!({ "p": { "x86_64-linux": nix } }));
        assert!(installable(&one, "x86_64-linux"));
        assert!(!installable(&one, "aarch64-linux"));
        let two = record(serde_json::json!({
            "p": { "x86_64-linux": nix, "aarch64-linux": nix },
            "q": { "x86_64-linux": nix },
        }));
        assert!(!installable(&two, "aarch64-linux"));
    }

    #[test]
    fn only_the_release_shown_is_installed() {
        let current = record(serde_json::json!({}));
        current_release(&current, "build-1").unwrap();
        assert!(current_release(&current, "build-0")
            .unwrap_err()
            .to_string()
            .contains("now build-1"));
        assert_eq!(unsigned("@a:b").namespace, "@a");
        assert_eq!(unsigned("@a:b").state, PluginPublisherState::Unsigned);
    }
}
