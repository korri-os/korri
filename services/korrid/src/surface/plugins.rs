//! Ports of `clients/portal/src/surface/plugin-repositories.ts` (pure: the
//! rows and their words) and `plugin-repositories-controller.ts` (the
//! effects): plugin sources, what each offers, and the plugin folders
//! installed from them (ADR 0107, plugin sources). A folder is on while it is
//! installed; nothing is reviewed or approved (ADR 0117).

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use korri_surface_treaty::{
    SurfaceSettingConfirmation, SurfaceSettingGroup, SurfaceSettingInteraction, SurfaceSettingItem,
    SurfaceSettingsStatus,
};

use super::korrid::{ask, Korrid};
use crate::{
    plugin_admin::{
        PluginCatalogEntry, PluginInspectRequest, PluginInspection, PluginInstallRequest,
        PluginRepositories, PluginRepositoriesRequest, PluginRepositoryAddResult,
        PluginRepositoryInstall, PluginRepositoryRequest, PluginUpdateRequest,
    },
    PluginCatalogOutcome, PluginChangeOutcome, PluginInspectOutcome, PluginRepositoriesOutcome,
    PluginRepositoryAddOutcome, PluginRepositoryRemoveOutcome, PluginSetting, RpcFailure,
};

// ---------------------------------------------------------------- state

#[derive(Clone, Debug, PartialEq)]
pub enum CatalogView {
    Checking,
    Ready(Vec<PluginCatalogEntry>),
    Unreachable(String),
}

/// One release a person may install: where it comes from, and which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseTarget {
    pub source_url: String,
    pub plugin_id: String,
    pub release_version: String,
}

#[derive(Clone, Debug)]
pub struct PluginReview {
    pub target: ReleaseTarget,
    pub report: PluginInspection,
}

#[derive(Clone, Debug)]
pub enum Read<T> {
    Loading,
    Failed(String),
    Ready(T),
}

#[derive(Clone, Debug)]
pub struct PluginFacts {
    pub repositories: Read<PluginRepositories>,
    /// By repository URL.
    pub catalogs: BTreeMap<String, CatalogView>,
    /// Inspection reports, by release key, kept until the release is
    /// installed.
    pub reviews: BTreeMap<String, PluginReview>,
}

impl Default for PluginFacts {
    fn default() -> Self {
        Self {
            repositories: Read::Loading,
            catalogs: BTreeMap::new(),
            reviews: BTreeMap::new(),
        }
    }
}

// ---------------------------------------------------------------- ids

