//! Device-local pins (approved schema sheet row 9). Config bindings are separate.
use crate::plugin_admin::{PluginRefusal as Refusal, PluginRefusalCategory as Category};
use crate::{
    package,
    plugin_admin::{PluginPublisher, PluginPublisherState},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DISCLOSURE: &str = "This plugin is not signed. Korri cannot confirm who made it, or that updates come from the same person. Install it only if you trust the address you got it from.";
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pin {
    pub public_key: String,
}
pub type Pins = BTreeMap<String, Pin>;

pub fn fingerprint(key: &str) -> Result<String, Refusal> {
    package::public_key_bytes(key)?;
    let (label, encoded) = key.split_once(':').unwrap();
    Ok(format!(
        "{label} {}",
        encoded.as_bytes()[..16]
            .chunks(4)
            .map(|part| std::str::from_utf8(part).unwrap())
            .collect::<Vec<_>>()
            .join(" ")
    ))
}

/// Plugin folders on a development device load as `@dev:<name>` (korrid
/// `dev_plugins`, `korri-plugin-dev`). No publisher may bind, pin or
/// install plugins in it, so a `@dev` plugin is never a published one.
pub const DEV_NAMESPACE: &str = "@dev";

/// Refuses the reserved `@dev` namespace with the reason.
pub fn refuse_reserved(namespace: &str) -> Result<(), Refusal> {
    if namespace != DEV_NAMESPACE {
        return Ok(());
    }
    Err(Refusal::new(
        Category::NamespaceTaken,
        "namespace @dev is reserved for plugin folders on a development device (korri-plugin-dev); publish the plugin under its own namespace, such as @korri",
    ))
}

/// A publisher namespace that a person may bind or pin: a valid one that
/// is not `@dev`.
pub fn publisher_namespace(namespace: &str) -> Result<(), Refusal> {
    crate::declaration::validate_id(&format!("{namespace}:pin"))?;
    refuse_reserved(namespace)
}

pub fn publisher(
    namespace: &str,
    state: PluginPublisherState,
    key: Option<&str>,
) -> Result<PluginPublisher, Refusal> {
    Ok(PluginPublisher {
        namespace: namespace.into(),
        state,
        fingerprint: key.map(fingerprint).transpose()?,
        previous_fingerprint: None,
        disclosure: (state == PluginPublisherState::Unsigned).then(|| DISCLOSURE.into()),
        public_key: None,
    })
}

pub fn inspect(
    namespace: &str,
    release_key: Option<&str>,
    bindings: &package::PublisherBindings,
    pins: &Pins,
) -> Result<PluginPublisher, Refusal> {
    use PluginPublisherState::*;
    refuse_reserved(namespace)?;
    let bound = bindings.get(namespace).map(|b| b.public_key.as_str());
    let pinned = pins.get(namespace).map(|b| b.public_key.as_str());
    let Some(key) = release_key else {
        if bound.or(pinned).is_some() {
            return Err(Refusal::new(
                Category::NamespaceTaken,
                format!("namespace {namespace} is already trusted; unsigned plugins are refused"),
            ));
        }
        return publisher(namespace, Unsigned, None);
    };
    package::public_key_bytes(key)?;
    if let Some(bound) = bound {
        if bound != key {
            return Err(format!(
                "package is not signed by the full key bound to publisher {namespace}"
            )
            .into());
        }
        return publisher(namespace, Bound, Some(key));
    }
    if pinned == Some(key) {
        return publisher(namespace, Trusted, Some(key));
    }
    let mut result = publisher(
        namespace,
        if pinned.is_some() { KeyChanged } else { New },
        Some(key),
    )?;
    result.previous_fingerprint = pinned.map(fingerprint).transpose()?;
    result.public_key = Some(key.into());
    Ok(result)
}

pub fn require_trusted(publisher: &PluginPublisher) -> Result<(), Refusal> {
    use PluginPublisherState::*;
    match publisher.state {
        New => Err(Refusal::new(
            Category::PublisherNotTrusted,
            format!(
                "publisher {} is not trusted on this device",
                publisher.namespace
            ),
        )),
        KeyChanged => Err(Refusal::new(
            Category::PublisherKeyChanged,
            format!(
                "publisher {} key changed: was {}, now {}",
                publisher.namespace,
                publisher
                    .previous_fingerprint
                    .as_deref()
                    .unwrap_or("unknown"),
                publisher.fingerprint.as_deref().unwrap_or("unknown")
            ),
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `@dev` is the namespace of development plugin folders: no signed or
    /// unsigned package (a catalog install or a sideload), pin or config
    /// binding may hold it. `@devices` and `@korri` are ordinary.
    #[test]
    fn the_dev_namespace_is_reserved_for_plugin_folders() {
        let key = "label:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        let bindings = BTreeMap::new();
        let pins = Pins::new();
        for release_key in [Some(key), None] {
            let refusal = inspect("@dev", release_key, &bindings, &pins).unwrap_err();
            assert_eq!(refusal.category, Category::NamespaceTaken);
            let reason = refusal.message.as_str();
            assert!(reason.starts_with("namespace @dev is reserved"), "{reason}");
        }
        assert!(inspect("@devices", Some(key), &bindings, &pins).is_ok());
        assert_eq!(
            publisher_namespace("@dev").unwrap_err().category,
            Category::NamespaceTaken
        );
        publisher_namespace("@korri").unwrap();
        assert!(publisher_namespace("dev").is_err());

        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("publishers.json");
        let binding = |namespace: &str| {
            let cache = "https://cache.example/";
            serde_json::json!({ namespace: { "publicKey": key, "cacheUrl": cache } })
        };
        std::fs::write(&file, binding("@dev").to_string()).unwrap();
        let error = package::publisher_bindings(&file).unwrap_err();
        assert!(error.starts_with("namespace @dev is reserved"), "{error}");
        std::fs::write(&file, binding("@korri").to_string()).unwrap();
        package::publisher_bindings(&file).unwrap();
    }

    #[test]
    fn first_trust_key_change_bound_and_unsigned_are_distinct() {
        let a = "label:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        assert_eq!(fingerprint(a).unwrap(), "label AAAA AAAA AAAA AAAA");
        let b = "label:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
        let bindings = BTreeMap::new();
        let mut pins = Pins::new();
        let new = inspect("@a", Some(a), &bindings, &pins).unwrap();
        assert_eq!(new.state, PluginPublisherState::New);
        assert_eq!(
            require_trusted(&new).unwrap_err().category,
            Category::PublisherNotTrusted
        );
        assert_eq!(new.public_key.as_deref(), Some(a));
        assert_eq!(
            inspect("@a", None, &bindings, &pins)
                .unwrap()
                .disclosure
                .as_deref(),
            Some(DISCLOSURE)
        );
        pins.insert(
            "@a".into(),
            Pin {
                public_key: a.into(),
            },
        );
        assert_eq!(
            inspect("@a", Some(a), &bindings, &pins).unwrap().state,
            PluginPublisherState::Trusted
        );
        assert_eq!(
            inspect("@a", None, &bindings, &pins).unwrap_err().category,
            Category::NamespaceTaken
        );
        let changed = inspect("@a", Some(b), &bindings, &pins).unwrap();
        assert_eq!(changed.state, PluginPublisherState::KeyChanged);
        assert_eq!(
            require_trusted(&changed).unwrap_err().category,
            Category::PublisherKeyChanged
        );
        assert!(require_trusted(&changed)
            .unwrap_err()
            .contains("key changed: was"));
        let bindings = BTreeMap::from([(
            "@a".into(),
            package::PublisherBinding {
                public_key: a.into(),
                cache_url: "https://cache.example".into(),
            },
        )]);
        assert_eq!(
            inspect("@a", Some(a), &bindings, &pins).unwrap().state,
            PluginPublisherState::Bound
        );
        assert!(inspect("@a", Some(b), &bindings, &pins).is_err());
        assert!(inspect("@a", None, &bindings, &Pins::new()).is_err());
    }
}
