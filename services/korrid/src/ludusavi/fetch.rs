//! The conditional download of the manifest.
//!
//! The manifest's README: store the `ETag` of the last download, send it as
//! `If-None-Match`, and treat `304` as "no update". korrid keeps the copy as
//! `manifest.yaml` and the tag, byte for byte as the server sent it, as
//! `manifest.etag`. The copy's modification time is when korrid last knew
//! it was current; a `304` moves it forward.
//!
//! One check has an overall deadline that covers the whole worker:
//! connecting, the answer, the body, decoding, staging and indexing. The
//! worker runs on its own thread. At the deadline the caller stops waiting
//! for it and returns, so a call korrid cannot cancel (a blocking write,
//! or the system's name lookup under reqwest) holds neither the caller nor
//! the one-at-a-time claim. Such a worker is abandoned: it never starts to
//! publish. A worker starts to publish only before the deadline, and then
//! the caller waits for that local work to end, so no second check runs
//! beside it.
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
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant, SystemTime},
};

use reqwest::{
    header::{self, HeaderValue},
    StatusCode,
};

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

/// One conditional GET of `url`, which ends within `deadline` or fails. The
/// caller returns at the deadline whatever the worker is doing; see the
/// module comment.
pub(super) fn check(
    folder: &Path,
    url: &str,
    now: SystemTime,
    deadline: Duration,
) -> Result<Checked, FetchError> {
    let ends = Instant::now() + deadline;
    let worker = Worker {
        folder: folder.to_owned(),
        url: url.to_owned(),
        now,
        ends,
        deadline,
        state: Arc::new(AtomicU8::new(RUNNING)),
    };
    let state = worker.state.clone();
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("korrid-ludusavi-check".into())
        .spawn(move || {
            let result = worker.run();
            #[cfg(test)]
            if let Some(hooks) = hooks::get(&worker.folder) {
                hooks.finish();
            }
            // The caller may have stopped waiting.
            let _ = send.send(result);
        })?;
    let stopped = || FetchError::Storage(std::io::Error::other("the manifest check stopped"));
    match receive.recv_timeout(ends.saturating_duration_since(Instant::now())) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(stopped()),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            if state
                .compare_exchange(RUNNING, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Err(FetchError::Deadline(deadline));
            }
            // The worker started to publish before the deadline. That is
            // local work; a second check must not run beside it.
            receive.recv().unwrap_or_else(|_| Err(stopped()))
        }
    }
}

/// The worker has not started to publish, and may.
const RUNNING: u8 = 0;
/// The worker started to publish before the deadline.
const PUBLISHING: u8 = 1;
/// The caller stopped waiting: the worker never publishes.
const ABANDONED: u8 = 2;

struct Worker {
    folder: PathBuf,
    url: String,
    now: SystemTime,
    ends: Instant,
    deadline: Duration,
    state: Arc<AtomicU8>,
}

impl Worker {
    fn run(&self) -> Result<Checked, FetchError> {
        let folder = self.folder.as_path();
        let manifest = folder.join(MANIFEST_FILE);
        remove_temporaries(folder);
        let tag = manifest.exists().then(|| read_tag(folder)).flatten();
        #[cfg(test)]
        hooks::reach(folder, hooks::Stage::Download);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let answer = runtime.block_on(async {
            tokio::time::timeout(self.left(), download(folder, &self.url, tag.as_ref())).await
        });
        // A name lookup runs on a blocking thread that korrid cannot stop;
        // do not wait for it.
        runtime.shutdown_background();
        let answer = answer.map_err(|_| self.late())??;
        match answer {
            Answer::NotModified => {
                self.start_publish()?;
                OpenOptions::new()
                    .write(true)
                    .open(&manifest)?
                    .set_modified(self.now)?;
                Ok(Checked::Current)
            }
            Answer::Body { body, gzip, tag } => {
                let (body, tag) = self.stage(body, gzip, tag)?;
                self.start_publish()?;
                commit(folder, body, tag, self.now)?;
                Ok(Checked::Updated)
            }
        }
    }

    fn left(&self) -> Duration {
        self.ends.saturating_duration_since(Instant::now())
    }

    fn late(&self) -> FetchError {
        FetchError::Deadline(self.deadline)
    }

    /// Only before the deadline, and only while the caller still waits.
    fn start_publish(&self) -> Result<(), FetchError> {
        #[cfg(test)]
        hooks::reach(&self.folder, hooks::Stage::Publish);
        if self.left().is_zero() {
            return Err(self.late());
        }
        self.state
            .compare_exchange(RUNNING, PUBLISHING, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| self.late())
    }

    /// The new copy and its tag in temporary files, the copy indexed.
    fn stage(
        &self,
        body: Temporary,
        gzip: bool,
        tag: Option<Vec<u8>>,
    ) -> Result<(Temporary, Option<Temporary>), FetchError> {
        let folder = self.folder.as_path();
        let body = if gzip { self.decode(body)? } else { body };
        let file = OpenOptions::new().write(true).open(&body.path)?;
        // Not current until the whole publish completes.
        file.set_modified(SystemTime::UNIX_EPOCH)?;
        file.sync_all()?;
        if self.left().is_zero() {
            return Err(self.late());
        }
        // Only a copy whose every entry a lookup can read replaces the last
        // good one.
        Index::build(File::open(&body.path)?)?;
        let tag = match tag {
            Some(tag) => {
                let staged = Temporary::create(folder, ETAG_FILE);
                let mut file = staged.open()?;
                file.write_all(&tag)?;
                file.sync_all()?;
                Some(staged)
            }
            None => None,
        };
        Ok((body, tag))
    }