/// JavaScript `encodeURIComponent`.
pub fn enc(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// JavaScript `decodeURIComponent`; None where it would throw.
pub fn dec(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub const ADD_REPOSITORY_SETTING: &str = "plugin-repository-add";
pub const OFFICIAL_REPOSITORY_ROW: &str = "plugin-repository:official";
const REPOSITORY_ROW: &str = "plugin-repository:";
const REMOVE_ACTION: &str = "plugin-repository-remove:";
const RELEASE_ROW: &str = "plugin-release:";
const INSTALLED_ROW: &str = "plugin-installed:";
const INSPECT_ACTION: &str = "plugin-inspect:";
const INSTALL_ACTION: &str = "plugin-install:";
const UPDATE_ACTION: &str = "plugin-update:";

pub fn release_key(target: &ReleaseTarget) -> String {
    [
        &target.source_url,
        &target.plugin_id,
        &target.release_version,
    ]
    .iter()
    .map(|part| enc(part))
    .collect::<Vec<_>>()
    .join(":")
}

fn target_of(key: &str) -> Option<ReleaseTarget> {
    let parts: Vec<Option<String>> = key.split(':').map(dec).collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|part| part.as_deref().is_none_or(str::is_empty))
    {
        return None;
    }
    let mut parts = parts.into_iter().flatten();
    Some(ReleaseTarget {
        source_url: parts.next()?,
        plugin_id: parts.next()?,
        release_version: parts.next()?,
    })
}

pub fn repository_row_id(url: &str) -> String {
    format!("{REPOSITORY_ROW}{}", enc(url))
}
pub fn remove_repository_action_id(url: &str) -> String {
    format!("{REMOVE_ACTION}{}", enc(url))
}
pub fn release_row_id(target: &ReleaseTarget) -> String {
    format!("{RELEASE_ROW}{}", release_key(target))
}
pub fn installed_row_id(plugin_id: &str) -> String {
    format!("{INSTALLED_ROW}{}", enc(plugin_id))
}
pub fn inspect_action_id(target: &ReleaseTarget) -> String {
    format!("{INSPECT_ACTION}{}", release_key(target))
}
pub fn install_action_id(target: &ReleaseTarget) -> String {
    format!("{INSTALL_ACTION}{}", release_key(target))
}
pub fn update_action_id(target: &ReleaseTarget) -> String {
    format!("{UPDATE_ACTION}{}", release_key(target))
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginAction {
    Remove(String),
    Inspect(ReleaseTarget),
    Install(ReleaseTarget),
    Update(ReleaseTarget),
}

pub fn plugin_action_from(action_id: &str) -> Option<PluginAction> {
    if let Some(url) = action_id.strip_prefix(REMOVE_ACTION) {
        return dec(url)
            .filter(|url| !url.is_empty())
            .map(PluginAction::Remove);
    }
    if let Some(key) = action_id.strip_prefix(INSPECT_ACTION) {
        return target_of(key).map(PluginAction::Inspect);
    }
    if let Some(key) = action_id.strip_prefix(INSTALL_ACTION) {
        return target_of(key).map(PluginAction::Install);
    }
    if let Some(key) = action_id.strip_prefix(UPDATE_ACTION) {
        return target_of(key).map(PluginAction::Update);
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub enum PluginChange {
    AddRepository(String),
}

pub fn plugin_change_from(setting_id: &str, value: &str) -> Option<PluginChange> {
    (setting_id == ADD_REPOSITORY_SETTING).then(|| PluginChange::AddRepository(value.into()))
}

pub fn is_plugin_setting_id(setting_id: &str) -> bool {
    setting_id == ADD_REPOSITORY_SETTING
}

// ---------------------------------------------------------------- reducers

/// The address the person typed, if it is one Korri may fetch.
pub fn https_address(typed: &str) -> Option<String> {
    let text = typed.trim();
    if !text
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
    {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    (url.scheme() == "https" && url.host_str().is_some_and(|host| !host.is_empty()))
        .then(|| text.to_owned())
}

pub const INVALID_ADDRESS: &str = "Use an https:// address";
pub const ALREADY_ADDED: &str = "Already added";

pub fn with_repositories(
    mut facts: PluginFacts,
    outcome: PluginRepositoriesOutcome,
) -> PluginFacts {
    match outcome {
        PluginRepositoriesOutcome::Ok(value) => facts.repositories = Read::Ready(value),
        PluginRepositoriesOutcome::Err(failure) => {
            if !matches!(facts.repositories, Read::Ready(_)) {
                facts.repositories = Read::Failed(failure.message);
            }
        }
    }
    facts
}

pub fn configured_repositories(repositories: &PluginRepositories) -> Vec<String> {
    repositories
        .official
        .iter()
        .cloned()
        .chain(repositories.user_added.iter().cloned())
        .collect()
}

/// Mark catalogs being read. A catalog already read keeps its rows meanwhile.
pub fn checking_catalogs(mut facts: PluginFacts, urls: &[String]) -> PluginFacts {
    facts.catalogs = urls
        .iter()
        .map(|url| {
            (
                url.clone(),
                facts
                    .catalogs
                    .get(url)
                    .cloned()
                    .unwrap_or(CatalogView::Checking),
            )
        })
        .collect();
    facts
}

pub fn with_catalog(
    mut facts: PluginFacts,
    url: &str,
    outcome: PluginCatalogOutcome,
) -> PluginFacts {
    facts.catalogs.insert(
        url.into(),
        match outcome {
            PluginCatalogOutcome::Ok(catalog) => CatalogView::Ready(catalog.entries),
            PluginCatalogOutcome::Err(failure) => CatalogView::Unreachable(failure.message),
        },
    );
    facts
}

pub fn without_repository(mut facts: PluginFacts, url: &str) -> PluginFacts {
    facts.catalogs.remove(url);
    facts
        .reviews
        .retain(|_, review| review.target.source_url != url);
    facts
}

pub fn with_review(
    mut facts: PluginFacts,
    target: &ReleaseTarget,
    report: PluginInspection,
) -> PluginFacts {
    facts.reviews.insert(
        release_key(target),
        PluginReview {
            target: target.clone(),
            report,
        },
    );
    facts
}

pub fn review_for<'a>(facts: &'a PluginFacts, target: &ReleaseTarget) -> Option<&'a PluginReview> {
    facts.reviews.get(&release_key(target))
}

pub fn without_report(mut facts: PluginFacts, target: &ReleaseTarget) -> PluginFacts {
    facts.reviews.remove(&release_key(target));
    facts
}

/// The install of `plugin_id` from a source, when there is one.
pub fn install_of<'a>(
    facts: &'a PluginFacts,
    plugin_id: &str,
) -> Option<&'a PluginRepositoryInstall> {
    match &facts.repositories {
        Read::Ready(value) => value
            .repository_installs
            .iter()
            .find(|install| install.id == plugin_id),
        _ => None,
    }
}

/// The row that shows `target`: its installed row once it is installed.
pub fn row_id_for_release(facts: &PluginFacts, target: &ReleaseTarget) -> String {
    match install_of(facts, &target.plugin_id) {
        Some(_) => installed_row_id(&target.plugin_id),
        None => release_row_id(target),
    }
}

// ---------------------------------------------------------------- words

pub fn repository_name(url: &str) -> String {
    let lower = url.to_ascii_lowercase();
    let without = if lower.starts_with("https://") {
        &url[8..]
    } else {
        url
    };
    without.trim_end_matches('/').to_owned()
}

fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

// ---------------------------------------------------------------- rows

fn item(id: impl Into<String>, label: impl Into<String>) -> SurfaceSettingItem {
    SurfaceSettingItem::new(id, label)
}

fn action(
    action_id: String,
    destructive: Option<bool>,
    confirmation: Option<(String, String, String)>,
) -> SurfaceSettingInteraction {
    SurfaceSettingInteraction::Action {
        action_id,
        destructive,
        confirmation: confirmation.map(|(title, message, confirm)| SurfaceSettingConfirmation {
            title,
            message,
            confirm_label: confirm,
        }),
    }
}

/// What an inspected release brings: its services and open ports.
fn review_description(report: &PluginInspection) -> Option<String> {
    let mut parts = Vec::new();
    if !report.native_units.is_empty() {
        parts.push(format!("Runs {}.", report.native_units.join(", ")));
    }
    let ports: Vec<String> = report
        .ports
        .allowed_tcp_ports
        .iter()
        .map(|port| format!("TCP {port}"))
        .chain(
            report
                .ports
                .allowed_udp_ports
                .iter()
                .map(|port| format!("UDP {port}")),
        )
        .collect();
    if !ports.is_empty() {
        parts.push(format!("Opens {}.", ports.join(", ")));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// An installed folder: Installed, or Update when its source offers a newer
/// release.
fn installed_row(
    install: &PluginRepositoryInstall,
    label: &str,
    offered: Option<&PluginCatalogEntry>,
    description: Option<String>,
) -> SurfaceSettingItem {
    let newer = offered.filter(|entry| entry.release_version != install.release_version);
    match newer {
        Some(entry) => SurfaceSettingItem {
            value: Some(format!("Update to {}", entry.release_version)),
            description: Some(format!("Version {} is installed.", install.release_version)),
            interaction: Some(action(
                update_action_id(&ReleaseTarget {
                    source_url: install.source_url.clone(),
                    plugin_id: install.id.clone(),
                    release_version: entry.release_version.clone(),
                }),
                None,
                None,
            )),
            ..item(installed_row_id(&install.id), label)
        },
        None => SurfaceSettingItem {
            value: Some("Installed".into()),
            description,
            ..item(installed_row_id(&install.id), label)
        },
    }
}

fn release_row(
    target: ReleaseTarget,
    label: &str,
    facts: &PluginFacts,
    description: Option<String>,
) -> SurfaceSettingItem {
    if let Some(review) = review_for(facts, &target) {
        return SurfaceSettingItem {
            value: Some("Install".into()),
            description: review_description(&review.report).or(description),
            interaction: Some(action(install_action_id(&target), None, None)),
            ..item(release_row_id(&target), label)
        };
    }
    SurfaceSettingItem {
        value: Some("Get".into()),
        description,
        interaction: Some(action(inspect_action_id(&target), None, None)),
        ..item(release_row_id(&target), label)
    }
}

fn catalog_rows(
    url: &str,
    catalog: Option<&CatalogView>,
    installs: &[PluginRepositoryInstall],
    title_of: &dyn Fn(&str) -> String,
    facts: &PluginFacts,
) -> Vec<SurfaceSettingItem> {
    let from_here: Vec<&PluginRepositoryInstall> = installs
        .iter()
        .filter(|install| install.source_url == url)
        .collect();
    let installed_rows = || -> Vec<SurfaceSettingItem> {
        from_here
            .iter()
            .map(|install| installed_row(install, &title_of(&install.id), None, None))
            .collect()
    };
    let status_id = format!("{}:status", repository_row_id(url));
    let entries = match catalog {
        None | Some(CatalogView::Checking) => {
            let mut rows = vec![item(status_id, "Checking for plugins…")];
            rows.extend(installed_rows());
            return rows;
        }
        Some(CatalogView::Unreachable(message)) => {
            let mut rows = vec![SurfaceSettingItem {
                description: Some(message.clone()),
                ..item(status_id, "Can't reach this repository")
            }];
            rows.extend(installed_rows());
            return rows;
        }
        Some(CatalogView::Ready(entries)) => entries,
    };
    let mut rows = Vec::new();
    for entry in entries {
        let label = entry
            .title
            .clone()
            .unwrap_or_else(|| title_of(&entry.plugin_id));
        if let Some(install) = from_here
            .iter()
            .find(|install| install.id == entry.plugin_id)
        {
            rows.push(installed_row(
                install,
                &label,
                Some(entry),
                entry.description.clone(),
            ));
            continue;
        }
        if entry.installed {
            // Installed from another source or as an image's own folder.
            rows.push(SurfaceSettingItem {
                value: Some("Installed".into()),
                description: entry.description.clone(),
                ..item(installed_row_id(&entry.plugin_id), label)
            });
            continue;
        }
        rows.push(release_row(
            ReleaseTarget {
                source_url: url.into(),
                plugin_id: entry.plugin_id.clone(),
                release_version: entry.release_version.clone(),
            },
            &label,
            facts,
            entry.description.clone(),
        ));
    }
    // An install the source no longer lists still shows.
    for install in &from_here {
        if !entries.iter().any(|entry| entry.plugin_id == install.id) {
            rows.push(installed_row(install, &title_of(&install.id), None, None));
        }
    }
    if rows.is_empty() {
        rows.push(item(status_id, "No plugins for this device"));
    }
    rows
}

fn catalog_status(catalog: Option<&CatalogView>) -> String {
    match catalog {
        None | Some(CatalogView::Checking) => "Checking…".into(),
        Some(CatalogView::Unreachable(_)) => "Can't reach it".into(),
        Some(CatalogView::Ready(entries)) => count(entries.len(), "plugin"),
    }
}

pub const PLUGINS_GROUP: &str = "Plugins";
pub const OFFICIAL_GROUP: &str = "Official plugins";
pub const REMOVED_GROUP: &str = "Installed from removed repositories";
pub const OTHER_GROUP: &str = "Other installed plugins";

/// Settings groups for plugins: Plugins, Official plugins, each added
/// repository, removed repositories' installs and other installs.
/// `installed` is `SettingsSnapshot.plugins`: titles. A plugin's credentials
/// are set with `korri plugins credential set` (ADR 0117), not here.
pub fn plugin_setting_groups(
    facts: &PluginFacts,
    installed: Option<&[PluginSetting]>,
) -> Vec<SurfaceSettingGroup> {
    let mut known: BTreeMap<String, String> = installed
        .unwrap_or(&[])
        .iter()
        .map(|plugin| (plugin.id.clone(), plugin.title.clone()))
        .collect();
    if let Read::Ready(value) = &facts.repositories {
        for plugin in &value.other_installs {
            if let Some(title) = plugin.title.as_ref().filter(|title| !title.is_empty()) {
                known.insert(plugin.id.clone(), title.clone());
            }
        }
    }
    for catalog in facts.catalogs.values() {
        if let CatalogView::Ready(entries) = catalog {
            for entry in entries {
                if let Some(title) = entry.title.as_ref().filter(|title| !title.is_empty()) {
                    known.insert(entry.plugin_id.clone(), title.clone());
                }
            }
        }
    }
    let title_of = |id: &str| known.get(id).cloned().unwrap_or_else(|| id.to_owned());
    let add_row = SurfaceSettingItem {
        description: Some("Type the https:// address the plugin maker gave you.".into()),
        interaction: Some(SurfaceSettingInteraction::Text {
            placeholder: Some("https://…".into()),
            max_length: Some(512),
            allow_empty: None,
        }),
        ..item(ADD_REPOSITORY_SETTING, "Add a repository")
    };
    let value = match &facts.repositories {
        Read::Ready(value) => value,
        other => {
            // The official row keeps its place and says where the list stands.
            return vec![SurfaceSettingGroup {
                title: PLUGINS_GROUP.into(),
                items: vec![
                    SurfaceSettingItem {
                        value: Some(
                            if matches!(other, Read::Loading) {
                                "Checking…"
                            } else {
                                "Can't read the list"
                            }
                            .into(),
                        ),
                        description: match other {
                            Read::Failed(message) => Some(message.clone()),
                            _ => None,
                        },
                        ..item(OFFICIAL_REPOSITORY_ROW, "Official plugins")
                    },
                    add_row,
                ],
            }];
        }
    };
    let mut hub_items = vec![match &value.official {
        None => SurfaceSettingItem {
            value: Some("Not set up yet".into()),
            description: Some("Korri's own plugins will appear here.".into()),
            ..item(OFFICIAL_REPOSITORY_ROW, "Official plugins")
        },
        Some(official) => SurfaceSettingItem {
            value: Some(catalog_status(facts.catalogs.get(official))),
            description: Some("Always here. It can't be removed.".into()),
            ..item(OFFICIAL_REPOSITORY_ROW, "Official plugins")
        },
    }];
    hub_items.extend(value.user_added.iter().map(|url| SurfaceSettingItem {
        value: Some(catalog_status(facts.catalogs.get(url))),
        ..item(repository_row_id(url), repository_name(url))
    }));
    hub_items.push(add_row);
    let mut groups = vec![SurfaceSettingGroup {
        title: PLUGINS_GROUP.into(),
        items: hub_items,
    }];
    if let Some(official) = &value.official {
        groups.push(SurfaceSettingGroup {
            title: OFFICIAL_GROUP.into(),
            items: catalog_rows(
                official,
                facts.catalogs.get(official),
                &value.repository_installs,
                &title_of,
                facts,
            ),
        });
    }
    for url in &value.user_added {
        let from_here = value
            .repository_installs
            .iter()
            .filter(|install| &install.source_url == url)
            .count();
        let name = repository_name(url);
        let message = match from_here {
            0 => format!("Korri stops showing plugins from {name}. You can add it again later."),
            1 => format!("Korri stops showing plugins from {name}. The plugin you installed from it stays, under \"{REMOVED_GROUP}\"."),
            n => format!("Korri stops showing plugins from {name}. The {n} plugins you installed from it stay, under \"{REMOVED_GROUP}\"."),
        };
        let mut items = catalog_rows(
            url,
            facts.catalogs.get(url),
            &value.repository_installs,
            &title_of,
            facts,
        );
        items.push(SurfaceSettingItem {
            interaction: Some(action(
                remove_repository_action_id(url),
                Some(true),
                Some(("Remove this repository?".into(), message, "Remove".into())),
            )),
            ..item(remove_repository_action_id(url), "Remove this repository")
        });
        groups.push(SurfaceSettingGroup { title: name, items });
    }
    let configured = configured_repositories(value);
    let removed: Vec<SurfaceSettingItem> = value
        .repository_installs
        .iter()
        .filter(|install| !configured.contains(&install.source_url))
        .map(|install| {
            installed_row(
                install,
                &title_of(&install.id),
                None,
                Some(format!("From {}", repository_name(&install.source_url))),
            )
        })
        .collect();
    if !removed.is_empty() {
        groups.push(SurfaceSettingGroup {
            title: REMOVED_GROUP.into(),
            items: removed,
        });
    }
    if !value.other_installs.is_empty() {
        groups.push(SurfaceSettingGroup {
            title: OTHER_GROUP.into(),
            items: value
                .other_installs
                .iter()
                .map(|plugin| SurfaceSettingItem {
                    value: Some("Installed".into()),
                    ..item(
                        installed_row_id(&plugin.id),
                        plugin.title.as_deref().unwrap_or(&plugin.id),
                    )
                })
                .collect(),
        });
    }
    groups
}

/// JavaScript `localeCompare(..., { numeric: true })` for version labels.
pub fn natural_compare(left: &str, right: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (left.chars().peekable(), right.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(digit) = a.peek().copied().filter(char::is_ascii_digit) {
                    na.push(digit);
                    a.next();
                }
                let mut nb = String::new();
                while let Some(digit) = b.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(digit);
                    b.next();
                }
                let (na, nb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ordering = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
                if ordering != std::cmp::Ordering::Equal {
                    return ordering;
                }
            }
            (Some(x), Some(y)) => {
                let ordering = x.to_lowercase().cmp(y.to_lowercase());
                if ordering != std::cmp::Ordering::Equal {
                    return ordering;
                }
                a.next();
                b.next();
            }
        }
    }
}

// ---------------------------------------------------------------- controller

/// What the controller reads and changes: its facts, the settings status,
/// the shared settings lock, and who re-reads after a change.
pub struct PluginsHost {
    pub facts: Box<dyn Fn() -> PluginFacts + Send + Sync>,
    pub publish: Box<dyn Fn(PluginFacts) + Send + Sync>,
    pub status: Box<dyn Fn(SurfaceSettingsStatus) + Send + Sync>,
    pub busy_get: Box<dyn Fn() -> bool + Send + Sync>,
    pub busy_set: Box<dyn Fn(bool) + Send + Sync>,
    pub changed: Box<dyn Fn() + Send + Sync>,
}

pub struct PluginsController {
    korrid: Korrid,
    host: PluginsHost,
    read_seq: Mutex<u64>,
}

type Done<T> =
    Box<dyn FnOnce(Arc<PluginsController>, T) -> futures::future::BoxFuture<'static, ()> + Send>;
type Refused = Box<dyn FnOnce(Arc<PluginsController>, &RpcFailure) -> bool + Send>;

impl PluginsController {
    pub fn new(korrid: Korrid, host: PluginsHost) -> Arc<Self> {
        Arc::new(Self {
            korrid,
            host,
            read_seq: Mutex::new(0),
        })
    }

    fn update(&self, change: impl FnOnce(PluginFacts) -> PluginFacts) {
        (self.host.publish)(change((self.host.facts)()));
    }

    fn problem(&self, setting_id: &str, message: &str) {
        (self.host.status)(SurfaceSettingsStatus::Problem {
            setting_id: setting_id.into(),
            message: message.into(),
        });
    }

    fn idle(&self) {
        (self.host.status)(SurfaceSettingsStatus::Idle);
    }

    /// Start one locked operation on `setting_id`; false when another runs.
    fn begin(&self, setting_id: &str) -> bool {
        if (self.host.busy_get)() {
            return false;
        }
        (self.host.busy_set)(true);
        (self.host.status)(SurfaceSettingsStatus::Saving {
            setting_id: setting_id.into(),
        });
        true
    }

    /// One locked operation: the row saves while `call` runs.
    fn locked<T: Send + 'static>(
        self: &Arc<Self>,
        setting_id: String,
        call: futures::future::BoxFuture<'static, Result<T, RpcFailure>>,
        done: Done<T>,
        refused: Option<Refused>,
    ) {
        if !self.begin(&setting_id) {
            return;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = call.await;
            (this.host.busy_set)(false);
            match outcome {
                Err(failure) => {
                    let handled =
                        refused.is_some_and(|refused| refused(Arc::clone(&this), &failure));
                    if !handled {
                        this.problem(&setting_id, &failure.message);
                    }
                }
                Ok(payload) => done(Arc::clone(&this), payload).await,
            }
        });
    }

    /// Read the repositories, then every configured catalog.
    pub async fn refresh(&self) {
        let seq = {
            let mut seq = self.read_seq.lock().expect("plugins poisoned");
            *seq += 1;
            *seq
        };
        let current = || *self.read_seq.lock().expect("plugins poisoned") == seq;
        let outcome = ask!(
            self.korrid,
            Route,
            PluginRepositories,
            PluginRepositoriesRequest {},
            PluginRepositoriesOutcome
        );
        if !current() {
            return;
        }
        let repositories = match &outcome {
            PluginRepositoriesOutcome::Ok(value) => Some(value.clone()),
            PluginRepositoriesOutcome::Err(_) => None,
        };
        self.update(|facts| with_repositories(facts, outcome));
        let Some(repositories) = repositories else {
            return;
        };
        let urls = configured_repositories(&repositories);
        self.update(|facts| checking_catalogs(facts, &urls));
        // One at a time: korrid serves plugin requests in turn.
        for url in urls {
            if !current() {
                return;
            }
            let outcome = ask!(
                self.korrid,
                Route,
                PluginCatalog,
                PluginRepositoryRequest { url: url.clone() },
                PluginCatalogOutcome
            );
            if !current() {
                return;
            }
            self.update(|facts| with_catalog(facts, &url, outcome));
        }
    }

    fn add_repository(self: &Arc<Self>, typed: &str) {
        let Some(url) = https_address(typed) else {
            if !(self.host.busy_get)() {
                self.problem(ADD_REPOSITORY_SETTING, INVALID_ADDRESS);
            }
            return;
        };
        let korrid = self.korrid.clone();
        self.locked(
            ADD_REPOSITORY_SETTING.into(),
            Box::pin(async move {
                match ask!(
                    korrid,
                    Route,
                    PluginRepositoryAdd,
                    PluginRepositoryRequest { url },
                    PluginRepositoryAddOutcome
                ) {
                    PluginRepositoryAddOutcome::Ok(result) => Ok(result),
                    PluginRepositoryAddOutcome::Err(failure) => Err(failure),
                }
            }),
            Box::new(|this, result| {
                Box::pin(async move {
                    if result == PluginRepositoryAddResult::AlreadyPresent {
                        this.problem(ADD_REPOSITORY_SETTING, ALREADY_ADDED);
                        return;
                    }
                    this.idle();
                    this.refresh().await;
                })
            }),
            None,
        );
    }

    fn remove_repository(self: &Arc<Self>, url: String) {
        let korrid = self.korrid.clone();
        let removed = url.clone();
        // NotFound: it is already gone, which is what the person asked for.
        self.locked(
            remove_repository_action_id(&url),
            Box::pin(async move {
                match ask!(
                    korrid,
                    Route,
                    PluginRepositoryRemove,
                    PluginRepositoryRequest { url },
                    PluginRepositoryRemoveOutcome
                ) {
                    PluginRepositoryRemoveOutcome::Ok(_) => Ok(()),
                    PluginRepositoryRemoveOutcome::Err(failure) => Err(failure),
                }
            }),
            Box::new(move |this, ()| {
                Box::pin(async move {
                    this.idle();
                    this.update(|facts| without_repository(facts, &removed));
                    this.refresh().await;
                })
            }),
            None,
        );
    }

    async fn inspect_now(
        korrid: Korrid,
        target: ReleaseTarget,
    ) -> Result<PluginInspection, RpcFailure> {
        match ask!(
            korrid,
            Route,
            PluginInspect,
            PluginInspectRequest {
                url: target.source_url,
                plugin_id: target.plugin_id,
                release_version: target.release_version
            },
            PluginInspectOutcome
        ) {
            PluginInspectOutcome::Ok(report) => Ok(report),
            PluginInspectOutcome::Err(failure) => Err(failure),
        }
    }

    fn inspect(self: &Arc<Self>, target: ReleaseTarget) {
        // korrid downloads and verifies the release before it reports.
        let row = row_id_for_release(&(self.host.facts)(), &target);
        let reviewed = target.clone();
        self.locked(
            row,
            Box::pin(Self::inspect_now(self.korrid.clone(), target)),
            Box::new(move |this, report| {
                Box::pin(async move {
                    this.update(|facts| with_review(facts, &reviewed, report));
                    this.idle();
                })
            }),
            None,
        );
    }

    /// Install the inspected release. Its folder is on once it is installed.
    fn install(self: &Arc<Self>, target: ReleaseTarget) {
        let facts = (self.host.facts)();
        // Nothing was inspected for this release: nobody saw what it brings.
        let Some(review) = review_for(&facts, &target).cloned() else {
            return;
        };
        let korrid = self.korrid.clone();
        let this = Arc::clone(self);
        self.locked(
            row_id_for_release(&facts, &target),
            Box::pin(async move {
                match ask!(
                    korrid,
                    Route,
                    PluginInstall,
                    PluginInstallRequest {
                        url: review.target.source_url.clone(),
                        plugin_id: review.target.plugin_id.clone(),
                        release_version: review.target.release_version.clone(),
                    },
                    PluginChangeOutcome
                ) {
                    PluginChangeOutcome::Err(failure) => Err(failure),
                    PluginChangeOutcome::Ok(_) => {
                        this.update(|facts| without_report(facts, &target));
                        Ok(())
                    }
                }
            }),
            Box::new(|this, ()| {
                Box::pin(async move {
                    this.idle();
                    (this.host.changed)();
                })
            }),
            None,
        );
    }

    /// The release the source offers now, from the folder's own source.
    fn update_to(self: &Arc<Self>, target: ReleaseTarget) {
        let korrid = self.korrid.clone();
        self.locked(
            installed_row_id(&target.plugin_id),
            Box::pin(async move {
                match ask!(
                    korrid,
                    Route,
                    PluginUpdate,
                    PluginUpdateRequest {
                        plugin_id: target.plugin_id,
                        release_version: target.release_version,
                    },
                    PluginChangeOutcome
                ) {
                    PluginChangeOutcome::Ok(_) => Ok(()),
                    PluginChangeOutcome::Err(failure) => Err(failure),
                }
            }),
            Box::new(|this, ()| {
                Box::pin(async move {
                    this.idle();
                    (this.host.changed)();
                })
            }),
            None,
        );
    }

    /// A setting-local action. False when the id is not a plugin action.
    pub fn run(self: &Arc<Self>, action_id: &str) -> bool {
        match plugin_action_from(action_id) {
            None => false,
            Some(action) => {
                match action {
                    PluginAction::Remove(url) => self.remove_repository(url),
                    PluginAction::Inspect(target) => self.inspect(target),
                    PluginAction::Install(target) => self.install(target),
                    PluginAction::Update(target) => self.update_to(target),
                }
                true
            }
        }
    }

    /// A setting change. False when the id is not a plugin setting.
    pub fn change(self: &Arc<Self>, setting_id: &str, value: &str) -> bool {
        if !is_plugin_setting_id(setting_id) {
            return false;
        }
        if let Some(PluginChange::AddRepository(url)) = plugin_change_from(setting_id, value) {
            self.add_repository(&url);
        }
        true
    }
}

/// The release of `plugin_id` to install: the newest version any configured
/// repository offers.
pub fn newest_release(facts: &PluginFacts, plugin_id: &str) -> Option<ReleaseTarget> {
    let mut offers: Vec<ReleaseTarget> = Vec::new();
    for (source_url, catalog) in &facts.catalogs {
        if let CatalogView::Ready(entries) = catalog {
            for entry in entries {
                if entry.plugin_id == plugin_id {
                    offers.push(ReleaseTarget {
                        source_url: source_url.clone(),
                        plugin_id: plugin_id.into(),
                        release_version: entry.release_version.clone(),
                    });
                }
            }
        }
    }
    offers.sort_by(|a, b| natural_compare(&b.release_version, &a.release_version));
    offers.into_iter().next()
}
