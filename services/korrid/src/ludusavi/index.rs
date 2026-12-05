//! A small index into one copy of the manifest.
//!
//! The manifest is one YAML mapping from title to entry, about 18 MB of
//! text. Parsing it whole would hold every entry in memory. The index keeps
//! only where each entry starts and ends in the file, sorted Steam app ids
//! and normalized titles; one entry is read and parsed when it is asked for.
//!
//! An entry starts at each line that begins in the first column: in a
//! block mapping at the top level, such a line can only be the next key.
//! Every entry is parsed once while the index is built, so a file that is
//! not a manifest, or that ended early, builds no index.
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader},
    os::unix::fs::{FileExt, MetadataExt},
};

use serde::{de::IgnoredAny, Deserialize};

/// More than this is not the manifest.
pub(super) const MAX_MANIFEST_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("the manifest cannot be read: {0}")]
    Read(#[from] std::io::Error),
    #[error("the manifest is larger than {MAX_MANIFEST_BYTES} bytes")]
    TooLarge,
    #[error("the manifest is not one YAML mapping at line {0}")]
    Shape(usize),
    #[error("the manifest's entry at line {line} is invalid: {message}")]
    Entry { line: usize, message: String },
    #[error("the manifest has no entries")]
    Empty,
}

pub struct Index {
    file: File,
    identity: (u64, u64),
    /// Start and length of each entry, in file order.
    entries: Vec<(u32, u32)>,
    /// `steam.id` and entry number, sorted.
    steam: Vec<(u32, u32)>,
    /// `id.steamExtra` and entry number, sorted.
    steam_extra: Vec<(u32, u32)>,
    /// Normalized title and entry number, sorted.
    titles: Vec<(Box<str>, u32)>,
}

/// One entry, parsed when asked for.
pub(super) struct Found {
    pub title: String,
    pub entry: Entry,
    pub matched_by: super::LudusaviMatch,
}

/// The fields of an entry that this route reads. Other fields are skipped,
/// as the manifest's `schema.yaml` asks of tools.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Entry {
    #[serde(default)]
    pub files: BTreeMap<String, Option<Rule>>,
    #[serde(default)]
    pub registry: BTreeMap<String, Option<Rule>>,
    #[serde(default, rename = "installDir")]
    pub install_dir: BTreeMap<String, IgnoredAny>,
    #[serde(default)]
    pub cloud: BTreeMap<String, bool>,
    #[serde(default)]
    pub alias: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Rule {
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub when: Option<Vec<super::LudusaviConstraint>>,
}

/// What the index keeps of an entry while it is built.
#[derive(Deserialize)]
struct Keys {
    #[serde(default)]
    steam: Option<SteamKey>,
    #[serde(default)]
    id: Option<IdKeys>,
}

#[derive(Deserialize)]
struct SteamKey {
    #[serde(default)]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct IdKeys {
    #[serde(default, rename = "steamExtra")]
    steam_extra: Option<Vec<u64>>,
}

impl Index {
    /// Read `file` from its start and index it.
    pub fn build(file: File) -> Result<Self, BuildError> {
        let metadata = file.metadata()?;
        if metadata.len() > MAX_MANIFEST_BYTES {
            return Err(BuildError::TooLarge);
        }
        let identity = (metadata.dev(), metadata.ino());
        // A second descriptor of the same open file: reads go through it
        // while the index grows, and later reads use positions, not its
        // offset.
        let reading = file.try_clone()?;
        let mut index = Self {
            identity,
            entries: Vec::new(),
            steam: Vec::new(),
            steam_extra: Vec::new(),
            titles: Vec::new(),
            file,
        };
        let mut reader = BufReader::with_capacity(64 * 1024, reading);
        let mut line = Vec::new();
        let mut block = Vec::new();
        // The open entry's offset and first line number.
        let mut open: Option<(u64, usize)> = None;
        let (mut offset, mut number) = (0u64, 0usize);
        let (mut started, mut ended) = (false, false);
        loop {
            line.clear();
            let read = reader.read_until(b'\n', &mut line)?;
            if read == 0 {
                break;
            }
            number += 1;
            let here = offset;
            offset += read as u64;
            if ended {
                if !is_blank_or_comment(&line) {
                    return Err(BuildError::Shape(number));
                }
            } else if is_document_end(&line) {
                index.close(&mut open, &mut block)?;
                ended = true;
            } else if is_document_start(&line) {
                // One document only, and `---` only before its first key.
                if started || open.is_some() || !index.entries.is_empty() {
                    return Err(BuildError::Shape(number));
                }
                started = true;
            } else if starts_key(&line) {
                index.close(&mut open, &mut block)?;
                open = Some((here, number));
                block.extend_from_slice(&line);
            } else if open.is_some() {
                block.extend_from_slice(&line);
            } else if !is_blank_or_comment(&line) {
                // Indented text before the first key belongs to no entry.
                return Err(BuildError::Shape(number));
            }
        }
        index.close(&mut open, &mut block)?;
        if index.entries.is_empty() {
            return Err(BuildError::Empty);
        }
        index.steam.sort_unstable();
        index.steam_extra.sort_unstable();
        index.titles.sort_unstable();
        index.titles.dedup();
        Ok(index)
    }

