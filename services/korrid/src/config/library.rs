//! `catalog/library.yaml` and the new `device.yaml` sections, in the legacy
//! shapes (legacy `records/library-item.ts`, `records/provider-link.ts`,
//! brainstorm `2026-06-08-004` `sources`). Deltas are listed in contract
//! section 3 of `docs/briefs/2026-10-16-discovery-v2-contract.md`. Owned by
//! the `catalog` builder, which wires these into `ConfigSnapshot`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{optional_non_null, InheritableLayer, NonEmptyString};

pub const LIBRARY_FILE_NAME: &str = "catalog/library.yaml";

/// Public ids (ADR 0090): an outside authority's key, such as `wikidata`
/// or `igdb`, to that authority's own ids for one system or game, as text.
/// Legacy's `externalIds` with a list per authority, not one value.
pub type ExternalIds = BTreeMap<String, Vec<String>>;

const MAX_AUTHORITIES: usize = 64;
const MAX_IDS_PER_AUTHORITY: usize = 64;
const MAX_ID_CHARS: usize = 256;

/// Authority keys and ids are non-empty text with no control character;
/// an authority has at least one id and no id twice.
pub fn validate_external_ids(ids: &ExternalIds) -> Result<(), &'static str> {
    let text = |value: &str| {
        !value.is_empty()
            && value.chars().count() <= MAX_ID_CHARS
            && !value.chars().any(char::is_control)
    };
    if ids.len() > MAX_AUTHORITIES {
        return Err("externalIds has too many authorities");
    }
    for (authority, values) in ids {
        if !text(authority) {
            return Err("an externalIds authority is 1 to 256 characters of text");
        }
        if values.is_empty() || values.len() > MAX_IDS_PER_AUTHORITY {
            return Err("an externalIds authority has 1 to 64 ids");
        }
        if !values.iter().all(|value| text(value)) {
            return Err("an externalIds id is 1 to 256 characters of text");
        }
        let unique: std::collections::BTreeSet<_> = values.iter().collect();
        if unique.len() != values.len() {
            return Err("an externalIds authority lists one id twice");
        }
    }
    Ok(())
}

/// Union per authority: `into`'s ids first, then each new one of `from` in
/// its order. Returns whether `into` changed.
pub fn merge_external_ids(into: &mut ExternalIds, from: &ExternalIds) -> bool {
    let mut changed = false;
    for (authority, values) in from {
        let merged = into.entry(authority.clone()).or_default();
        for value in values {
            if !merged.contains(value) {
                merged.push(value.clone());
                changed = true;
            }
        }
    }
    changed
}

/// `library.<id>`. Ids are readable legacy playable-id segments.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct LibraryItemPayload {
    #[serde(flatten)]
    pub place: super::place::PlaceBody,
    #[serde(default)]
    pub profiles: BTreeMap<String, crate::launch_settings::config::Profile>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub profile: Option<NonEmptyString>,

    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub title: Option<String>,
    #[serde(
        default,
        rename = "version-of",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub version_of: Option<NonEmptyString>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub relation: Option<NonEmptyString>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub contains: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub display: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub metadata: Option<BTreeMap<String, serde_json::Value>>,
    /// The game's public ids that art plugins matched (ADR 0090). Not part
    /// of game identity.
    #[serde(
        default,
        rename = "externalIds",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub external_ids: Option<ExternalIds>,
    /// Ordered, oldest first, non-empty.
    pub releases: Vec<LibraryReleasePayload>,
}

impl std::ops::Deref for LibraryItemPayload {
    type Target = super::place::PlaceBody;
    fn deref(&self) -> &Self::Target {
        &self.place
    }
}

/// One entry of `library.<id>.releases`. No `target`: device paths stay in
/// `device.yaml` `locations`.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct LibraryReleasePayload {
    pub id: NonEmptyString,
    /// Optional only for declared releases with no system.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub system: Option<NonEmptyString>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub identity: Option<LibraryIdentity>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub display: Option<BTreeMap<String, serde_json::Value>>,
    /// ADR 0100 (owner, 2026-12-08): the absolute path of this release's own
    /// program on this device. It implies the runner `@korri:native/program`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub program: Option<NonEmptyString>,
    /// ADR 0100 (owner, 2026-12-08): the folders of a release `program`
    /// (`config/release_paths.rs`).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub paths: Option<super::release_paths::ReleasePaths>,
    /// ADR 0122 (owner, 2026-12-10): the person's mark that this release's
    /// program never writes a save. It stops save detection. Only `true` is
    /// written; absent is not marked.
    #[serde(
        default,
        rename = "noSaves",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub no_saves: bool,
    /// ADR 0122 (owner, 2026-12-10): the `{saves}/…` locations the person
    /// rejected; save detection never proposes them again.
    #[serde(
        default,
        rename = "rejectedLocations",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub rejected_locations: Option<Vec<String>>,
    #[serde(flatten)]
    pub inheritable: InheritableLayer,
}

