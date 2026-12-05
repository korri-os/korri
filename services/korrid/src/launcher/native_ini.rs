//! Native INI updates execute with the game's authority, never in plugin JS.
//!
//! The first writer is the Unreal engine adapter (ADR 0102): Unreal keeps a
//! game's user settings in `GameUserSettings.ini`. A fragment is INI text with
//! `[Section]` headers and `key=value` lines, merged one key at a time.
//!
//! The merge keeps every unrelated section, key, comment, blank line, key
//! order and line ending, and the file's encoding: Unreal writes UTF-8, or
//! UTF-16LE with a byte order mark, and the file keeps whichever it has.
//! Unreal compares section names and keys without regard to ASCII case, and
//! so does this writer; a replaced line keeps the file's spelling of its key.
//! When a section holds the same key more than once, the last one is
//! replaced and the others stay as they are.
use super::{
    native_toml::{self, NativeFile},
    ProvisionedFile,
};
use std::{collections::BTreeMap, path::Path};

const MAX_FRAGMENT_BYTES: usize = 1024 * 1024;

pub(super) const INI: NativeFile = NativeFile {
    label: "INI",
    backup: false,
};

/// One `key=value` of a fragment, in its section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Assignment {
    pub section: String,
    pub key: String,
    pub value: String,
}

/// A section and a key, compared as Unreal compares them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Name {
    section: String,
    key: String,
}

impl Name {
    fn of(section: &str, key: &str) -> Self {
        Self {
            section: section.to_ascii_lowercase(),
            key: key.to_ascii_lowercase(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16LeBom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    text: String,
    /// `\r\n`, `\n`, or empty for a last line without one.
    end: &'static str,
}

/// A native INI file as lines, with its encoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Document {
    encoding: Encoding,
    lines: Vec<Line>,
}

enum Kind<'a> {
    Section(&'a str),
    Pair { key: &'a str, value: &'a str },
    Other,
}

fn kind(text: &str) -> Kind<'_> {
    let trimmed = text.trim();
    if trimmed.starts_with(';') || trimmed.starts_with('#') {
        return Kind::Other;
    }
    if let Some(name) = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return Kind::Section(name);
    }
    match text.split_once('=') {
        Some((key, value)) if !key.trim().is_empty() => Kind::Pair {
            key: key.trim(),
            value: value.trim(),
        },
        _ => Kind::Other,
    }
}

fn split(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        match rest.find('\n') {
            Some(at) => {
                let (line, end) = if at > 0 && rest.as_bytes()[at - 1] == b'\r' {
                    (&rest[..at - 1], "\r\n")
                } else {
                    (&rest[..at], "\n")
                };
                lines.push(Line {
                    text: line.into(),
                    end,
                });
                rest = &rest[at + 1..];
            }
            None => {
                lines.push(Line {
                    text: rest.into(),
                    end: "",
                });
                rest = "";
            }
        }
    }
    lines
}

