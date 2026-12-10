//! The settings RPCs for a plugin's credentials (ADR 0117): set and clear
//! one by name, and the names each plugin has set. The plugin host keeps
//! them as systemd credentials; korrid never stores a value.
use crate::{
    config::settings::{ReadableSettings, SecretSettingStatus},
    plugin_secrets::{AdminCredentials, CredentialStore, PluginSecretError},
    AppState, RpcFailure, SensitiveSettingOutcome, SensitiveSettingResult,
};
use std::collections::BTreeMap;

/// Keep (`Some`) or delete (`None`) one of a plugin's credentials. The answer
/// and every failure carry a status or fixed words, never the value.
pub(crate) fn set(
    state: &AppState,
    plugin_id: &str,
    name: &str,
    value: Option<&str>,
) -> SensitiveSettingOutcome {
    set_in(
        &*AdminCredentials::from_env(),
        state,
        plugin_id,
        name,
        value,
    )
}

fn set_in(
    store: &dyn CredentialStore,
    state: &AppState,
    plugin_id: &str,
    name: &str,
    value: Option<&str>,
) -> SensitiveSettingOutcome {
    let failure =
        |code: &str, message: &str| SensitiveSettingOutcome::Err(RpcFailure::new(code, message));
    let result = match value {
        Some(value) => store
            .set(plugin_id, name, value)
            .map(|()| SecretSettingStatus::Configured),
        None => store
            .clear(plugin_id, name)
            .map(|()| SecretSettingStatus::NotConfigured),
    };
    let status = match result {
        Ok(status) => status,
        Err(error @ PluginSecretError::Storage) => {
            return failure("SettingsStorageUnavailable", &error.to_string())
        }
        Err(error) => return failure("SettingsInvalid", &error.to_string()),
    };
    // ADR 0032, section 3: what an artwork pass learned with the old value
    // goes, except the images it stored. Where a pass can run, discovery
    // clears under its own write lock.
    let cleared = match state.local_library() {
        Some(library) => library.discovery.plugin_secret_changed(plugin_id),
        None => crate::acquisition::artwork::clear_attempts_after_secret_change(
            state.private_state_root(),
            plugin_id,
        ),
    };
    match cleared {
        Ok(()) => SensitiveSettingOutcome::Ok(SensitiveSettingResult { status }),
        Err(_) => failure(
            "SettingsStorageUnavailable",
            "private state root is unavailable",
        ),
    }
}

/// The names each plugin has set. A device without the plugin host, or a
/// host that does not answer, shows none.
pub(crate) fn names(settings: &ReadableSettings) -> BTreeMap<String, Vec<String>> {
    let ids: Vec<String> = settings
        .plugins
        .iter()
        .map(|plugin| plugin.id.clone())
        .collect();
    AdminCredentials::from_env()
        .names(&ids)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .collect()
}
