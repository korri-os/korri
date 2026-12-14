//! One installed plugin as korrid loads it: a plugin folder's id, source
//! and resolved program files (`dev_plugins.rs`).
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

/// Field names are the former host Report's, not a new plugin manifest.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnabledPackage {
    pub id: String,
    pub package: PathBuf,
    pub files: BTreeMap<String, PathBuf>,
    pub entry: String,
    pub sources: Vec<String>,
    /// The exact required plugin outputs.
    pub requires: Vec<PathBuf>,
}
