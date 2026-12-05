//! Durable one-launch TOML and INI recovery, using the native writer's
//! before/after text. Receipts belong to accountRoot and are never sent to a
//! plugin or put in argv.
//!
//! A launch's native writes run in two steps that a caller can separate:
//! [`Transaction::prepare`] recovers what an earlier launch left and takes
//! this launch's leases, and [`Transaction::apply`] writes. [`Transaction::restore`]
//! puts one-launch values back. Every runner calls [`Transaction::begin`]
//! (both steps) before the game starts and [`Transaction::finish`] after it
//! ends; a Steam Cloud game applies after Steam's launch download and
//! restores before its exit upload (ADR 0101).
use super::{native_ini, native_toml, ProvisionedFile};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Item, Table};

const DIRECTORY: &str = ".korri-native-config";
const MAX_RECEIPT_BYTES: u64 = 16 * 1024 * 1024;

/// Counterfactual effects from the same callback and display, not a second key map.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OneLaunchToml {
    pub persistent: ProvisionedFile,
    pub effective: ProvisionedFile,
}

/// The INI form of [`OneLaunchToml`]: each side is one merged fragment.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OneLaunchIni {
    pub persistent: ProvisionedFile,
    pub effective: ProvisionedFile,
}

/// Every native configuration write of one launch: the persistent
/// fragments of the plan, then the one-launch changes on top of them.
#[derive(Clone, Debug, Default)]
pub(crate) struct NativeWrites {
    pub toml: Vec<ProvisionedFile>,
    pub temporary_toml: Vec<OneLaunchToml>,
    pub ini: Vec<ProvisionedFile>,
    pub temporary_ini: Vec<OneLaunchIni>,
}

/// One file update of a launch, with its format and kind.
#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub update: &'a ProvisionedFile,
    pub ini: bool,
    pub one_launch: bool,
}

impl NativeWrites {
    /// Every update: persistent TOML, one-launch TOML, persistent INI,
    /// one-launch INI (the effective side), in that order.
    pub(crate) fn targets(&self) -> impl Iterator<Item = Target<'_>> {
        let target = |ini, one_launch| {
            move |update| Target {
                update,
                ini,
                one_launch,
            }
        };
        self.toml
            .iter()
            .map(target(false, false))
            .chain(
                self.temporary_toml
                    .iter()
                    .map(|change| &change.effective)
                    .map(target(false, true)),
            )
            .chain(self.ini.iter().map(target(true, false)))
            .chain(
                self.temporary_ini
                    .iter()
                    .map(|change| &change.effective)
                    .map(target(true, true)),
            )
    }

    /// No write at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.targets().next().is_none()
    }
}

/// The format of a receipt's text. Every receipt names it.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Format {
    Toml,
    Ini,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    format: Format,
    original: ProvisionedFile,
    applied: ProvisionedFile,
}

struct Lease {
    _file: fs::File,
    receipt: PathBuf,
}

pub(crate) struct Transaction {
    account: PathBuf,
    writes: NativeWrites,
    leases: Vec<Lease>,
    applied: bool,
    finished: bool,
}

fn document(text: &str) -> Result<DocumentMut, String> {
    text.parse()
        .map_err(|_| "native TOML recovery document is invalid".into())
}

fn semantic(item: &Item) -> Result<toml::Value, String> {
    let mut one = DocumentMut::new();
    one["value"] = item.clone();
    let value: toml::Value =
        toml::from_str(&one.to_string()).map_err(|_| "native TOML value is invalid".to_owned())?;
    value
        .get("value")
        .cloned()
        .ok_or_else(|| "missing native TOML value".into())
}

