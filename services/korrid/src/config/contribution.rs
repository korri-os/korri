//! How config names a contribution. Owner decision 2026-12-08: a plugin's main
//! contribution is keyed `default`, and config may name it by the bare plugin
//! id, so `'@korri:gamescope'` is `'@korri:gamescope/default'`. korrid reads
//! both spellings into the full id and writes the bare one.
use std::{borrow::Cow, collections::BTreeMap};

use serde::{de::Error, Deserialize, Deserializer};

pub const DEFAULT_KEY: &str = "default";

fn plugin_id(value: &str) -> bool {
    super::validate_provider_id("contribution", value).is_ok()
}

/// The full contribution id that a config key or value names.
pub fn full(id: &str) -> Cow<'_, str> {
    if !id.contains('/') && plugin_id(id) {
        Cow::Owned(format!("{id}/{DEFAULT_KEY}"))
    } else {
        Cow::Borrowed(id)
    }
}

/// The spelling korrid writes into config for a full contribution id.
pub fn authored(id: &str) -> &str {
    id.strip_suffix(DEFAULT_KEY)
        .and_then(|rest| rest.strip_suffix('/'))
        .filter(|plugin| plugin_id(plugin))
        .unwrap_or(id)
}

/// The existing key in `mapping` that names `id` in either spelling, or the
/// spelling to write. One record never gets a second key.
pub fn key_in(mapping: &serde_yaml::Mapping, id: &str) -> String {
    let id = full(id);
    mapping
        .keys()
        .filter_map(serde_yaml::Value::as_str)
        .find(|key| full(key) == id)
        .unwrap_or_else(|| authored(&id))
        .to_owned()
}

/// Deserializes a contribution-keyed map into full ids. Two keys that name
/// the same contribution are refused.
pub fn full_keys<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let authored = indexmap::IndexMap::<String, T>::deserialize(deserializer)?;
    let mut records = BTreeMap::new();
    for (key, record) in authored {
        let id = full(&key).into_owned();
        if records.insert(id.clone(), record).is_some() {
            return Err(D::Error::custom(format!("duplicate contribution key {id}")));
        }
    }
    Ok(records)
}

/// `runner:` names a runner contribution.
pub fn full_runner<'de, D>(deserializer: D) -> Result<Option<super::NonEmptyString>, D::Error>
where
    D: Deserializer<'de>,
{
    let runner: Option<super::NonEmptyString> = super::optional_non_null(deserializer)?;
    Ok(runner.map(|runner| super::NonEmptyString(full(&runner.0).into_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_plugin_id_names_its_default_contribution() {
        assert_eq!(full("@korri:gamescope"), "@korri:gamescope/default");
        assert_eq!(full("@korri:gamescope/default"), "@korri:gamescope/default");
        assert_eq!(full("@korri:mgba/mgba"), "@korri:mgba/mgba");
        assert_eq!(full("not-an-id"), "not-an-id");
        assert_eq!(authored("@korri:gamescope/default"), "@korri:gamescope");
        assert_eq!(authored("@korri:mgba/mgba"), "@korri:mgba/mgba");
        assert_eq!(authored("default"), "default");
    }

    #[test]
    fn a_write_reuses_the_key_already_in_the_file() {
        let mapping: serde_yaml::Mapping =
            serde_yaml::from_str("'@korri:gamescope/default': {}\n").unwrap();
        assert_eq!(
            key_in(&mapping, "@korri:gamescope/default"),
            "@korri:gamescope/default"
        );
        assert_eq!(
            key_in(&serde_yaml::Mapping::new(), "@korri:gamescope/default"),
            "@korri:gamescope"
        );
        assert_eq!(
            key_in(&serde_yaml::Mapping::new(), "@korri:mgba/mgba"),
            "@korri:mgba/mgba"
        );
    }
}