/// Drops, from a `library` mapping about to be written to
/// `catalog/library.yaml`, every key that holds its empty default: a place's
/// `args` lists and an `args` left empty, a game's `profiles: {}`, and the
/// `settings: {}` of runner, family, modifier and service records. Reading
/// gives the same records with or without them (each field defaults to
/// empty), so only the file's size changes. The typed serialization keeps
/// them, so art fingerprints (`discovery::reconcile::artwork_games`, ADR
/// 0091), which hash it, do not change.
pub(crate) fn compact_library(library: &mut serde_yaml::Value) {
    use serde_yaml::Value;
    fn records<'a>(
        parent: &'a mut serde_yaml::Mapping,
        name: &str,
    ) -> Vec<&'a mut serde_yaml::Mapping> {
        match parent.get_mut(name).and_then(Value::as_mapping_mut) {
            Some(map) => map.values_mut().filter_map(Value::as_mapping_mut).collect(),
            None => Vec::new(),
        }
    }
    fn drop_empty(map: &mut serde_yaml::Mapping, name: &str) {
        let empty = match map.get(name) {
            Some(Value::Mapping(inner)) => inner.is_empty(),
            Some(Value::Sequence(inner)) => inner.is_empty(),
            _ => false,
        };
        if empty {
            map.remove(name);
        }
    }
    fn place(map: &mut serde_yaml::Mapping) {
        if let Some(args) = map.get_mut("args").and_then(Value::as_mapping_mut) {
            drop_empty(args, "prepend");
            drop_empty(args, "append");
        }
        drop_empty(map, "args");
        for name in ["modifiers", "services"] {
            for record in records(map, name) {
                drop_empty(record, "settings");
            }
        }
        for name in ["runners", "families"] {
            for record in records(map, name) {
                place(record);
                drop_empty(record, "settings");
            }
        }
    }
    let Some(games) = library.as_mapping_mut() else {
        return;
    };
    for game in games.values_mut().filter_map(Value::as_mapping_mut) {
        place(game);
        for profile in records(game, "profiles") {
            place(profile);
        }
        drop_empty(game, "profiles");
        if let Some(releases) = game.get_mut("releases").and_then(Value::as_sequence_mut) {
            for release in releases.iter_mut().filter_map(Value::as_mapping_mut) {
                place(release);
            }
        }
    }
}

/// The runner a release `program` implies.
pub const PROGRAM_RUNNER: &str = "@korri:native/program";

impl crate::plugin::RunnerRecord {
    /// A runner with no program, command, core, systems or releases starts
    /// the program a library release names (`@korri:native/program`).
    pub fn takes_release_program(&self) -> bool {
        self.program.is_none()
            && self.command.is_none()
            && self.core.is_none()
            && self.systems.is_none()
            && self.releases.is_none()
            && !self.is_android()
    }
}

/// Checks a release's `program` and `paths`; korrid checks at launch that the
/// program exists and is executable.
pub(crate) fn validate_release_program(
    game: &str,
    release: &LibraryReleasePayload,
) -> Result<(), String> {
    if let Some(program) = &release.program {
        let path = std::path::Path::new(&program.0);
        if !path.is_absolute()
            || program.0.contains('\0')
            || path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err("program must be an absolute path without `..`".into());
        }
    }
    if release.program.is_none() && release.no_saves {
        return Err("noSaves needs a program".into());
    }
    if let Some(rejected) = &release.rejected_locations {
        if release.program.is_none() {
            return Err("rejectedLocations needs a program".into());
        }
        if rejected.is_empty() {
            return Err("rejectedLocations names no location".into());
        }
        if let Some(path) = rejected
            .iter()
            .find(|path| !super::release_paths::proposable(path))
        {
            return Err(format!(
                "rejectedLocations `{path}` must be a folder under {{saves}}/…, outside {{saves}}/.layer"
            ));
        }
    }
    if let Some(paths) = &release.paths {
        let Some(program) = &release.program else {
            return Err("paths need a program".into());
        };
        paths.validate(game, std::path::Path::new(&program.0))?;
    }
    // A release program's own `args` and `env` may name tokens, which korrid
    // replaces at launch (`release_paths::expand_value`).
    if let Some(program) = &release.program {
        let program = std::path::Path::new(&program.0);
        let values = &release.inheritable.values;
        let args = [
            ("prepend", &values.args.prepend),
            ("append", &values.args.append),
        ];
        for (list, args) in args {
            for (index, value) in args.iter().enumerate() {
                let label = format!("args.{list}[{index}]");
                super::release_paths::check_value(&label, value, game, program)?;
            }
        }
        for (key, value) in &values.env {
            if let Some(value) = value {
                super::release_paths::check_value(&format!("env.{key}"), value, game, program)?;
            }
        }
    }
    Ok(())
}

/// Legacy content identities (ADR 0005), plus existing provider release keys.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum LibraryIdentity {
    Hash { value: String },
    Parts { value: String, parts: Vec<String> },
    Chd { value: String },
    Provider { value: String },
}

impl LibraryIdentity {
    pub fn value(&self) -> &str {
        match self {
            Self::Hash { value }
            | Self::Parts { value, .. }
            | Self::Chd { value }
            | Self::Provider { value } => value,
        }
    }
}

/// `device.yaml` `sources.<id>` (ADR 0001).
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SourcePayload {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub title: Option<String>,
    pub kind: Vec<NonEmptyString>,
    pub storage: NonEmptyString,
    /// A system id or a group id.
    pub system: NonEmptyString,
}

/// `device.yaml` `provider-links.<key>`, legacy shape.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProviderLinkPayload {
    pub provider: NonEmptyString,
    pub playable: NonEmptyString,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub release: Option<NonEmptyString>,
    pub refs: Vec<ProviderLinkRef>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProviderLinkRef {
    pub kind: ProviderLinkRefKind,
    pub value: NonEmptyString,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub scope: Option<NonEmptyString>,
    #[serde(
        default,
        rename = "target-part",
        skip_serializing_if = "Option::is_none",
        deserialize_with = "optional_non_null"
    )]
    pub target_part: Option<NonEmptyString>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderLinkRefKind {
    Url,
    ProviderItemId,
    ExternalId,
}

impl std::ops::DerefMut for LibraryItemPayload {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.place
    }
}

#[cfg(test)]
#[path = "library_compact_tests.rs"]
mod compact_tests;
