//! ADR 0109: a still of the game's last frame, for a gameplay overlay whose
//! window lies over the game. The shell's overlay window has no alpha on
//! Linux, so it cannot show the game through it; it shows this still instead.
//!
//! The host captures the game's display once, right after Leave froze the
//! game and before the shell covers it (`capture`). korrid keeps the image in
//! memory only, never in the library or on disk, and serves it on the surface
//! host's object route as a game image is (`object`), named like one:
//! `/game-assets/<sha256>.jpg`. The overlay publishes it as a `SurfaceMedia`
//! of kind `picture` (`media`).
//!
//! The capture runs `grim` (wlr-screencopy) against the compositor's
//! published Wayland socket. It runs only when the device names grim in
//! `KORRID_GRIM`, as it names `setfacl` in `KORRID_SETFACL`; without it
//! korrid captures nothing and the overlay carries no still.

use korri_surface_treaty::{SurfaceMedia, SurfaceMediaKind};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The stills korrid keeps: the newest few launches. One is enough for the
/// device; more keep a newer launch's still from pushing out the one an
/// overlay still shows.
const KEPT: usize = 4;
/// The capture runs while the Leave transition waits on it.
const CAPTURE_TIMEOUT: Duration = Duration::from_millis(1500);
/// A still larger than this is refused. A 4K JPEG at grim's quality is far
/// below it.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The JPEG quality grim encodes at: a backdrop under a tint, not a picture
/// to study. Measured on the Thor (1920x1080): about 110 KB.
const JPEG_QUALITY: &str = "80";

#[derive(Clone, Debug, PartialEq)]
struct Still {
    launch_id: String,
    asset_id: String,
    bytes: Arc<[u8]>,
    width: u32,
    height: u32,
}

/// The stills of recent launches, newest last.
#[derive(Debug, Default)]
pub(crate) struct PausedFrames {
    stills: Mutex<Vec<Still>>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum StillError {
    #[error("the still is empty or too large")]
    Size,
    #[error("the still is not a JPEG korrid can measure")]
    Malformed,
}

impl PausedFrames {
    /// Keep `bytes` (a JPEG) as the still of `launch_id`, in place of an
    /// older one of the same launch.
    pub(crate) fn store(&self, launch_id: &str, bytes: Vec<u8>) -> Result<(), StillError> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(StillError::Size);
        }
        let (width, height) = jpeg_size(&bytes).ok_or(StillError::Malformed)?;
        let asset_id = format!("{:x}.jpg", Sha256::digest(&bytes));
        let mut stills = self.stills.lock().expect("paused frames poisoned");
        stills.retain(|still| still.launch_id != launch_id);
        stills.push(Still {
            launch_id: launch_id.to_owned(),
            asset_id,
            bytes: bytes.into(),
            width,
            height,
        });
        let excess = stills.len().saturating_sub(KEPT);
        stills.drain(..excess);
        Ok(())
    }

    /// Drop the still of `launch_id`: a failed capture must not leave an
    /// older frame of the same launch in its place.
    pub(crate) fn forget(&self, launch_id: &str) {
        self.stills
            .lock()
            .expect("paused frames poisoned")
            .retain(|still| still.launch_id != launch_id);
    }

    /// The still of `launch_id`, as the overlay publishes it.
    pub(crate) fn media(&self, launch_id: &str) -> Option<SurfaceMedia> {
        let stills = self.stills.lock().expect("paused frames poisoned");
        let still = stills.iter().find(|still| still.launch_id == launch_id)?;
        Some(SurfaceMedia {
            kind: SurfaceMediaKind::Picture,
            url: crate::game_assets::asset_url(&still.asset_id),
            width: still.width,
            height: still.height,
            color: None,
        })
    }

    /// The bytes of the still named `asset_id`, for the object route.
    pub(crate) fn object(&self, asset_id: &str) -> Option<Arc<[u8]>> {
        let stills = self.stills.lock().expect("paused frames poisoned");
        stills
            .iter()
            .find(|still| still.asset_id == asset_id)
            .map(|still| Arc::clone(&still.bytes))
    }
}

