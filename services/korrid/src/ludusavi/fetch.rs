//! The conditional download of the manifest.
//!
//! The manifest's README: store the `ETag` of the last download, send it as
//! `If-None-Match`, and treat `304` as "no update". korrid keeps the copy as
//! `manifest.yaml` and the tag, byte for byte as the server sent it, as
//! `manifest.etag`. The copy's modification time is when korrid last knew
//! it was current; a `304` moves it forward.
//!
//! One check has an overall deadline: connecting, the answer and the whole
//! body. A check that passes it fails and changes nothing.
//!
//! A new copy is staged before anything is replaced: the body is downloaded,
//! decoded (every gzip member), written to a temporary file, synced and
//! indexed, which parses every entry a lookup reads; the tag is written to
//! its own temporary file. Only then is the old tag removed, the body
//! renamed into place with a time that makes it due, the new tag renamed
//! beside it, and the body's time set to now. A publish that stops between
//! these steps leaves a copy with no tag and an old time: the next check is
//! due and asks without `If-None-Match`. A copy is current only when the
//! whole publish completed. A failure before the commit leaves the last
//! good copy and its tag as they were.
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
/// The gzip body as downloaded, before it is decoded.
const DOWNLOAD_FILE: &str = "manifest.download";
/// A tag longer than this is not one.
const MAX_ETAG_BYTES: usize = 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// The deadline of one whole check, download included: the manifest is
/// about 2.4 MB with gzip and 18 MB without.
pub(super) const DEADLINE: Duration = Duration::from_secs(300);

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
    #[error("the manifest check did not finish within {0:?}")]
    Deadline(Duration),
    #[error("the manifest server answered {0}")]
    Status(u16),
    #[error("the manifest server sent an encoding korrid did not ask for: {0}")]
    Encoding(String),
    #[error("the downloaded manifest's gzip stream is not valid: {0}")]
    Gzip(String),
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

/// One conditional GET of `url`, which ends within `deadline` or fails.
/// Call it from a thread that is not a Tokio runtime thread.
pub(super) fn check(
    folder: &Path,
    url: &str,
    now: SystemTime,
    deadline: Duration,
) -> Result<Checked, FetchError> {
    let manifest = folder.join(MANIFEST_FILE);
    remove_temporaries(folder);
    let tag = manifest.exists().then(|| read_tag(folder)).flatten();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let answer = runtime
        .block_on(async {
            tokio::time::timeout(deadline, download(folder, url, tag.as_deref())).await
        })
        .map_err(|_| FetchError::Deadline(deadline))??;
    match answer {
        Answer::NotModified => {
            OpenOptions::new()
                .write(true)
                .open(&manifest)?
                .set_modified(now)?;
            Ok(Checked::Current)
        }
        Answer::Body { body, gzip, tag } => {
            publish(folder, body, gzip, tag, now)?;
            Ok(Checked::Updated)
        }
    }
}

enum Answer {
    NotModified,
    /// The body as the server sent it, in a temporary file.
    Body {
        body: Temporary,
        gzip: bool,
        tag: Option<String>,
    },
}

async fn download(folder: &Path, url: &str, tag: Option<&str>) -> Result<Answer, FetchError> {
    let transport = |error: reqwest::Error| FetchError::Transport(error.to_string());
    // reqwest decodes no body here: korrid asks for gzip and decodes it.
    let client = reqwest::Client::builder()
        .user_agent(concat!("Korri/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(transport)?;
    let mut request = client.get(url).header(header::ACCEPT_ENCODING, "gzip");
    if let Some(tag) = tag {
        request = request.header(header::IF_NONE_MATCH, tag);
    }
    let mut response = request.send().await.map_err(transport)?;
    match response.status() {
        StatusCode::NOT_MODIFIED if tag.is_some() => return Ok(Answer::NotModified),
        StatusCode::OK => {}
        status => return Err(FetchError::Status(status.as_u16())),
    }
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
    let gzip = match encoding.as_deref() {
        None | Some("identity") => false,
        Some("gzip") => true,
        Some(other) => return Err(FetchError::Encoding(other.to_owned())),
    };
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let body = Temporary::create(folder, if gzip { DOWNLOAD_FILE } else { MANIFEST_FILE });
    let mut file = body.open()?;
    let mut size = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        size += chunk.len() as u64;
        if size > MAX_MANIFEST_BYTES {
            return Err(FetchError::TooLarge);
        }
        file.write_all(&chunk)?;
    }
    file.flush()?;
    Ok(Answer::Body { body, gzip, tag })
}

fn publish(
    folder: &Path,
    body: Temporary,
    gzip: bool,
    tag: Option<String>,
    now: SystemTime,
) -> Result<(), FetchError> {
    let body = if gzip { decode(folder, body)? } else { body };
    let file = OpenOptions::new().write(true).open(&body.path)?;
    // Not current until the whole publish completes.
    file.set_modified(SystemTime::UNIX_EPOCH)?;
    file.sync_all()?;
    // Only a copy whose every entry a lookup can read replaces the last
    // good one.
    Index::build(File::open(&body.path)?)?;
    let tag = match tag {
        Some(tag) => {
            let staged = Temporary::create(folder, ETAG_FILE);
            let mut file = staged.open()?;
            file.write_all(tag.as_bytes())?;
            file.sync_all()?;
            Some(staged)
        }
        None => None,
    };
    commit(folder, body, tag, now)?;
    Ok(())
}

/// Every member of the gzip stream, into a new temporary copy.
fn decode(folder: &Path, download: Temporary) -> Result<Temporary, FetchError> {
    let decoded = Temporary::create(folder, MANIFEST_FILE);
    let mut file = decoded.open()?;
    let mut stream =
        flate2::read::MultiGzDecoder::new(std::io::BufReader::new(File::open(&download.path)?));
    let mut buffer = vec![0; 64 * 1024];
    let mut size = 0u64;
    loop {
        let read = match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(FetchError::Gzip(error.to_string())),
        };
        size += read as u64;
        if size > MAX_MANIFEST_BYTES {
            return Err(FetchError::TooLarge);
        }
        file.write_all(&buffer[..read])?;
    }
    file.flush()?;
    Ok(decoded)
}

/// Replace the copy and its tag with the staged ones. See the module
/// comment for the order and what a stop between steps leaves.
fn commit(
    folder: &Path,
    body: Temporary,
    tag: Option<Temporary>,
    now: SystemTime,
) -> std::io::Result<()> {
    match fs::remove_file(folder.join(ETAG_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    File::open(folder)?.sync_all()?;
    body.rename_to(&folder.join(MANIFEST_FILE))?;
    if let Some(tag) = tag {
        #[cfg(test)]
        if FAIL_TAG_RENAME.get() {
            return Err(std::io::Error::other("forced failure of the tag rename"));
        }
        tag.rename_to(&folder.join(ETAG_FILE))?;
    }
    File::open(folder)?.sync_all()?;
    let manifest = OpenOptions::new()
        .write(true)
        .open(folder.join(MANIFEST_FILE))?;
    manifest.set_modified(now)?;
    manifest.sync_all()
}

#[cfg(test)]
thread_local! {
    /// Tests stop a publish at the tag's rename.
    pub(super) static FAIL_TAG_RENAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    fn create(folder: &Path, name: &str) -> Self {
        let path = folder.join(format!(".{name}.{:016x}.tmp", rand::random::<u64>()));
        Self {
            path,
            renamed: false,
        }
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
