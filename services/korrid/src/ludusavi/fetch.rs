//! The conditional download of the manifest.
//!
//! The manifest's README: store the `ETag` of the last download, send it as
//! `If-None-Match`, and treat `304` as "no update". korrid keeps the copy as
//! `manifest.yaml` and the tag, byte for byte as the server sent it, as
//! `manifest.etag`. The copy's modification time is when korrid last knew
//! it was current; a `304` moves it forward.
//!
//! A new copy is written to a temporary file in the same folder, synced,
//! indexed, and only then renamed over the old one, then its tag. A crash
//! between the two renames leaves the new copy with the old tag; the next
//! check then downloads once more and does no harm. Every failure leaves
//! the last good copy as it was.
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use reqwest::{header, StatusCode};

use super::index::{Index, MAX_MANIFEST_BYTES};

pub(super) const MANIFEST_FILE: &str = "manifest.yaml";
const ETAG_FILE: &str = "manifest.etag";
/// A tag longer than this is not one.
const MAX_ETAG_BYTES: usize = 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// The whole check, download included: the manifest is about 2.4 MB with
/// gzip and 18 MB without.
const TIMEOUT: Duration = Duration::from_secs(300);

/// What one check found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Checked {
    /// `304`: the copy is current.
    Current,
    /// A new copy replaced the old one, or became the first.
    Updated,
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("the manifest server could not be reached: {0}")]
    Transport(String),
    #[error("the manifest server answered {0}")]
    Status(u16),
    #[error("the manifest server sent an encoding korrid did not ask for: {0}")]
    Encoding(String),
    #[error("the downloaded manifest is larger than {MAX_MANIFEST_BYTES} bytes")]
    TooLarge,
    #[error("the downloaded manifest is not valid: {0}")]
    Invalid(#[from] super::BuildError),
    #[error("the manifest could not be stored: {0}")]
    Storage(#[from] std::io::Error),
}

/// A check is due when there is no copy, when the copy is `every` old, or
/// when its time is after `now`: the clock moved back and its age is
/// unknown (the artwork pass's rule, ADR 0091).
pub(super) fn due(folder: &Path, now: SystemTime, every: Duration) -> bool {
    let Ok(modified) = fs::metadata(folder.join(MANIFEST_FILE)).and_then(|m| m.modified()) else {
        return true;
    };
    match now.duration_since(modified) {
        Ok(age) => age >= every,
        Err(_) => true,
    }
}

/// One conditional GET of `url`. Call it from a thread that is not a Tokio
/// runtime thread.
pub(super) fn check(folder: &Path, url: &str, now: SystemTime) -> Result<Checked, FetchError> {
    let manifest = folder.join(MANIFEST_FILE);
    remove_temporaries(folder);
    let tag = manifest.exists().then(|| read_tag(folder)).flatten();
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("Korri/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TIMEOUT)
        .build()
        .map_err(|error| FetchError::Transport(error.to_string()))?;
    // reqwest decodes no body here: korrid asks for gzip and decodes it.
    let mut request = client.get(url).header(header::ACCEPT_ENCODING, "gzip");
    if let Some(tag) = &tag {
        request = request.header(header::IF_NONE_MATCH, tag.as_str());
    }
    let response = request
        .send()
        .map_err(|error| FetchError::Transport(error.to_string()))?;
    match response.status() {
        StatusCode::NOT_MODIFIED if tag.is_some() => {
            OpenOptions::new()
                .write(true)
                .open(&manifest)?
                .set_modified(now)?;
            Ok(Checked::Current)
        }
        StatusCode::OK => {
            publish(folder, response, now)?;
            Ok(Checked::Updated)
        }
        status => Err(FetchError::Status(status.as_u16())),
    }
}

fn publish(
    folder: &Path,
    response: reqwest::blocking::Response,
    now: SystemTime,
) -> Result<(), FetchError> {
    let tag = response
        .headers()
        .get(header::ETAG)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && value.len() <= MAX_ETAG_BYTES)
        .map(str::to_owned);
    let encoding = response
        .headers()
        .get(header::CONTENT_ENCODING)
        .map(|value| value.to_str().unwrap_or("").trim().to_ascii_lowercase());
    let body: Box<dyn Read> = match encoding.as_deref() {
        None | Some("identity") => Box::new(response),
        Some("gzip") => Box::new(flate2::read::GzDecoder::new(response)),
        Some(other) => return Err(FetchError::Encoding(other.to_owned())),
    };
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let temporary = Temporary::create(folder, MANIFEST_FILE)?;
    let mut file = temporary.open()?;
    let copied = std::io::copy(&mut body.take(MAX_MANIFEST_BYTES + 1), &mut file)
        .map_err(|error| FetchError::Transport(error.to_string()))?;
    if copied > MAX_MANIFEST_BYTES {
        return Err(FetchError::TooLarge);
    }
    file.flush()?;
    file.set_modified(now)?;
    file.sync_all()?;
    // Only a copy that indexes replaces the last good one.
    Index::build(File::open(&temporary.path)?)?;
    temporary.rename_to(&folder.join(MANIFEST_FILE))?;
    match tag {
        Some(tag) => {
            let temporary = Temporary::create(folder, ETAG_FILE)?;
            let mut file = temporary.open()?;
            file.write_all(tag.as_bytes())?;
            file.sync_all()?;
            temporary.rename_to(&folder.join(ETAG_FILE))?;
        }
        None => match fs::remove_file(folder.join(ETAG_FILE)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        },
    }
    File::open(folder)?.sync_all()?;
    Ok(())
}

/// Files a stopped check left behind. Only korrid writes in this folder.
fn remove_temporaries(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') && name.ends_with(".tmp") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn read_tag(folder: &Path) -> Option<String> {
    let tag = fs::read_to_string(folder.join(ETAG_FILE)).ok()?;
    (!tag.is_empty() && tag.len() <= MAX_ETAG_BYTES && header::HeaderValue::from_str(&tag).is_ok())
        .then_some(tag)
}

/// A file being written beside its final name. Dropped before its rename,
/// it is removed.
struct Temporary {
    path: PathBuf,
    renamed: bool,
}

impl Temporary {
    fn create(folder: &Path, name: &str) -> std::io::Result<Self> {
        let path = folder.join(format!(".{name}.{:016x}.tmp", rand::random::<u64>()));
        Ok(Self {
            path,
            renamed: false,
        })
    }

    fn open(&self) -> std::io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.path)
    }

    fn rename_to(mut self, target: &Path) -> std::io::Result<()> {
        fs::rename(&self.path, target)?;
        self.renamed = true;
        Ok(())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.renamed {
            let _ = fs::remove_file(&self.path);
        }
    }
}
