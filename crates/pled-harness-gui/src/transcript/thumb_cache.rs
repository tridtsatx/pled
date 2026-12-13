//! [`ThumbCache`]: the entity that loads the transcript's image previews off the UI thread and
//! keeps them in a bounded LRU.
//!
//! * Bytes: the daemon's content-addressed image store (`pled_harness_image::store`), found by the
//!   `hash` every transcript image carries, so history and resumed sessions need nothing extra.
//! * Owner: `TranscriptView` holds the one entity.
//! * Cap: [`MAX_ENTRIES`] previews and [`MAX_BYTES`] of textures, least recently used first (a
//!   preview is touched every time its message is painted, so what is on screen stays).
//! * Invalidation: [`ThumbCache::clear`] on a session switch or a transcript reset; evicted and
//!   cleared textures are released from the GPU atlas right away. A file the store evicted is
//!   remembered as missing until then.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{AppContext as _, Context, RenderImage};
use pled_harness_types::ImageRef;

use super::thumbs::{
    Decoded, LIGHTBOX_MAX_EDGE, Lru, MAX_BYTES, MAX_ENTRIES, MAX_FILE_BYTES, decode_full,
    decode_thumb, thumb_size,
};

/// A decoded preview and the size of the file it came from.
#[derive(Clone)]
pub struct Thumb {
    pub image: Arc<RenderImage>,
    pub file_bytes: u64,
}

/// Where one preview stands.
#[derive(Clone)]
pub enum ThumbState {
    /// Decoding in the background; a placeholder of the final size is shown.
    Loading,
    Ready(Thumb),
    /// The file is gone or unreadable; the text chip is shown.
    Missing,
}

impl ThumbState {
    fn bytes(&self) -> usize {
        match self {
            Self::Ready(thumb) => thumb.image.as_bytes(0).map_or(0, <[u8]>::len),
            Self::Loading | Self::Missing => 0,
        }
    }
}

/// Reads the stored file for `hash`; `None` when it is not (or no longer) in the store.
pub fn read_stored(hash: &str) -> Option<(Vec<u8>, u64)> {
    let store = pled_harness_image::store::global()?;
    let path = store.path_of(hash)?;
    let len = std::fs::metadata(&path).ok()?.len();
    if len > MAX_FILE_BYTES {
        return None;
    }
    // `load` also bumps the file's LRU stamp, which keeps a referenced image from being evicted.
    let raw = store.load(hash).ok()?;
    Some((raw, len))
}

/// Decodes the preview of the stored image `hash` (blocking; runs on the background executor).
fn load_thumb(hash: &str, width: Option<u32>, height: Option<u32>) -> Option<Thumb> {
    let (raw, file_bytes) = read_stored(hash)?;
    let (tw, th) = thumb_size(width, height);
    let image = decode_thumb(&raw, tw, th)?.into_render_image()?;
    Some(Thumb { image, file_bytes })
}

/// Decodes the full-size lightbox texture of the stored image `hash` (blocking).
pub fn load_full(hash: &str) -> Option<Arc<RenderImage>> {
    let (raw, _) = read_stored(hash)?;
    decode_full(&raw, LIGHTBOX_MAX_EDGE).and_then(Decoded::into_render_image)
}

/// Decodes the full-size lightbox texture of the image file at `path` (blocking); `None` when
/// it is missing, larger than [`MAX_FILE_BYTES`] or not an image.
pub fn load_file(path: &str) -> Option<Arc<RenderImage>> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    let raw = std::fs::read(path).ok()?;
    decode_full(&raw, LIGHTBOX_MAX_EDGE).and_then(Decoded::into_render_image)
}

pub struct ThumbCache {
    ready: Lru<ThumbState>,
    /// Hashes being decoded right now; bounded by what the screen asked for.
    loading: HashSet<String>,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self {
            ready: Lru::new(MAX_ENTRIES, MAX_BYTES),
            loading: HashSet::new(),
        }
    }
}

impl ThumbCache {
    /// The state of `image`'s preview; the first ask starts the background decode and the
    /// entity notifies when it lands.
    pub fn state(&mut self, image: &ImageRef, cx: &mut Context<Self>) -> ThumbState {
        if let Some(state) = self.ready.get(&image.hash) {
            return state.clone();
        }
        if self.loading.insert(image.hash.clone()) {
            let hash = image.hash.clone();
            let (width, height) = (image.width, image.height);
            cx.spawn(async move |this, cx| {
                let decode_hash = hash.clone();
                let thumb = cx
                    .background_spawn(async move { load_thumb(&decode_hash, width, height) })
                    .await;
                let _ = this.update(cx, |this, cx| this.finish(hash, thumb, cx));
            })
            .detach();
        }
        ThumbState::Loading
    }

    fn finish(&mut self, hash: String, thumb: Option<Thumb>, cx: &mut Context<Self>) {
        // A `clear` in between forgot this request: the result is stale.
        if !self.loading.remove(&hash) {
            return;
        }
        if thumb.is_none() {
            log::debug!("image preview {hash}: file unreadable or missing");
        }
        let state = thumb.map_or(ThumbState::Missing, ThumbState::Ready);
        let bytes = state.bytes();
        let dropped = self.ready.insert(hash, state, bytes);
        release(dropped, cx);
        cx.notify();
    }

    /// Forgets every preview and request (session switch, transcript reset).
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.loading.clear();
        let dropped = self.ready.drain();
        release(dropped, cx);
    }
}

/// Frees the GPU textures of dropped previews.
fn release(states: Vec<ThumbState>, cx: &mut Context<ThumbCache>) {
    for state in states {
        if let ThumbState::Ready(thumb) = state {
            cx.drop_image(thumb.image, None);
        }
    }
}