fn leaves(doc: &DocumentMut) -> Result<BTreeMap<Vec<String>, Item>, String> {
    fn walk(table: &Table, path: &mut Vec<String>, out: &mut BTreeMap<Vec<String>, Item>) {
        for (key, item) in table {
            path.push(key.into());
            if let Item::Table(table) = item {
                walk(table, path, out);
            } else {
                out.insert(path.clone(), item.clone());
            }
            path.pop();
        }
    }
    let mut result = BTreeMap::new();
    walk(doc.as_table(), &mut Vec::new(), &mut result);
    Ok(result)
}
fn equal(a: Option<&Item>, b: Option<&Item>) -> Result<bool, String> {
    match (a, b) {
        (None, None) => Ok(true),
        (Some(a), Some(b)) => {
            let (a, b) = (semantic(a)?, semantic(b)?);
            // TOML permits nan. Matching config values must remain restorable
            // even though IEEE arithmetic says NaN is unequal to itself.
            Ok(
                matches!((&a, &b), (toml::Value::Float(a), toml::Value::Float(b)) if a.is_nan() && b.is_nan())
                    || a == b,
            )
        }
        _ => Ok(false),
    }
}
fn set(table: &mut Table, path: &[String], value: Option<&Item>) -> Result<(), String> {
    if path.len() == 1 {
        if let Some(value) = value {
            let mut value = value.clone();
            if let (Some(old), Some(new)) = (
                table.get(&path[0]).and_then(Item::as_value),
                value.as_value_mut(),
            ) {
                *new.decor_mut() = old.decor().clone();
            }
            if let Some(old) = table.get_mut(&path[0]) {
                if !old.is_value() {
                    return Err("native TOML update conflicts with an existing table".into());
                }
                *old = value;
            } else {
                table.insert(&path[0], value);
            }
        } else {
            table.remove(&path[0]);
        }
        return Ok(());
    }
    if !table.contains_key(&path[0]) {
        if value.is_none() {
            return Ok(());
        }
        table.insert(&path[0], Item::Table(Table::new()));
    }
    let child = table
        .get_mut(&path[0])
        .and_then(Item::as_table_mut)
        .ok_or("native TOML table changed shape during the launch")?;
    set(child, &path[1..], value)
}

/// Restore only changed leaves still equal to the applied state. Other keys and
/// later menu edits survive, including keys absent before the temporary change.
fn restore_text(original: &str, applied: &str, current: &str) -> Result<String, String> {
    let before = leaves(&document(original)?)?;
    let after = leaves(&document(applied)?)?;
    let mut current_doc = document(current)?;
    let now = leaves(&current_doc)?;
    for path in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        if !equal(before.get(path), after.get(path))? && equal(now.get(path), after.get(path))? {
            let mut parent = current_doc.as_table();
            let mut intact = true;
            for segment in &path[..path.len() - 1] {
                if let Some(table) = parent.get(segment).and_then(Item::as_table) {
                    parent = table;
                } else {
                    intact = false;
                    break;
                }
            }
            if !intact {
                continue;
            } // A later edit removed/replaced the whole section.
            set(current_doc.as_table_mut(), path, before.get(path))?;
        }
    }
    Ok(current_doc.to_string())
}

/// Merge each program's native fragments in effect order before comparing plans.
fn grouped(updates: &[ProvisionedFile]) -> Result<BTreeMap<String, DocumentMut>, String> {
    let mut result = BTreeMap::new();
    for update in updates {
        native_toml::validate(update)?;
        let doc = result
            .entry(update.path.clone())
            .or_insert_with(DocumentMut::new);
        native_toml::merge(doc.as_table_mut(), document(&update.content)?.as_table())?;
    }
    Ok(result)
}
pub(super) fn changes(
    persistent: &[ProvisionedFile],
    effective: &[ProvisionedFile],
) -> Result<Vec<OneLaunchToml>, String> {
    let before = grouped(persistent)?;
    let after = grouped(effective)?;
    let mut result = Vec::new();
    for path in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        if before.contains_key(path) && !after.contains_key(path) {
            return Err("one-launch native effects must retain their file targets; use an empty TOML fragment when clearing settings".into());
        }
        let original = before
            .get(path)
            .map(ToString::to_string)
            .unwrap_or_default();
        let applied = after.get(path).map(ToString::to_string).unwrap_or_default();
        let a = leaves(&document(&original)?)?;
        let b = leaves(&document(&applied)?)?;
        let mut different = false;
        for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
            different |= !equal(a.get(key), b.get(key))?;
        }
        if different {
            result.push(OneLaunchToml {
                persistent: ProvisionedFile {
                    path: path.clone(),
                    content: original,
                },
                effective: ProvisionedFile {
                    path: path.clone(),
                    content: applied,
                },
            });
        }
    }
    Ok(result)
}