/// The content type the object route answers for a still.
pub(crate) const CONTENT_TYPE: &str = "image/jpeg";

/// The one store of this korrid. The host writes it and the surface host
/// reads it; both run in this process.
pub(crate) fn frames() -> &'static PausedFrames {
    static FRAMES: std::sync::OnceLock<PausedFrames> = std::sync::OnceLock::new();
    FRAMES.get_or_init(PausedFrames::default)
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    reader
        .into_dimensions()
        .ok()
        .filter(|(w, h)| *w > 0 && *h > 0)
}

/// Where a capture runs: grim and the compositor's Wayland socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Capturer {
    grim: PathBuf,
    wayland_socket: PathBuf,
}

impl Capturer {
    /// From `KORRID_GRIM` and `KORRID_COMPOSITOR_WAYLAND_SOCKET`; none when
    /// either is absent.
    pub(crate) fn from_env() -> Option<Self> {
        Some(Self {
            grim: std::env::var_os("KORRID_GRIM").map(PathBuf::from)?,
            wayland_socket: std::env::var_os("KORRID_COMPOSITOR_WAYLAND_SOCKET")
                .map(PathBuf::from)?,
        })
    }

    #[cfg(test)]
    pub(crate) fn new(grim: &Path, wayland_socket: &Path) -> Self {
        Self {
            grim: grim.to_owned(),
            wayland_socket: wayland_socket.to_owned(),
        }
    }

    /// The arguments grim gets: one output when korrid names it, JPEG to
    /// standard output.
    fn arguments(output: Option<&str>) -> Vec<String> {
        let mut arguments = Vec::new();
        if let Some(output) = output {
            arguments.extend(["-o".to_owned(), output.to_owned()]);
        }
        arguments.extend(
            ["-t", "jpeg", "-q", JPEG_QUALITY, "-"]
                .into_iter()
                .map(str::to_owned),
        );
        arguments
    }

    /// Capture `output` (the whole layout when none) as JPEG bytes.
    pub(crate) fn capture(&self, output: Option<&str>) -> Result<Vec<u8>, String> {
        // libwayland takes an absolute WAYLAND_DISPLAY as the socket itself.
        // grim gets nothing else of korrid's environment.
        let mut command = Command::new(&self.grim);
        command.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        let mut child = command
            .args(Self::arguments(output))
            .env("WAYLAND_DISPLAY", &self.wayland_socket)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("grim did not start: {error}"))?;
        let mut stdout = child.stdout.take().ok_or("grim has no output")?;
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout
                .by_ref()
                .take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map(|_| bytes)
        });
        let deadline = Instant::now() + CAPTURE_TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("grim did not finish in time".into());
                }
                Err(error) => return Err(format!("grim could not be waited on: {error}")),
            }
        };
        let bytes = reader
            .join()
            .map_err(|_| "grim's output reader failed")?
            .map_err(|error| format!("grim's output could not be read: {error}"))?;
        if !status.success() {
            return Err(format!("grim failed: {status}"));
        }
        Ok(bytes)
    }
}

/// Capture the game's display as the still of `launch_id`. The host calls
/// this right after Leave froze the game and before the shell covers it;
/// `output` names the display that shows the game (the main display), and
/// is asked only when a capture runs. It never fails the Leave: a still that
/// cannot be had is journaled and absent, and the overlay opens without one.
pub(crate) fn capture(launch_id: &str, output: impl FnOnce() -> Option<String>) {
    let Some(capturer) = Capturer::from_env() else {
        return;
    };
    capture_with(frames(), &capturer, launch_id, output().as_deref());
}