    pub(super) fn identity(&self) -> (u64, u64) {
        self.identity
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Parse and index the open entry, if there is one.
    fn close(
        &mut self,
        open: &mut Option<(u64, usize)>,
        block: &mut Vec<u8>,
    ) -> Result<(), BuildError> {
        if let Some((start, line)) = open.take() {
            let keys = parse_keys(block, line)?;
            self.add(start, block, keys);
            block.clear();
        }
        Ok(())
    }

    fn add(&mut self, start: u64, block: &[u8], keys: (String, Keys)) {
        let number = self.entries.len() as u32;
        // MAX_MANIFEST_BYTES keeps both within u32.
        self.entries.push((start as u32, block.len() as u32));
        let (title, keys) = keys;
        if let Some(id) = keys.steam.and_then(|steam| steam.id).and_then(to_u32) {
            self.steam.push((id, number));
        }
        for id in keys
            .id
            .and_then(|ids| ids.steam_extra)
            .into_iter()
            .flatten()
            .filter_map(to_u32)
        {
            self.steam_extra.push((id, number));
        }
        let title = normalize_title(&title);
        if !title.is_empty() {
            self.titles.push((title.into_boxed_str(), number));
        }
    }

    /// The entry whose `steam.id` is `app_id`, else the one that lists it in
    /// `id.steamExtra`. Several entries with the id name no game.
    pub(super) fn by_steam_app(&self, app_id: u32) -> std::io::Result<Option<Found>> {
        for (list, matched_by) in [
            (&self.steam, super::LudusaviMatch::SteamApp { app_id }),
            (
                &self.steam_extra,
                super::LudusaviMatch::SteamExtra { app_id },
            ),
        ] {
            let numbers = matching(list, &app_id);
            match numbers.as_slice() {
                [] => continue,
                [number] => return self.read(*number, matched_by).map(Some),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// The one entry with this title, letters and digits only, case-folded.
    /// An alias entry leads to the entry it names.
    pub(super) fn by_title(&self, title: &str) -> std::io::Result<Option<Found>> {
        let mut title = normalize_title(title);
        // The manifest never chains aliases; one hop, and no loops.
        for _ in 0..2 {
            let numbers: Vec<u32> = {
                let first = self
                    .titles
                    .partition_point(|(t, _)| t.as_ref() < title.as_str());
                self.titles[first..]
                    .iter()
                    .take_while(|(t, _)| t.as_ref() == title.as_str())
                    .map(|(_, number)| *number)
                    .collect()
            };
            let [number] = numbers.as_slice() else {
                return Ok(None);
            };
            let found = self.read(*number, super::LudusaviMatch::Title)?;
            match &found.entry.alias {
                Some(target) => title = normalize_title(target),
                None => return Ok(Some(found)),
            }
        }
        Ok(None)
    }

    fn read(&self, number: u32, matched_by: super::LudusaviMatch) -> std::io::Result<Found> {
        let (start, len) = self.entries[number as usize];
        let mut block = vec![0; len as usize];
        self.file.read_exact_at(&mut block, start.into())?;
        let text = std::str::from_utf8(&block).map_err(std::io::Error::other)?;
        let mut parsed: BTreeMap<String, Entry> =
            serde_yaml::from_str(text).map_err(std::io::Error::other)?;
        let (title, entry) = parsed
            .pop_first()
            .ok_or_else(|| std::io::Error::other("empty manifest entry"))?;
        Ok(Found {
            title,
            entry,
            matched_by,
        })
    }
}

fn matching(list: &[(u32, u32)], id: &u32) -> Vec<u32> {
    let first = list.partition_point(|(key, _)| key < id);
    list[first..]
        .iter()
        .take_while(|(key, _)| key == id)
        .map(|(_, number)| *number)
        .collect()
}

fn parse_keys(block: &[u8], line: usize) -> Result<(String, Keys), BuildError> {
    let invalid = |message: String| BuildError::Entry { line, message };
    let text = std::str::from_utf8(block).map_err(|error| invalid(error.to_string()))?;
    let parsed: BTreeMap<String, Keys> =
        serde_yaml::from_str(text).map_err(|error| invalid(error.to_string()))?;
    let mut parsed = parsed.into_iter();
    match (parsed.next(), parsed.next()) {
        (Some(entry), None) => Ok(entry),
        _ => Err(invalid("not exactly one title".into())),
    }
}

fn to_u32(id: u64) -> Option<u32> {
    u32::try_from(id).ok()
}

/// Letters and digits only, case-folded: `HOT WHEELS UNLEASHED™` and
/// `Hot Wheels Unleashed` are one title.
pub(super) fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn starts_key(line: &[u8]) -> bool {
    match line.first() {
        None | Some(b' ' | b'\t' | b'\n' | b'\r' | b'#') => false,
        Some(_) => !is_document_start(line) && !is_document_end(line),
    }
}

fn is_document_start(line: &[u8]) -> bool {
    trimmed(line) == b"---"
}

fn is_document_end(line: &[u8]) -> bool {
    trimmed(line) == b"..."
}

fn is_blank_or_comment(line: &[u8]) -> bool {
    let line = line.trim_ascii_start();
    line.is_empty() || line[0] == b'#'
}

fn trimmed(line: &[u8]) -> &[u8] {
    line.trim_ascii_end()
}
