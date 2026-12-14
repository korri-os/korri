//! Wire between korrid and the root plugin host's admin socket.
//!
//! korrid runs unprivileged and cannot write the plugin folders. The host's
//! `korri-plugin serve-admin` accepts only the typed requests below from
//! korrid's uid only, and runs each through the same `Host` method the
//! `korri-plugin` CLI uses (ADR 0107, plugin sources). Every shape is a
//! subset of an existing host producer, cited per type.
//! The plugin host compiles this file through `#[path]`, so both sides share
//! one definition. korrid's `/rpc` returns these payloads unchanged.
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Both directions carry one JSON document. A catalog is at most 4 MiB and a
/// response projects only a subset of it.
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

/// korrid could not reach the admin socket or read its answer.
pub const CODE_UNAVAILABLE: &str = "PluginHostUnavailable";
/// The host refused the request; the message is the host's own error text.
pub const CODE_REFUSED: &str = "PluginHostRefused";
/// The repository address failed `https_url::parse`; the message is its text.
pub const CODE_URL_INVALID: &str = "PluginRepositoryUrlInvalid";

/// Internal refusal categories. These are not a new persisted or wire shape;
/// the admin socket still sends PluginAdminFailure { code, message }.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginRefusalCategory {
    Other,
}

impl PluginRefusalCategory {
    pub fn code(self) -> &'static str {
        match self {
            Self::Other => CODE_REFUSED,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRefusal {
    pub category: PluginRefusalCategory,
    pub message: String,
}

impl PluginRefusal {
    pub fn new(category: PluginRefusalCategory, message: impl Into<String>) -> Self {
        Self {
            category,
            message: message.into(),
        }
    }
    pub fn into_failure(self) -> PluginAdminFailure {
        PluginAdminFailure {
            code: self.category.code().into(),
            message: self.message,
        }
    }
}
impl From<String> for PluginRefusal {
    fn from(message: String) -> Self {
        Self::new(PluginRefusalCategory::Other, message)
    }
}
impl From<&str> for PluginRefusal {
    fn from(message: &str) -> Self {
        Self::from(message.to_owned())
    }
}
impl std::fmt::Display for PluginRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}
impl std::error::Error for PluginRefusal {}
// Text remains convenient for diagnostics and message assertions. Decisions
// use category, never these text operations.
impl std::ops::Deref for PluginRefusal {
    type Target = str;
    fn deref(&self) -> &str {
        &self.message
    }
}
impl PartialEq<&str> for PluginRefusal {
    fn eq(&self, other: &&str) -> bool {
        self.message == *other
    }
}

// Producers: `main.rs` `repository list` (official vs user-added split),
// `source_store.rs` list_sources, `repository.rs` Configuration.official, and
// the plugin folders (`host/source_admin.rs` folder_installs).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginRepositories {
    /// Absent until the device's trusted configuration names an official
    /// source (`services.korri.pluginHost.officialCatalogUrl`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub official: Option<String>,
    pub user_added: Vec<String>,
    /// The plugin folders installed from a source. A folder is on while it
    /// is installed.
    pub repository_installs: Vec<PluginRepositoryInstall>,
    /// Every other plugin folder: image seeds and `korri-plugin-dev --install`.
    pub other_installs: Vec<PluginOtherInstall>,
}

// Producer: a folder's `source.json` (`host/sources.rs` SourceRecord) and its
// recorded namespace.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginRepositoryInstall {
    pub id: String,
    pub source_url: String,
    pub release_version: String,
}

// Producer: a folder without `source.json`, and its plugin.ts `title`.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginOtherInstall {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

// Producer: `source_store.rs:40` AddOutcome, returned by `host.rs` add_source.
#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PluginRepositoryAddResult {
    Added,
    AlreadyPresent,
}

// Producer: `source_store.rs:45` RemoveOutcome, returned by `host.rs`
// remove_source. The host refuses the official source before this point.
#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PluginRepositoryRemoveResult {
    Removed,
    NotFound,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCatalog {
    /// The source's records with a build for this device, in source order.
    pub entries: Vec<PluginCatalogEntry>,
}

// Producer: `sources.rs` Record (`plugin_id`, `title`, `description`,
// `release_version`) and whether a folder supplies the id.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCatalogEntry {
    pub plugin_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub release_version: String,
    pub installed: bool,
}

// Producer: the record's folder source, evaluated (`host/source_admin.rs`
// source_inspection): its `title`, `ports` and `services`.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginInspection {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub ports: PluginPorts,
    pub native_units: Vec<String>,
}

// Producer: `firewall.rs` Ports, with its NixOS field names.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginPorts {
    #[serde(rename = "allowedTCPPorts")]
    pub allowed_tcp_ports: Vec<u16>,
    #[serde(rename = "allowedUDPPorts")]
    pub allowed_udp_ports: Vec<u16>,
}

/// The host committed the change.
#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginChangeApplied {}

#[typeshare]
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginRepositoriesRequest {}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginRepositoryRequest {
    pub url: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginInspectRequest {
    pub url: String,
    pub plugin_id: String,
    pub release_version: String,
}

#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginInstallRequest {
    pub url: String,
    pub plugin_id: String,
    pub release_version: String,
}

/// The latest record of an installed folder, from the source in its
/// `source.json`. Producer: `korri-plugin repository update ID`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginUpdateRequest {
    pub plugin_id: String,
    pub release_version: String,
}

/// ADR 0117: one of a plugin's credentials, by `{credential:<name>}`'s name.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCredentialRequest {
    pub plugin_id: String,
    pub name: String,
}

/// ADR 0117: set one credential; the host encrypts it with systemd-creds.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCredentialSetRequest {
    pub plugin_id: String,
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginCredentialNamesRequest {
    pub plugin_ids: Vec<String>,
}

/// The names of each plugin's credentials that are set, never a value.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginCredentialNames {
    pub names: std::collections::BTreeMap<String, Vec<String>>,
}

/// One decrypted credential, for korrid to put in a request header of that
/// plugin. `None` when it is not set.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginCredentialValue {
    pub value: Option<String>,
}

/// The complete admin socket request set. Each maps 1:1 to the `Host` method
/// that the named `korri-plugin` CLI command already calls. Anything else
/// fails to parse and is refused.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload", deny_unknown_fields)]
pub enum PluginAdminRequest {
    /// `repository list`
    Repositories(PluginRepositoriesRequest),
    /// `repository add URL`
    RepositoryAdd(PluginRepositoryRequest),
    /// `repository remove URL`
    RepositoryRemove(PluginRepositoryRequest),
    /// The source's catalog.json, as this device sees it.
    Catalog(PluginRepositoryRequest),
    /// The record's folder, evaluated and not installed.
    Inspect(PluginInspectRequest),
    /// `repository install URL ID`
    Install(PluginInstallRequest),
    /// `repository update ID`
    Update(PluginUpdateRequest),
    /// ADR 0117: a plugin's systemd credentials.
    CredentialSet(PluginCredentialSetRequest),
    CredentialClear(PluginCredentialRequest),
    CredentialNames(PluginCredentialNamesRequest),
    CredentialValue(PluginCredentialRequest),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginAdminFailure {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload", deny_unknown_fields)]
pub enum PluginAdminResponse {
    Repositories(PluginRepositories),
    RepositoryAdded(PluginRepositoryAddResult),
    RepositoryRemoved(PluginRepositoryRemoveResult),
    Catalog(PluginCatalog),
    Inspection(PluginInspection),
    Applied(PluginChangeApplied),
    CredentialNames(PluginCredentialNames),
    CredentialValue(PluginCredentialValue),
    Refused(PluginAdminFailure),
}