impl Document {
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, String> {
        let invalid = || "native INI file is not valid UTF-8 or UTF-16LE text".to_owned();
        let (encoding, text) = if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
            if rest.len() % 2 != 0 {
                return Err(invalid());
            }
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            (
                Encoding::Utf16LeBom,
                String::from_utf16(&units).map_err(|_| invalid())?,
            )
        } else if bytes.starts_with(&[0xfe, 0xff]) {
            return Err("native INI file is UTF-16BE, which Korri does not write".into());
        } else if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
            (
                Encoding::Utf8Bom,
                String::from_utf8(rest.to_vec()).map_err(|_| invalid())?,
            )
        } else {
            (
                Encoding::Utf8,
                String::from_utf8(bytes.to_vec()).map_err(|_| invalid())?,
            )
        };
        if text.contains('\0') {
            return Err(invalid());
        }
        Ok(Self {
            encoding,
            lines: split(&text),
        })
    }

    /// The text without its encoding, as a recovery receipt keeps it.
    pub(super) fn text(&self) -> String {
        self.lines
            .iter()
            .flat_map(|line| [line.text.as_str(), line.end])
            .collect()
    }

    /// Text in this document's encoding: the receipt's text is written back
    /// in the encoding the file has now.
    fn with_text(&self, text: &str) -> Self {
        Self {
            encoding: self.encoding,
            lines: split(text),
        }
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        let text = self.text();
        match self.encoding {
            Encoding::Utf8 => text.into_bytes(),
            Encoding::Utf8Bom => [&[0xef, 0xbb, 0xbf][..], text.as_bytes()].concat(),
            Encoding::Utf16LeBom => {
                let mut bytes = vec![0xff, 0xfe];
                for unit in text.encode_utf16() {
                    bytes.extend_from_slice(&unit.to_le_bytes());
                }
                bytes
            }
        }
    }

    /// The file's own line ending, for lines Korri adds.
    fn line_end(&self) -> &'static str {
        self.lines
            .iter()
            .map(|line| line.end)
            .find(|end| !end.is_empty())
            .unwrap_or("\n")
    }

    /// Each key's last value, by section and key.
    pub(super) fn values(&self) -> BTreeMap<Name, String> {
        let mut section = None;
        let mut values = BTreeMap::new();
        for line in &self.lines {
            match kind(&line.text) {
                Kind::Section(name) => section = Some(name),
                Kind::Pair { key, value } => {
                    if let Some(section) = section {
                        values.insert(Name::of(section, key), value.to_owned());
                    }
                }
                Kind::Other => {}
            }
        }
        values
    }

    /// The line of the last `key` in `section`, and the line after the last
    /// key of the section's last block (where a missing key goes).
    fn find(&self, name: &Name) -> (Option<usize>, Option<usize>) {
        let mut inside = false;
        let mut last_key = None;
        let mut insert = None;
        for (index, line) in self.lines.iter().enumerate() {
            match kind(&line.text) {
                Kind::Section(section) => {
                    inside = section.eq_ignore_ascii_case(&name.section);
                    if inside {
                        insert = Some(index + 1);
                    }
                }
                Kind::Pair { key, .. } if inside => {
                    insert = Some(index + 1);
                    if key.eq_ignore_ascii_case(&name.key) {
                        last_key = Some(index);
                    }
                }
                _ => {}
            }
        }
        (last_key, insert)
    }

    fn insert_line(&mut self, at: usize, text: String) {
        let end = self.line_end();
        if at > 0 && at == self.lines.len() && self.lines[at - 1].end.is_empty() {
            // The new last line takes over the missing final line ending.
            self.lines[at - 1].end = end;
            self.lines.push(Line { text, end: "" });
        } else {
            self.lines.insert(at, Line { text, end });
        }
    }

    /// Set one key, or remove it with `None`. A missing key joins the last
    /// block of its section. Korri never adds a section: a value for a
    /// section the file does not have is refused, and a removal from one
    /// does nothing. Which section an engine reads is the adapter's choice,
    /// from the file's own structure (`PluginGameFile.ini`).
    pub(super) fn set(
        &mut self,
        section: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), String> {
        let name = Name::of(section, key);
        let (found, insert) = self.find(&name);
        match (found, value) {
            (Some(index), Some(value)) => {
                let line = &mut self.lines[index];
                let equals = line.text.find('=').expect("a key line has '='");
                let after = &line.text[equals + 1..];
                let spaces = after.len() - after.trim_start().len();
                line.text = format!("{}{value}", &line.text[..equals + 1 + spaces]);
            }
            (Some(index), None) => {
                let removed = self.lines.remove(index);
                if removed.end.is_empty() && index > 0 {
                    self.lines[index - 1].end = "";
                }
            }
            (None, Some(value)) => match insert {
                Some(at) => self.insert_line(at, format!("{key}={value}")),
                None => {
                    return Err(
                        "native INI update names a section the file does not have; Korri adds no section"
                            .into(),
                    )
                }
            },
            (None, None) => {}
        }
        Ok(())
    }

    /// Whether the file still has `section`.
    fn has_section(&self, section: &str) -> bool {
        self.lines.iter().any(
            |line| matches!(kind(&line.text), Kind::Section(s) if s.eq_ignore_ascii_case(section)),
        )
    }

    pub(super) fn apply(&mut self, assignments: &[Assignment]) -> Result<(), String> {
        for assignment in assignments {
            self.set(
                &assignment.section,
                &assignment.key,
                Some(&assignment.value),
            )?;
        }
        Ok(())
    }

    /// Section names in file order, each with its key names: no values.
    /// Sections and keys that repeat, in any ASCII case, appear once.
    pub(super) fn structure(&self) -> Vec<(String, Vec<String>)> {
        let mut result: Vec<(String, Vec<String>)> = Vec::new();
        let mut current = None;
        for line in &self.lines {
            match kind(&line.text) {
                Kind::Section(name) => {
                    current = Some(
                        match result
                            .iter()
                            .position(|(known, _)| known.eq_ignore_ascii_case(name))
                        {
                            Some(index) => index,
                            None => {
                                result.push((name.to_owned(), Vec::new()));
                                result.len() - 1
                            }
                        },
                    );
                }
                Kind::Pair { key, .. } => {
                    if let Some(index) = current {
                        let keys = &mut result[index].1;
                        if !keys.iter().any(|known| known.eq_ignore_ascii_case(key)) {
                            keys.push(key.to_owned());
                        }
                    }
                }
                Kind::Other => {}
            }
        }
        result
    }
}