pub(crate) fn capture_with(
    frames: &PausedFrames,
    capturer: &Capturer,
    launch_id: &str,
    output: Option<&str>,
) {
    let started = Instant::now();
    let outcome = capturer
        .capture(output)
        .and_then(|bytes| frames.store(launch_id, bytes).map_err(|e| e.to_string()));
    let elapsed = started.elapsed().as_millis();
    match outcome {
        Ok(()) => eprintln!("<6>korrid: PausedFrameCaptured {{ ms: {elapsed} }}"),
        Err(reason) => {
            frames.forget(launch_id);
            eprintln!("<4>korrid: PausedFrameFailed {{ ms: {elapsed}, reason: {reason} }}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(width: u32, height: u32, shade: u8) -> Vec<u8> {
        let image = image::RgbImage::from_pixel(width, height, image::Rgb([shade, 20, 40]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn a_still_is_served_by_its_content_name_and_measured() {
        let frames = PausedFrames::default();
        let bytes = jpeg(64, 36, 200);
        frames.store("launch-a", bytes.clone()).unwrap();
        let media = frames.media("launch-a").unwrap();
        assert_eq!(media.kind, SurfaceMediaKind::Picture);
        assert_eq!((media.width, media.height), (64, 36));
        assert_eq!(media.color, None);
        let asset_id = media.url.strip_prefix("/game-assets/").unwrap();
        assert_eq!(asset_id, format!("{:x}.jpg", Sha256::digest(&bytes)));
        assert_eq!(&*frames.object(asset_id).unwrap(), bytes.as_slice());
        // Only its own launch's overlay publishes it.
        assert_eq!(frames.media("launch-b"), None);
    }

    #[test]
    fn a_new_capture_replaces_the_launch_still_and_a_failed_one_leaves_none() {
        let frames = PausedFrames::default();
        frames.store("launch", jpeg(8, 8, 10)).unwrap();
        let old = frames.media("launch").unwrap();
        frames.store("launch", jpeg(16, 8, 250)).unwrap();
        let new = frames.media("launch").unwrap();
        assert_ne!(old.url, new.url);
        assert!(frames
            .object(old.url.strip_prefix("/game-assets/").unwrap())
            .is_none());
        assert_eq!(
            frames.store("launch", b"not a jpeg".to_vec()),
            Err(StillError::Malformed)
        );
        assert_eq!(frames.store("launch", Vec::new()), Err(StillError::Size));
        // A failed capture forgets the launch's older still.
        let capturer = Capturer::new(Path::new("/nonexistent/grim"), Path::new("/nonexistent"));
        capture_with(&frames, &capturer, "launch", Some("DSI-1"));
        assert_eq!(frames.media("launch"), None);
    }

    #[test]
    fn korrid_keeps_only_the_newest_stills() {
        let frames = PausedFrames::default();
        for n in 0..(KEPT + 2) {
            frames
                .store(&format!("launch-{n}"), jpeg(8, 8, n as u8))
                .unwrap();
        }
        assert_eq!(frames.media("launch-0"), None);
        assert_eq!(frames.media("launch-1"), None);
        assert!(frames.media(&format!("launch-{}", KEPT + 1)).is_some());
    }

    #[test]
    fn grim_captures_one_output_as_jpeg_to_standard_output() {
        assert_eq!(
            Capturer::arguments(Some("DSI-2")),
            ["-o", "DSI-2", "-t", "jpeg", "-q", "80", "-"]
        );
        assert_eq!(Capturer::arguments(None), ["-t", "jpeg", "-q", "80", "-"]);
    }

    #[test]
    fn a_capture_reads_grim_and_names_the_socket_and_output() {
        let root = tempfile::tempdir().unwrap();
        let image = root.path().join("frame.jpg");
        std::fs::write(&image, jpeg(32, 18, 90)).unwrap();
        let seen = root.path().join("seen");
        // A stand-in grim: records what it was given, prints a JPEG.
        let grim = root.path().join("grim");
        std::fs::write(
            &grim,
            format!(
                "#!/bin/sh\necho \"$WAYLAND_DISPLAY $*\" > {}\ncat {}\n",
                seen.display(),
                image.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&grim, std::fs::Permissions::from_mode(0o755)).unwrap();
        let frames = PausedFrames::default();
        let socket = root.path().join("korri-wayland");
        capture_with(
            &frames,
            &Capturer::new(&grim, &socket),
            "launch",
            Some("DSI-2"),
        );
        assert_eq!(
            std::fs::read_to_string(&seen).unwrap().trim(),
            format!("{} -o DSI-2 -t jpeg -q 80 -", socket.display())
        );
        let media = frames.media("launch").unwrap();
        assert_eq!((media.width, media.height), (32, 18));
    }
}
