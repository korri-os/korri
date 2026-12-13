//! A source's pictures (ADR 0123, point 5): korrid fetches each `coverUrl`
//! once, measures it, and keeps it in memory only, never in the library or
//! on disk. The surface host's object route answers it as it answers the
//! paused frame (`paused_frame.rs`), named like a game image:
//! `/game-assets/<sha256>.<jpg|png|webp>`. The model publishes it as a
//! `SurfaceMedia` of kind `picture`.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use futures::future::BoxFuture;
use korri_surface_treaty::{SurfaceMedia, SurfaceMediaKind};
use sha2::{Digest, Sha256};

/// The pictures korrid keeps: the newest this many. A page of posters is
/// far fewer.
const KEPT: usize = 400;

/// Fetches one picture of a source: `(source id, address)` to its bytes.
pub type Fetch =
    Arc<dyn Fn(String, String) -> BoxFuture<'static, Result<Vec<u8>, String>> + Send + Sync>;

#[derive(Clone, Debug)]
struct Picture {
    asset_id: String,
    bytes: Arc<[u8]>,
    content_type: &'static str,
    width: u32,
    height: u32,
}

#[derive(Clone, Debug)]
enum Entry {
    Fetching,
    Ready(Picture),
    Failed,
}

#[derive(Debug, Default)]
struct Entries {
    by_url: HashMap<String, Entry>,
    /// Addresses in the order korrid asked for them, oldest first.
    order: VecDeque<String>,
}

#[derive(Debug, Default)]
pub struct Pictures {
    entries: Mutex<Entries>,
}

impl Pictures {
    /// The measured picture of `url`, once korrid has it.
    pub fn media(&self, url: &str) -> Option<SurfaceMedia> {
        let entries = self.entries.lock().expect("pictures poisoned");
        match entries.by_url.get(url)? {
            Entry::Ready(picture) => Some(SurfaceMedia {
                kind: SurfaceMediaKind::Picture,
                url: crate::game_assets::asset_url(&picture.asset_id),
                width: picture.width,
                height: picture.height,
                color: None,
            }),
            _ => None,
        }
    }

    /// The addresses of `urls` korrid has not asked for yet; they are now
    /// being fetched.
    pub fn claim(&self, urls: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut entries = self.entries.lock().expect("pictures poisoned");
        let mut claimed = Vec::new();
        for url in urls {
            if entries.by_url.contains_key(&url) {
                continue;
            }
            entries.by_url.insert(url.clone(), Entry::Fetching);
            entries.order.push_back(url.clone());
            claimed.push(url);
        }
        while entries.order.len() > KEPT {
            if let Some(old) = entries.order.pop_front() {
                entries.by_url.remove(&old);
            }
        }
        claimed
    }

    /// Keep the fetched bytes of `url`, when they are a picture korrid can
    /// measure. False when they are not.
    pub fn store(&self, url: &str, bytes: Vec<u8>) -> bool {
        let picture = measure(bytes);
        let mut entries = self.entries.lock().expect("pictures poisoned");
        let Some(entry) = entries.by_url.get_mut(url) else {
            return false;
        };
        *entry = picture.clone().map_or(Entry::Failed, Entry::Ready);
        picture.is_some()
    }

    /// The fetch of `url` failed; korrid does not ask again until it
    /// forgets it.
    pub fn failed(&self, url: &str) {
        if let Some(entry) = self
            .entries
            .lock()
            .expect("pictures poisoned")
            .by_url
            .get_mut(url)
        {
            *entry = Entry::Failed;
        }
    }

    /// The bytes and type of the picture named `asset_id`, for the object
    /// route.
    pub fn object(&self, asset_id: &str) -> Option<(Arc<[u8]>, &'static str)> {
        let entries = self.entries.lock().expect("pictures poisoned");
        entries.by_url.values().find_map(|entry| match entry {
            Entry::Ready(picture) if picture.asset_id == asset_id => {
                Some((Arc::clone(&picture.bytes), picture.content_type))
            }
            _ => None,
        })
    }
}

/// The one store of this korrid: the session fills it, the surface host's
/// object route reads it. Both run in this process.
pub fn store() -> Arc<Pictures> {
    static STORE: std::sync::OnceLock<Arc<Pictures>> = std::sync::OnceLock::new();
    STORE.get_or_init(Arc::default).clone()
}

fn measure(bytes: Vec<u8>) -> Option<Picture> {
    if bytes.is_empty() || bytes.len() > crate::game_assets::MAX_ASSET_BYTES {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    let (extension, content_type) = match format {
        image::ImageFormat::Jpeg => ("jpg", "image/jpeg"),
        image::ImageFormat::Png => ("png", "image/png"),
        image::ImageFormat::WebP => ("webp", "image/webp"),
        _ => return None,
    };
    let (width, height) = image::ImageReader::with_format(std::io::Cursor::new(&bytes[..]), format)
        .into_dimensions()
        .ok()
        .filter(|(w, h)| *w > 0 && *h > 0)?;
    Some(Picture {
        asset_id: format!("{:x}.{extension}", Sha256::digest(&bytes)),
        bytes: bytes.into(),
        content_type,
        width,
        height,
    })
}

/// The production fetch: korrid's own HTTP, without credentials (a
/// source's picture route needs none), reaching private and tailnet
/// addresses only for an owner-placed plugin, as its turns do.
pub fn fetch(registry: crate::media::turns::Registry) -> Fetch {
    Arc::new(move |source: String, url: String| {
        let registry = registry.clone();
        Box::pin(async move {
            let url = url::Url::parse(&url).map_err(|e| e.to_string())?;
            let private = tokio::task::spawn_blocking(move || {
                registry().is_some_and(|registry| {
                    registry
                        .watching_source(&source)
                        .is_some_and(|(_, owner)| registry.owner_placed(owner))
                })
            })
            .await
            .unwrap_or(false);
            let engine = if private {
                crate::acquisition::DownloadEngine::for_private_network()
            } else {
                crate::acquisition::DownloadEngine::default()
            };
            engine
                .fetch_picture(&url, crate::game_assets::MAX_ASSET_BYTES)
                .await
                .map_err(|failure| format!("{failure:?}"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbImage::new(width, height)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn a_picture_is_fetched_once_measured_and_served_from_memory() {
        let pictures = Pictures::default();
        let url = "http://jellyfin.lan/Items/m/Images/Primary".to_owned();
        assert_eq!(pictures.claim([url.clone(), url.clone()]), [url.clone()]);
        assert!(pictures.claim([url.clone()]).is_empty(), "asked once");
        assert!(pictures.media(&url).is_none(), "not fetched yet");
        assert!(pictures.store(&url, png(20, 30)));
        let media = pictures.media(&url).unwrap();
        assert_eq!((media.width, media.height), (20, 30));
        assert_eq!(media.kind, SurfaceMediaKind::Picture);
        let asset = media.url.rsplit('/').next().unwrap();
        assert!(asset.ends_with(".png"), "{asset}");
        let (bytes, kind) = pictures.object(asset).unwrap();
        assert_eq!((bytes.len() > 0, kind), (true, "image/png"));
        let text = "http://jellyfin.lan/not-a-picture".to_owned();
        pictures.claim([text.clone()]);
        assert!(!pictures.store(&text, b"<html>".to_vec()));
        assert!(pictures.media(&text).is_none());
    }
}