/// The INI form of [`changes`]: each target's persistent and effective
/// fragments, merged in effect order, where the effective one sets a key to
/// another value. A target or key only the persistent plan names keeps its
/// value for the launch (`native_ini::differences`), so an effective plan
/// may leave a target out.
pub(super) fn ini_changes(
    persistent: &[ProvisionedFile],
    effective: &[ProvisionedFile],
) -> Result<Vec<OneLaunchIni>, String> {
    let before = native_ini::grouped(persistent)?;
    let after = native_ini::grouped(effective)?;
    let mut result = Vec::new();
    let empty = Vec::new();
    for path in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let a = before.get(path).unwrap_or(&empty);
        let b = after.get(path).unwrap_or(&empty);
        if !native_ini::differences(a, b).is_empty() {
            result.push(OneLaunchIni {
                persistent: ProvisionedFile {
                    path: path.clone(),
                    content: native_ini::render(a),
                },
                effective: ProvisionedFile {
                    path: path.clone(),
                    content: native_ini::render(b),
                },
            });
        }
    }
    Ok(result)
}

fn directory(account: &Path, create: bool) -> Result<Option<PathBuf>, String> {
    let path = account.join(DIRECTORY);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.is_dir()
                || metadata.uid() != unsafe { libc::geteuid() }
                || metadata.mode() & 0o077 != 0
            {
                return Err(
                    "native recovery directory must be private and owned by the runtime user"
                        .into(),
                );
            }
            Ok(Some(path))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !create => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .map_err(|e| e.to_string())?;
            sync_dir(account)?;
            Ok(Some(path))
        }
        Err(e) => Err(e.to_string()),
    }
}
fn key(account: &Path, update: &ProvisionedFile) -> Result<String, String> {
    native_toml::validate_location(account, update)?;
    let root = account.canonicalize().map_err(|e| e.to_string())?;
    let path = Path::new(&update.path)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if path == root || !path.starts_with(root) {
        return Err("native recovery path escapes accountRoot".into());
    }
    Ok(hex::encode(Sha256::digest(path.as_os_str().as_bytes())))
}
fn acquire(dir: &Path, key: &str) -> Result<Option<Lease>, String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(format!("{key}.lock")))
        .map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err("invalid native configuration lease".into());
    }
    use std::os::fd::AsRawFd;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = std::io::Error::last_os_error();
        if error.kind() == std::io::ErrorKind::WouldBlock {
            return Ok(None);
        }
        return Err(error.to_string());
    }
    Ok(Some(Lease {
        _file: file,
        receipt: dir.join(format!("{key}.json")),
    }))
}
fn sync_dir(path: &Path) -> Result<(), String> {
    fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|e| e.to_string())
}
fn write_receipt(path: &Path, receipt: &Receipt) -> Result<(), String> {
    let bytes = serde_json::to_vec(receipt).map_err(|_| "cannot encode native recovery receipt")?;
    if bytes.len() as u64 > MAX_RECEIPT_BYTES {
        return Err("native recovery receipt is too large".into());
    }
    let parent = path.parent().ok_or("receipt has no parent")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    file.persist_noclobber(path)
        .map_err(|_| "native recovery receipt already exists".to_owned())?;
    sync_dir(parent)
}
fn recover(account: &Path, lease: &Lease) -> Result<(), String> {
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lease.receipt)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err("invalid native recovery receipt ownership".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_RECEIPT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_RECEIPT_BYTES {
        return Err("native recovery receipt is too large".into());
    }
    let receipt: Receipt = serde_json::from_slice(&bytes)
        .map_err(|_| "native recovery receipt is invalid; no values were discarded")?;
    let account = account.canonicalize().map_err(|e| e.to_string())?;
    native_toml::validate_location(&account, &receipt.original)?;
    let path = Path::new(&receipt.original.path);
    let expected = hex::encode(Sha256::digest(path.as_os_str().as_bytes()));
    if receipt.original.path != receipt.applied.path
        || lease.receipt.file_stem().and_then(|s| s.to_str()) != Some(&expected)
    {
        return Err("native recovery receipt does not match its file".into());
    }
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // Deleting the file is a later edit too. Never recreate it, but
            // retain the receipt: it can be the last copy of the original.
            let archive = lease
                .receipt
                .with_extension(format!("removed-{:016x}.bak", rand::random::<u64>()));
            fs::hard_link(&lease.receipt, archive).map_err(|e| e.to_string())?;
            sync_dir(lease.receipt.parent().unwrap())?;
            fs::remove_file(&lease.receipt).map_err(|e| e.to_string())?;
            return sync_dir(lease.receipt.parent().unwrap());
        }
        Err(error) => return Err(error.to_string()),
        Ok(_) => {}
    }
    if path.canonicalize().map_err(|e| e.to_string())? != path {
        return Err("native recovery target changed identity".into());
    }
    match receipt.format {
        Format::Toml => {
            let current = native_toml::read_checked(&account, path)?;
            let restored = restore_text(
                &receipt.original.content,
                &receipt.applied.content,
                &current,
            )?;
            native_toml::write_checked(&account, path, &current, &restored)?;
        }
        Format::Ini => {
            let (bytes, current) = native_ini::read_checked(&account, path)?;
            let restored = native_ini::restore(
                &receipt.original.content,
                &receipt.applied.content,
                &current,
            )?;
            native_ini::write_checked(&account, path, &bytes, &restored)?;
        }
    }
    fs::remove_file(&lease.receipt).map_err(|e| e.to_string())?;
    sync_dir(lease.receipt.parent().unwrap())
}