fn valid_section(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && !name.contains(['[', ']'])
        && !name.chars().any(char::is_control)
}

/// Unreal reads `+`, `-`, `.` and `!` before a key as array operations, so a
/// replacement cannot use them.
fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.trim() == key
        && !key.starts_with(['+', '-', '.', '!', ';', '#', '['])
        && !key.contains('=')
        && !key.chars().any(char::is_control)
}

fn valid_value(value: &str) -> bool {
    value.trim() == value && !value.chars().any(char::is_control)
}

/// The fragment's assignments in order. Only section headers, `key=value`
/// lines and blank lines are allowed; every key is inside a section.
pub(super) fn parse_fragment(content: &str) -> Result<Vec<Assignment>, String> {
    let invalid = |why: &str| format!("native INI fragment is invalid: {why}");
    let mut section: Option<&str> = None;
    let mut result = Vec::new();
    for line in content.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.trim().is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            if !valid_section(name) {
                return Err(invalid("a section name is empty or not one line of text"));
            }
            section = Some(name);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(invalid("lines are [Section] headers or key=value"));
        };
        if !valid_key(key) || !valid_value(value) {
            return Err(invalid(
                "a key or value has spaces at its ends, a control character, or an array operator",
            ));
        }
        let section = section.ok_or_else(|| invalid("a key comes before any section"))?;
        result.push(Assignment {
            section: section.into(),
            key: key.into(),
            value: value.into(),
        });
    }
    Ok(result)
}

pub(super) fn validate(update: &ProvisionedFile) -> Result<(), String> {
    if update.content.len() > MAX_FRAGMENT_BYTES {
        return Err("native INI fragment exceeds the 1 MiB limit".into());
    }
    if !Path::new(&update.path).is_absolute() || update.path.contains('\0') {
        return Err("native INI path must be absolute and contain no NUL".into());
    }
    parse_fragment(&update.content).map(|_| ())
}

pub(super) fn validate_location(account: &Path, update: &ProvisionedFile) -> Result<(), String> {
    native_toml::validate_location(account, update)
        .map_err(|_| "native INI updates must stay inside accountRoot".into())
}

