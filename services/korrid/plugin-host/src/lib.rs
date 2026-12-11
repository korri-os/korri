pub mod admin;
pub mod archive;
pub mod catalog;
pub mod credentials;
pub mod declaration;
pub mod dependencies;
pub mod firewall;
pub mod folders;
pub mod host;
mod https_url;
pub mod image;
pub mod lifecycle;
pub mod native_unit;
pub mod package;
mod parallel;
pub mod process;
pub mod provenance;
pub mod publisher;
pub mod release;
pub mod repository;
pub mod selection;
mod slim;
pub mod software_cleanup;
pub mod source_publish;
pub mod source_store;
pub mod sources;
pub mod storage;
pub mod trust;
pub mod unit;

#[path = "../../src/plugin_admin.rs"]
pub mod plugin_admin;
#[path = "../../src/plugin_folder.rs"]
pub mod plugin_folder;
#[path = "../../src/plugin_installation.rs"]
pub mod plugin_installation;
#[path = "../../src/plugin_references.rs"]
pub mod plugin_references;
#[path = "../../src/runner_platform.rs"]
pub(crate) mod runner_platform;

// korrid's own interpreter. Its AI and listening calls (ADR 0121, ADR 0106)
// have no caller in the host, and an error conversion korrid needs is the
// identity here.
#[allow(dead_code, clippy::useless_conversion)]
#[path = "../../src/script.rs"]
pub mod script;

#[path = "../../src/plugin_discovery.rs"]
pub mod plugin_discovery;
