//! The plugin-folder facts every layer shares (ADR 0107, ADR 0113): the
//! `@dev` namespace and the grammar of a key of a plugin's own `files`.
//! Here, below `dev_plugins`, so the registry needs nothing above it.

/// Every folder under the dev root loads in this namespace.
pub const NAMESPACE: &str = "@dev";

/// Whether `plugin_id` (`<namespace>:<name>`) is a `@dev` plugin's.
pub fn is_dev(plugin_id: &str) -> bool {
    plugin_id
        .split_once(':')
        .is_some_and(|(namespace, _)| namespace == NAMESPACE)
}

/// A lowercase name of at most 64 bytes: a program, a path key, a folder.
pub fn is_segment(value: &str) -> bool {
    value.len() <= 64
        && value
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// A key of a plugin's own `files`: a `plugin.nix` file key, or a plugin
/// folder's `<program>/<path key>` (ADR 0107).
pub fn is_file_key(value: &str) -> bool {
    match value.split_once('/') {
        Some((program, key)) => is_segment(program) && is_segment(key),
        None => is_segment(value),
    }
}