impl Transaction {
    /// Validate, recover every receipt an earlier launch left under
    /// `account`, and take a lease on each of this launch's targets. Writes
    /// nothing of this launch.
    pub(crate) fn prepare(account: &Path, writes: NativeWrites) -> Result<Self, String> {
        if !account.is_absolute() {
            return Err("accountRoot must be absolute".into());
        }
        for update in &writes.toml {
            native_toml::validate(update)?;
            native_toml::validate_location(account, update)?;
        }
        for change in &writes.temporary_toml {
            if change.persistent.path != change.effective.path {
                return Err("temporary native file target changed".into());
            }
            native_toml::validate(&change.persistent)?;
            native_toml::validate(&change.effective)?;
            native_toml::validate_location(account, &change.effective)?;
        }
        for update in &writes.ini {
            native_ini::validate(update)?;
            native_ini::validate_location(account, update)?;
        }
        for change in &writes.temporary_ini {
            if change.persistent.path != change.effective.path {
                return Err("temporary native file target changed".into());
            }
            native_ini::validate(&change.persistent)?;
            native_ini::validate(&change.effective)?;
            native_ini::validate_location(account, &change.effective)?;
        }
        let toml_targets: BTreeSet<&str> = writes
            .targets()
            .filter(|target| !target.ini)
            .map(|target| target.update.path.as_str())
            .collect();
        if writes
            .targets()
            .any(|target| target.ini && toml_targets.contains(target.update.path.as_str()))
        {
            return Err("a native file cannot take both TOML and INI updates".into());
        }
        let mut transaction = Self {
            account: account.into(),
            writes,
            leases: Vec::new(),
            applied: false,
            finished: false,
        };
        // Recovery also runs when this launch authors no settings at all.
        if let Some(dir) = directory(account, false)? {
            for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
                let path = entry.map_err(|e| e.to_string())?.path();
                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid recovery receipt name")?;
                if name.len() != 64 || !name.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err("invalid recovery receipt name".into());
                }
                if let Some(lease) = acquire(&dir, name)? {
                    recover(account, &lease)?;
                }
            }
        }
        let writes = &transaction.writes;
        let updates: Vec<&ProvisionedFile> = writes.targets().map(|target| target.update).collect();
        if updates.is_empty() {
            return Ok(transaction);
        }
        let dir = directory(account, true)?.unwrap();
        let mut targets = BTreeMap::new();
        for update in updates {
            targets.insert(key(account, update)?, update.path.clone());
        }
        for name in targets.keys() {
            let lease = acquire(&dir, name)?
                .ok_or("this native configuration is still used by another launch")?;
            recover(account, &lease)?;
            transaction.leases.push(lease);
        }
        Ok(transaction)
    }

    /// Write this launch's values: persistent fragments directly, one-launch
    /// changes with a durable receipt first. Applies once.
    pub(crate) fn apply(&mut self) -> Result<(), String> {
        if self.applied {
            return Err("this launch's native configuration is already applied".into());
        }
        self.applied = true;
        let account = self.account.clone();
        let account = account.as_path();
        for update in &self.writes.toml {
            native_toml::apply(account, update)?;
        }
        for update in &self.writes.ini {
            native_ini::apply(account, update)?;
        }
        for change in &self.writes.temporary_toml {
            let path = Path::new(&change.effective.path);
            let original = native_toml::read_checked(account, path)?;
            let mut applied = document(&original)?;
            let before = leaves(&document(&change.persistent.content)?)?;
            let after = leaves(&document(&change.effective.content)?)?;
            for key in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
                if !equal(before.get(key), after.get(key))? {
                    set(applied.as_table_mut(), key, after.get(key))?;
                }
            }
            let applied = applied.to_string();
            if applied == original {
                continue;
            }
            self.write_receipt(Format::Toml, &change.effective, &original, &applied)?;
            native_toml::write_checked(account, path, &original, &applied)?;
        }
        for change in &self.writes.temporary_ini {
            let path = Path::new(&change.effective.path);
            let (bytes, original) = native_ini::read_checked(account, path)?;
            let mut applied = original.clone();
            let before = native_ini::grouped(std::slice::from_ref(&change.persistent))?;
            let after = native_ini::grouped(std::slice::from_ref(&change.effective))?;
            let empty = Vec::new();
            let before = before.values().next().unwrap_or(&empty);
            let after = after.values().next().unwrap_or(&empty);
            for change in native_ini::differences(before, after) {
                applied.set(&change.section, &change.key, Some(&change.value))?;
            }
            if applied == original {
                continue;
            }
            self.write_receipt(
                Format::Ini,
                &change.effective,
                &original.text(),
                &applied.text(),
            )?;
            native_ini::write_checked(account, path, &bytes, &applied)?;
        }
        Ok(())
    }

    fn write_receipt(
        &self,
        format: Format,
        target: &ProvisionedFile,
        original: &str,
        applied: &str,
    ) -> Result<(), String> {
        let name = key(&self.account, target)?;
        let lease = self
            .leases
            .iter()
            .find(|l| l.receipt.file_stem().and_then(|s| s.to_str()) == Some(&name))
            .ok_or("native configuration target has no lease")?;
        let canonical = Path::new(&target.path)
            .canonicalize()
            .map_err(|e| e.to_string())?
            .into_os_string()
            .into_string()
            .map_err(|_| "native configuration path must be UTF-8")?;
        write_receipt(
            &lease.receipt,
            &Receipt {
                format,
                original: ProvisionedFile {
                    path: canonical.clone(),
                    content: original.into(),
                },
                applied: ProvisionedFile {
                    path: canonical,
                    content: applied.into(),
                },
            },
        )
    }

    /// [`Transaction::prepare`], then [`Transaction::apply`]. A failed write
    /// restores what this launch already wrote.
    pub(crate) fn begin(account: &Path, writes: NativeWrites) -> Result<Self, String> {
        let mut transaction = Self::prepare(account, writes)?;
        transaction.apply()?;
        Ok(transaction)
    }

    /// Put back each one-launch value that still holds what this launch
    /// wrote. Later edits survive. The leases stay held until `finish`.
    pub(crate) fn restore(&self) -> Result<(), String> {
        let mut first = None;
        for lease in &self.leases {
            if let Err(error) = recover(&self.account, lease) {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Restore and release the leases.
    pub(crate) fn finish(mut self) -> Result<(), String> {
        let result = self.restore();
        self.finished = true;
        result
    }
}
impl Drop for Transaction {
    fn drop(&mut self) {
        if !self.finished {
            if let Err(error) = self.restore() {
                eprintln!("native configuration recovery remains pending: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn update(path: &Path, content: &str) -> ProvisionedFile {
        ProvisionedFile {
            path: path.display().to_string(),
            content: content.into(),
        }
    }
    fn toml(persistent: &[ProvisionedFile], temporary: &[OneLaunchToml]) -> NativeWrites {
        NativeWrites {
            toml: persistent.to_vec(),
            temporary_toml: temporary.to_vec(),
            ..Default::default()
        }
    }
    #[test]
    fn a_temporary_nan_restores_like_other_valid_toml_scalars() {
        let restored = restore_text("value = 1.0\n", "value = nan\n", "value = nan\n").unwrap();
        assert_eq!(restored, "value = 1.0\n");
        assert_eq!(
            restore_text("value = 1.0\n", "value = nan\n", "value = 3.0\n").unwrap(),
            "value = 3.0\n"
        );
    }

    #[test]
    fn one_launch_reverts_to_permanent_values_without_reverting_menu_edits() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        fs::write(
            &path,
            "# owner\n[video]\nscale = 1\n[audio]\nvolume = 0.5\n",
        )
        .unwrap();
        let base = vec![update(&path, "[video]\nscale = 2\n")];
        let effective = vec![update(&path, "[video]\nscale = 4\nextra = true\n")];
        let tx = Transaction::begin(
            root.path(),
            toml(&base, &changes(&base, &effective).unwrap()),
        )
        .unwrap();
        let text = fs::read_to_string(&path)
            .unwrap()
            .replace("volume = 0.5", "volume = 0.75");
        fs::write(&path, text).unwrap();
        tx.finish().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("scale = 2"));
        assert!(text.contains("volume = 0.75"));
        assert!(!text.contains("extra ="));
        assert!(text.starts_with("# owner"));
    }
    #[test]
    fn a_later_menu_value_wins_over_rollback_and_cleared_keys_return() {
        let before = "[video]\nscale = 2\nvsync = true\n";
        let applied = "[video]\nscale = 4\n";
        let current = "[video]\nscale = 6 # edited in menu\n";
        let restored = restore_text(before, applied, current).unwrap();
        assert!(restored.contains("scale = 6 # edited in menu"));
        assert!(restored.contains("vsync = true"));
    }
    #[test]
    fn recovery_with_no_new_settings_repairs_an_interrupted_write() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        let before = "[video]\nscale = 1\n";
        let after = "[video]\nscale = 4\n";
        fs::write(&path, after).unwrap();
        let dir = directory(root.path(), true).unwrap().unwrap();
        let value = update(&path, before);
        let lease = acquire(&dir, &key(root.path(), &value).unwrap())
            .unwrap()
            .unwrap();
        write_receipt(
            &lease.receipt,
            &Receipt {
                format: Format::Toml,
                original: value,
                applied: update(&path, after),
            },
        )
        .unwrap();
        drop(lease);
        Transaction::begin(root.path(), NativeWrites::default())
            .unwrap()
            .finish()
            .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), before);
    }
    #[test]
    fn recovery_never_changes_a_file_while_its_launch_holds_the_lease() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        fs::write(&path, "x = 1\n").unwrap();
        let update = update(&path, "x = 4\n");
        let temp = changes(&[], std::slice::from_ref(&update)).unwrap();
        let active = Transaction::begin(root.path(), toml(&[], &temp)).unwrap();
        Transaction::begin(root.path(), NativeWrites::default())
            .unwrap()
            .finish()
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "x = 4\n");
        assert!(Transaction::begin(root.path(), toml(&[update], &[])).is_err());
        active.finish().unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "x = 1\n");
    }
    #[test]
    fn temporary_writes_refuse_structural_conflicts_without_losing_child_keys() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        let original = "[video.scale]\nowned = 1\n";
        fs::write(&path, original).unwrap();
        let temp = changes(&[], &[update(&path, "[video]\nscale = 4\n")]).unwrap();
        assert!(Transaction::begin(root.path(), toml(&[], &temp)).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }
    #[test]
    fn recovery_preserves_a_removed_section_or_a_deleted_file() {
        assert_eq!(
            restore_text("[video]\nscale = 2\n", "[video]\n", "[audio]\nvolume = 1\n").unwrap(),
            "[audio]\nvolume = 1\n"
        );
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        fs::write(&path, "x = 1\n").unwrap();
        let tx = Transaction::begin(
            root.path(),
            toml(&[], &changes(&[], &[update(&path, "x = 4\n")]).unwrap()),
        )
        .unwrap();
        fs::remove_file(&path).unwrap();
        tx.finish().unwrap();
        assert!(!path.exists());
    }
    #[test]
    fn failure_on_a_later_file_restores_earlier_temporary_updates() {
        let root = tempfile::tempdir().unwrap();
        let a = root.path().join("a.toml");
        let b = root.path().join("b.toml");
        fs::write(&a, "x = 1\n").unwrap();
        fs::write(&b, "broken [").unwrap();
        let temp = changes(&[], &[update(&a, "x = 4\n"), update(&b, "x = 4\n")]).unwrap();
        assert!(Transaction::begin(root.path(), toml(&[], &temp)).is_err());
        assert_eq!(fs::read_to_string(a).unwrap(), "x = 1\n");
        assert_eq!(fs::read_to_string(b).unwrap(), "broken [");
    }
    #[test]
    fn a_receipt_durable_before_the_write_does_not_change_unapplied_values() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        fs::write(&path, "x = 1\n").unwrap();
        let dir = directory(root.path(), true).unwrap().unwrap();
        let original = update(&path, "x = 1\n");
        let lease = acquire(&dir, &key(root.path(), &original).unwrap())
            .unwrap()
            .unwrap();
        write_receipt(
            &lease.receipt,
            &Receipt {
                format: Format::Toml,
                original,
                applied: update(&path, "x = 4\n"),
            },
        )
        .unwrap();
        drop(lease);
        Transaction::begin(root.path(), NativeWrites::default())
            .unwrap()
            .finish()
            .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "x = 1\n");
    }
    fn utf16(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }
    fn ini(persistent: &[ProvisionedFile], effective: &[ProvisionedFile]) -> NativeWrites {
        NativeWrites {
            ini: persistent.to_vec(),
            temporary_ini: ini_changes(persistent, effective).unwrap(),
            ..Default::default()
        }
    }
    const SECTION: &str = "[/Script/hotwheels.GameSpecificGameUserSettings]";

    #[test]
    fn a_one_launch_ini_value_returns_to_the_permanent_one_and_keeps_menu_edits() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("GameUserSettings.ini");
        let original =
            format!("{SECTION}\r\nResolutionScale=100\r\nbUseVSync=True\r\nAnisotropic=16\r\n");
        fs::write(&path, utf16(&original)).unwrap();
        let base = vec![update(&path, &format!("{SECTION}\nbUseVSync=False\n"))];
        let effective = vec![update(
            &path,
            &format!("{SECTION}\nbUseVSync=False\nResolutionScale=50\nAdded=1\n"),
        )];
        let tx = Transaction::begin(root.path(), ini(&base, &effective)).unwrap();
        let during = format!(
            "{SECTION}\r\nResolutionScale=50\r\nbUseVSync=False\r\nAnisotropic=16\r\nAdded=1\r\n"
        );
        assert_eq!(fs::read(&path).unwrap(), utf16(&during));
        // The game's menu changes another key during the session.
        fs::write(
            &path,
            utf16(&during.replace("Anisotropic=16", "Anisotropic=4")),
        )
        .unwrap();
        tx.finish().unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            utf16(&format!(
                "{SECTION}\r\nResolutionScale=100\r\nbUseVSync=False\r\nAnisotropic=4\r\n"
            ))
        );
        let receipts = fs::read_dir(root.path().join(DIRECTORY))
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension().unwrap() == "json")
            .count();
        assert_eq!(receipts, 0);
        // INI writes leave no backup beside the file.
        assert_eq!(
            fs::read_dir(root.path())
                .unwrap()
                .filter(|e| e.as_ref().unwrap().path().is_file())
                .count(),
            1
        );
    }

    #[test]
    fn a_key_only_the_permanent_plan_sets_keeps_its_value_and_place_for_the_session() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("GameUserSettings.ini");
        let original = "[S]\r\nAnisotropic=16\r\nbUseVSync=True\r\nOther=1\r\n";
        fs::write(&path, original).unwrap();
        // The permanent layer sets Anisotropic; this launch's layer skips it
        // and sets only vsync.
        let base = vec![update(&path, "[S]\nAnisotropic=8\n")];
        let effective = vec![update(&path, "[S]\nbUseVSync=False\n")];
        let tx = Transaction::begin(root.path(), ini(&base, &effective)).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[S]\r\nAnisotropic=8\r\nbUseVSync=False\r\nOther=1\r\n"
        );
        tx.finish().unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[S]\r\nAnisotropic=8\r\nbUseVSync=True\r\nOther=1\r\n"
        );
    }

    #[test]
    fn an_interrupted_ini_launch_is_recovered_before_the_next_one() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("GameUserSettings.ini");
        let before = "[S]\r\nscale=100\r\nother=1\r\n";
        let after = "[S]\r\nscale=50\r\nother=1\r\n";
        // The game crashed with the one-launch value applied; its menu also
        // changed `other` before it did.
        fs::write(&path, utf16(&after.replace("other=1", "other=2"))).unwrap();
        let dir = directory(root.path(), true).unwrap().unwrap();
        let canonical = path.canonicalize().unwrap();
        let lease = acquire(&dir, &key(root.path(), &update(&path, "")).unwrap())
            .unwrap()
            .unwrap();
        write_receipt(
            &lease.receipt,
            &Receipt {
                format: Format::Ini,
                original: update(&canonical, before),
                applied: update(&canonical, after),
            },
        )
        .unwrap();
        drop(lease);
        Transaction::begin(root.path(), NativeWrites::default())
            .unwrap()
            .finish()
            .unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            utf16("[S]\r\nscale=100\r\nother=2\r\n")
        );
    }

    #[test]
    fn prepare_writes_nothing_until_apply_and_restore_runs_on_demand() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("GameUserSettings.ini");
        fs::write(&path, "[S]\nvsync=True\n").unwrap();
        let effective = vec![update(&path, "[S]\nvsync=False\n")];
        let mut tx = Transaction::prepare(root.path(), ini(&[], &effective)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "[S]\nvsync=True\n");
        tx.apply().unwrap();
        assert!(tx.apply().is_err(), "a launch applies once");
        assert_eq!(fs::read_to_string(&path).unwrap(), "[S]\nvsync=False\n");
        tx.restore().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "[S]\nvsync=True\n");
        tx.finish().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "[S]\nvsync=True\n");
    }

    #[test]
    fn one_file_takes_toml_or_ini_updates_not_both() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config");
        fs::write(&path, "").unwrap();
        let writes = NativeWrites {
            toml: vec![update(&path, "x = 1\n")],
            ini: vec![update(&path, "[S]\nx=1\n")],
            ..Default::default()
        };
        assert!(Transaction::begin(root.path(), writes).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "");
    }

    #[test]
    fn a_receipt_without_its_format_is_refused_and_kept() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        fs::write(&path, "x = 4\n").unwrap();
        let dir = directory(root.path(), true).unwrap().unwrap();
        let id = key(root.path(), &update(&path, "")).unwrap();
        let receipt = dir.join(format!("{id}.json"));
        let canonical = path.canonicalize().unwrap();
        let text = serde_json::json!({
            "original": update(&canonical, "x = 1\n"),
            "applied": update(&canonical, "x = 4\n"),
        })
        .to_string();
        fs::write(&receipt, &text).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&receipt, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(Transaction::begin(root.path(), NativeWrites::default()).is_err());
        assert_eq!(fs::read_to_string(receipt).unwrap(), text);
        assert_eq!(fs::read_to_string(path).unwrap(), "x = 4\n");
    }

    #[test]
    fn every_receipt_names_its_format() {
        let path = Path::new("/a/Config.toml");
        let receipt = Receipt {
            format: Format::Toml,
            original: update(path, ""),
            applied: update(path, ""),
        };
        let value = serde_json::to_value(&receipt).unwrap();
        assert_eq!(value["format"], "toml");
    }

    #[test]
    fn corrupt_receipts_are_retained_instead_of_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Config.toml");
        fs::write(&path, "x = 1\n").unwrap();
        let dir = directory(root.path(), true).unwrap().unwrap();
        let id = key(root.path(), &update(&path, "")).unwrap();
        let receipt = dir.join(format!("{id}.json"));
        fs::write(&receipt, "broken").unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&receipt, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(Transaction::begin(root.path(), NativeWrites::default()).is_err());
        assert_eq!(fs::read_to_string(receipt).unwrap(), "broken");
    }
}