    /// Every member of the gzip stream, into a new temporary copy.
    fn decode(&self, download: Temporary) -> Result<Temporary, FetchError> {
        let decoded = Temporary::create(&self.folder, MANIFEST_FILE);
        let mut file = decoded.open()?;
        let mut stream =
            flate2::read::MultiGzDecoder::new(std::io::BufReader::new(File::open(&download.path)?));
        let mut buffer = vec![0; 64 * 1024];
        let mut size = 0u64;
        loop {
            if self.left().is_zero() {
                return Err(self.late());
            }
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
}

enum Answer {
    NotModified,
    /// The body as the server sent it, in a temporary file.
    Body {
        body: Temporary,
        gzip: bool,
        /// The `ETag` value's bytes, as the server sent them.
        tag: Option<Vec<u8>>,
    },
}

async fn download(
    folder: &Path,
    url: &str,
    tag: Option<&HeaderValue>,
) -> Result<Answer, FetchError> {
    let transport = |error: reqwest::Error| FetchError::Transport(error.to_string());
    // reqwest decodes no body here: korrid asks for gzip and decodes it.
    let client = reqwest::Client::builder()
        .user_agent(concat!("Korri/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(transport)?;
    let mut request = client.get(url).header(header::ACCEPT_ENCODING, "gzip");
    if let Some(tag) = tag {
        request = request.header(header::IF_NONE_MATCH, tag.clone());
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
        .map(HeaderValue::as_bytes)
        .filter(|value| !value.is_empty() && value.len() <= MAX_ETAG_BYTES)
        .map(<[u8]>::to_vec);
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
        if hooks::get(folder).is_some_and(|hooks| hooks.fail_tag_rename) {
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

/// The stored tag, byte for byte, when it can be sent again.
fn read_tag(folder: &Path) -> Option<HeaderValue> {
    let tag = fs::read(folder.join(ETAG_FILE)).ok()?;
    if tag.is_empty() || tag.len() > MAX_ETAG_BYTES {
        return None;
    }
    HeaderValue::from_bytes(&tag).ok()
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

/// Tests stop a check's worker in one folder at a stage, as a call korrid
/// cannot cancel would, or fail its tag rename.
#[cfg(test)]
pub(super) mod hooks {
    use std::{
        collections::HashMap,
        path::{Path, PathBuf},
        sync::{Arc, Condvar, Mutex},
        time::Duration,
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Stage {
        /// Before the request: where the system's name lookup runs.
        Download,
        /// After staging and indexing, before the publish starts.
        Publish,
    }

    #[derive(Default)]
    pub struct Hooks {
        pub(super) fail_tag_rename: bool,
        pub(super) hold: Option<Stage>,
        /// (held, released, workers finished)
        state: Mutex<(bool, bool, usize)>,
        changed: Condvar,
    }

    static ALL: Mutex<Option<HashMap<PathBuf, Arc<Hooks>>>> = Mutex::new(None);

    pub fn install(folder: &Path, hooks: Hooks) -> Arc<Hooks> {
        let hooks = Arc::new(hooks);
        ALL.lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(folder.to_owned(), hooks.clone());
        hooks
    }

    pub fn remove(folder: &Path) {
        if let Some(all) = ALL.lock().unwrap().as_mut() {
            all.remove(folder);
        }
    }

    pub(super) fn get(folder: &Path) -> Option<Arc<Hooks>> {
        ALL.lock().unwrap().as_ref()?.get(folder).cloned()
    }

    /// Blocks, without any deadline, until the test releases the hold.
    pub(super) fn reach(folder: &Path, stage: Stage) {
        let Some(hooks) = get(folder) else { return };
        if hooks.hold != Some(stage) {
            return;
        }
        let mut state = hooks.state.lock().unwrap();
        state.0 = true;
        hooks.changed.notify_all();
        while !state.1 {
            state = hooks.changed.wait(state).unwrap();
        }
    }

    impl Hooks {
        pub fn failing_tag_rename() -> Self {
            Self {
                fail_tag_rename: true,
                ..Self::default()
            }
        }

        pub fn holding(stage: Stage) -> Self {
            Self {
                hold: Some(stage),
                ..Self::default()
            }
        }

        pub(super) fn finish(&self) {
            self.state.lock().unwrap().2 += 1;
            self.changed.notify_all();
        }

        pub fn held(&self) -> bool {
            self.state.lock().unwrap().0
        }

        pub fn release(&self) {
            self.state.lock().unwrap().1 = true;
            self.changed.notify_all();
        }

        /// True when `workers` workers ended within `limit`.
        pub fn wait_finished(&self, workers: usize, limit: Duration) -> bool {
            let state = self.state.lock().unwrap();
            let (state, _) = self
                .changed
                .wait_timeout_while(state, limit, |state| state.2 < workers)
                .unwrap();
            state.2 >= workers
        }
    }
}
