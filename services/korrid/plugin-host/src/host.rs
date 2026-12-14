//! The root plugin host: the plugin folders under `/var/lib/korri-plugins`
//! (ADR 0107, 0117), installed from plugin sources, and their services,
//! ports and account sign-in. A folder is on while it is installed.
use crate::plugin_admin::PluginRefusal as Refusal;
mod folders;
mod source_admin;
pub mod sources;

use crate::{
    repository::{Configuration, SourceUrl},
    source_store,
    storage::{State, STATE_ROOT},
    unit::Units,
};
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct HostPaths {
    /// ADR 0117: the product plugin folders.
    folders: PathBuf,
}

pub struct Host {
    nix: PathBuf,
    units: Units,
    state: State,
    paths: HostPaths,
    owner_uid: u32,
}

impl Host {
    pub fn open(
        nix: &Path,
        systemctl: &Path,
        iptables: &Path,
        ip6tables: &Path,
    ) -> Result<Self, Refusal> {
        let tools = crate::repository::tools;
        Ok(Self {
            nix: tools(nix)?,
            units: Units {
                systemctl: tools(systemctl)?,
                unit_directory: "/run/systemd/system".into(),
                ownership_directory: "/run/korri-plugin-host/units".into(),
                firewall: crate::firewall::Firewall {
                    ipv4: tools(iptables)?,
                    ipv6: tools(ip6tables)?,
                },
            },
            state: State::open(Path::new(STATE_ROOT))?,
            paths: HostPaths {
                folders: PathBuf::from(crate::plugin_folder::PRODUCT_DIRECTORY),
            },
            owner_uid: 0,
        })
    }

    /// The sources a person added. The official one is configuration.
    pub fn sources(&self) -> Result<Vec<SourceUrl>, Refusal> {
        source_store::list_sources(&self.state).map_err(Refusal::from)
    }

    /// Adds a source once its index reads as a plugin source.
    pub fn add_source(
        &self,
        config: &Configuration,
        source: &SourceUrl,
    ) -> Result<source_store::AddOutcome, Refusal> {
        if config.official.as_ref() == Some(source) {
            return Ok(source_store::AddOutcome::AlreadyPresent);
        }
        let index_url = crate::sources::parse_source(source.as_str())?;
        let work = tempfile::tempdir().map_err(|e| e.to_string())?;
        sources::fetch_index(&config.curl, &index_url, work.path())?;
        source_store::add(&self.state, source).map_err(Refusal::from)
    }

    pub fn remove_source(
        &self,
        config: &Configuration,
        source: &SourceUrl,
    ) -> Result<source_store::RemoveOutcome, Refusal> {
        if config.official.as_ref() == Some(source) {
            return Err("official source is managed by trusted host configuration".into());
        }
        source_store::remove(&self.state, source).map_err(Refusal::from)
    }
}