/// Each target's fragments merged in effect order: one value per key.
pub(super) fn grouped(
    updates: &[ProvisionedFile],
) -> Result<BTreeMap<String, Vec<Assignment>>, String> {
    let mut result: BTreeMap<String, Vec<Assignment>> = BTreeMap::new();
    for update in updates {
        let assignments = result.entry(update.path.clone()).or_default();
        for assignment in parse_fragment(&update.content)? {
            let name = Name::of(&assignment.section, &assignment.key);
            assignments.retain(|a| Name::of(&a.section, &a.key) != name);
            assignments.push(assignment);
        }
    }
    Ok(result)
}

/// The keys whose values differ between two merged fragments, with the
/// `after` value (`None`: `after` does not set the key).
pub(super) fn differences(
    before: &[Assignment],
    after: &[Assignment],
) -> Vec<(String, String, Option<String>)> {
    let find = |list: &[Assignment], name: &Name| {
        list.iter()
            .find(|a| &Name::of(&a.section, &a.key) == name)
            .map(|a| a.value.clone())
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut result = Vec::new();
    for assignment in after.iter().chain(before) {
        let name = Name::of(&assignment.section, &assignment.key);
        if !seen.insert(name.clone()) {
            continue;
        }
        let value = find(after, &name);
        if find(before, &name) != value {
            result.push((assignment.section.clone(), assignment.key.clone(), value));
        }
    }
    result
}

/// A merged fragment as fragment text, one header per run of a section.
pub(super) fn render(assignments: &[Assignment]) -> String {
    let mut text = String::new();
    let mut section: Option<&str> = None;
    for assignment in assignments {
        if section != Some(assignment.section.as_str()) {
            text.push_str(&format!("[{}]\n", assignment.section));
            section = Some(&assignment.section);
        }
        text.push_str(&format!("{}={}\n", assignment.key, assignment.value));
    }
    text
}

pub(super) fn read_checked(account: &Path, path: &Path) -> Result<(Vec<u8>, Document), String> {
    let bytes = native_toml::read_checked_bytes(account, path, INI)?;
    let document = Document::decode(&bytes)?;
    Ok((bytes, document))
}

pub(super) fn write_checked(
    account: &Path,
    path: &Path,
    original: &[u8],
    updated: &Document,
) -> Result<(), String> {
    native_toml::write_checked_bytes(account, path, original, &updated.encode(), INI)
}

pub(super) fn apply(account: &Path, update: &ProvisionedFile) -> Result<(), String> {
    validate(update)?;
    let path = Path::new(&update.path);
    let (original, mut document) = read_checked(account, path)?;
    document.apply(&parse_fragment(&update.content)?)?;
    write_checked(account, path, &original, &document)
}

/// Restore each key that the temporary write changed and that still holds
/// the applied value. Other keys and later edits survive, including a key
/// the launch added: it is removed only while it still holds its value.
pub(super) fn restore(
    original: &str,
    applied: &str,
    current: &Document,
) -> Result<Document, String> {
    let original = current.with_text(original);
    let applied = current.with_text(applied);
    let before = original.values();
    let after = applied.values();
    // Every key either side names, with its section and key as written.
    let mut keys = BTreeMap::new();
    for line_set in [&original, &applied] {
        let mut section = None;
        for line in &line_set.lines {
            match kind(&line.text) {
                Kind::Section(name) => section = Some(name.to_owned()),
                Kind::Pair { key, .. } => {
                    if let Some(section) = &section {
                        keys.entry(Name::of(section, key))
                            .or_insert_with(|| (section.clone(), key.to_owned()));
                    }
                }
                Kind::Other => {}
            }
        }
    }
    let now = current.values();
    let mut restored = current.clone();
    for (name, (section, key)) in keys {
        if before.get(&name) == after.get(&name) || now.get(&name) != after.get(&name) {
            continue;
        }
        if !restored.has_section(&section) {
            continue; // A later edit removed the whole section.
        }
        // The section exists, so this never adds one.
        restored.set(&section, &key, before.get(&name).map(String::as_str))?;
    }
    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn update(path: &Path, content: &str) -> ProvisionedFile {
        ProvisionedFile {
            path: path.display().to_string(),
            content: content.into(),
        }
    }

    fn utf16(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    /// The shape of Hot Wheels' `GameUserSettings.ini` on aka: CRLF, the
    /// game's own section, and an Engine section without these keys.
    const HOT_WHEELS: &str = "[ScalabilityGroups]\r\nsg.ResolutionQuality=100.000000\r\nsg.ShadowQuality=3\r\n\r\n[/Script/hotwheels.GameSpecificGameUserSettings]\r\nResolutionScale=100\r\nAnisotropic=16\r\nbUseVSync=True\r\nFullscreenMode=2\r\n\r\n[/Script/Engine.GameUserSettings]\r\nbUseDesiredScreenHeight=False\r\n\r\n";

    #[test]
    fn a_utf8_crlf_file_changes_only_the_named_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("GameUserSettings.ini");
        fs::write(&path, HOT_WHEELS).unwrap();
        apply(
            dir.path(),
            &update(
                &path,
                "[/Script/hotwheels.GameSpecificGameUserSettings]\nbUseVSync=False\nAnisotropic=4\n",
            ),
        )
        .unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            HOT_WHEELS
                .replace("bUseVSync=True", "bUseVSync=False")
                .replace("Anisotropic=16", "Anisotropic=4")
        );
        // INI writes keep no backup beside the file: it can be a save folder.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_utf16le_file_with_a_bom_stays_utf16le() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("GameUserSettings.ini");
        let original = "; written by the game\r\n[/Script/Engine.GameUserSettings]\r\nbUseVSync=False\r\nResolutionSizeX=1280\r\n";
        fs::write(&path, utf16(original)).unwrap();
        apply(
            dir.path(),
            &update(&path, "[/Script/Engine.GameUserSettings]\nbUseVSync=True\n"),
        )
        .unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            utf16(&original.replace("bUseVSync=False", "bUseVSync=True"))
        );
    }

    #[test]
    fn a_utf8_bom_is_kept() {
        let mut document = Document::decode(b"\xef\xbb\xbf[A]\nx=1\n").unwrap();
        document.set("A", "x", Some("2")).unwrap();
        assert_eq!(document.encode(), b"\xef\xbb\xbf[A]\nx=2\n");
    }

    #[test]
    fn comments_blank_lines_order_and_spelling_survive() {
        let text = "; top\n[Video]\n# note\nVSync = 1 \nWidth=640\n\n[Audio]\nVolume=3\n";
        let mut document = Document::decode(text.as_bytes()).unwrap();
        document.set("video", "vsync", Some("0")).unwrap();
        assert_eq!(
            document.text(),
            "; top\n[Video]\n# note\nVSync = 0\nWidth=640\n\n[Audio]\nVolume=3\n"
        );
    }

    #[test]
    fn duplicate_keys_replace_the_last_and_keep_the_rest() {
        let text = "[S]\nk=1\nk=2\n[T]\nk=9\n[S]\nk=3\nother=x\n";
        let mut document = Document::decode(text.as_bytes()).unwrap();
        document.set("S", "k", Some("4")).unwrap();
        assert_eq!(
            document.text(),
            "[S]\nk=1\nk=2\n[T]\nk=9\n[S]\nk=4\nother=x\n"
        );
        assert_eq!(document.values()[&Name::of("S", "K")], "4");
    }

    #[test]
    fn a_missing_key_joins_its_section_and_korri_never_adds_a_section() {
        let mut document = Document::decode(b"[A]\r\nx=1\r\n\r\n[B]\r\ny=2").unwrap();
        document.set("A", "z", Some("3")).unwrap();
        document.set("B", "w", Some("4")).unwrap();
        assert_eq!(
            document.text(),
            "[A]\r\nx=1\r\nz=3\r\n\r\n[B]\r\ny=2\r\nw=4"
        );
        let before = document.clone();
        assert!(document.set("C", "v", Some("5")).is_err());
        document.set("C", "v", None).unwrap();
        assert_eq!(document, before);
        document.set("B", "w", None).unwrap();
        assert_eq!(document.text(), "[A]\r\nx=1\r\nz=3\r\n\r\n[B]\r\ny=2");
    }

    #[test]
    fn a_fragment_for_a_missing_section_changes_nothing_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("GameUserSettings.ini");
        fs::write(&path, HOT_WHEELS).unwrap();
        let error = apply(
            dir.path(),
            &update(&path, "[/Script/hotwheels.GameSpecificGameUserSettings]\nbUseVSync=False\n[Invented]\nk=1\n"),
        )
        .unwrap_err();
        assert!(error.contains("adds no section"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), HOT_WHEELS);
    }

    #[test]
    fn structure_names_sections_and_keys_without_values() {
        let document =
            Document::decode(b"; c\n[A]\nx=secret\nX=2\n[B]\ny=1\n[a]\nz=3\n+Paths=p\n").unwrap();
        assert_eq!(
            document.structure(),
            vec![
                (
                    "A".to_owned(),
                    vec!["x".to_owned(), "z".to_owned(), "+Paths".to_owned()]
                ),
                ("B".to_owned(), vec!["y".to_owned()]),
            ]
        );
    }

    #[test]
    fn fragments_refuse_anything_but_sections_and_assignments() {
        for content in [
            "x=1\n",
            "[A]\n; comment\n",
            "[A]\nno equals\n",
            "[A]\n+Paths=x\n",
            "[A]\nk= spaced\n",
            "[]\nk=1\n",
            "[A]\nk=a\u{7}\n",
        ] {
            assert!(parse_fragment(content).is_err(), "{content:?}");
        }
        assert_eq!(
            parse_fragment("[A]\r\nk=1\r\n\r\n[B.C]\nsg.X=2.000000\n").unwrap(),
            vec![
                Assignment {
                    section: "A".into(),
                    key: "k".into(),
                    value: "1".into()
                },
                Assignment {
                    section: "B.C".into(),
                    key: "sg.X".into(),
                    value: "2.000000".into()
                }
            ]
        );
    }

    #[test]
    fn invalid_files_refuse_without_a_write_or_a_disclosure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("GameUserSettings.ini");
        let mut original = b"[A]\nsecret=do-not-show\n".to_vec();
        original.push(0xff);
        fs::write(&path, &original).unwrap();
        let error = apply(dir.path(), &update(&path, "[A]\nk=1\n")).unwrap_err();
        assert!(!error.contains("do-not-show"));
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn restore_reverts_only_keys_that_still_hold_the_applied_value() {
        let original = "[A]\r\nx=1\r\ny=1\r\n";
        let applied = "[A]\r\nx=2\r\ny=2\r\nadded=1\r\n";
        // The game's menu changed y and z during the session.
        let current =
            Document::decode(utf16("[A]\r\nx=2\r\ny=5\r\nadded=1\r\nz=7\r\n").as_slice()).unwrap();
        let restored = restore(original, applied, &current).unwrap();
        assert_eq!(restored.text(), "[A]\r\nx=1\r\ny=5\r\nz=7\r\n");
        assert_eq!(restored.encoding, Encoding::Utf16LeBom);
    }

    #[test]
    fn restore_leaves_a_section_the_game_removed() {
        let current = Document::decode(b"[B]\nq=1\n").unwrap();
        assert_eq!(
            restore("[A]\nx=1\n", "[A]\nx=2\n", &current)
                .unwrap()
                .text(),
            "[B]\nq=1\n"
        );
    }
}
