//! Pure logic of the transcript image previews: thumbnail geometry, the downscaling decode and
//! the bounded LRU the previews live in. No GPUI entity or window here, so it is unit-tested
//! directly (`thumbs_tests.rs`); the entity that drives it is [`super::thumb_cache`].

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, ImageReader, RgbaImage};
use pled_harness_i18n::t;
use pled_harness_types::ImageRef;

/// Height of every preview in the transcript, in logical pixels.
pub const THUMB_H: u32 = 88;
/// Narrowest preview (a tall screenshot is cropped to this width, not squeezed).
pub const THUMB_MIN_W: u32 = 40;
/// Widest preview (a panorama is cropped to this width).
pub const THUMB_MAX_W: u32 = 220;
/// Texture pixels per logical pixel: 2 keeps the preview sharp on HiDPI screens.
const DECODE_SCALE: u32 = 2;
/// Longest edge of the full-size lightbox texture (stored images are already <= 1568).
pub const LIGHTBOX_MAX_EDGE: u32 = 2048;
/// Stored files are small (the daemon caps prepared bytes); anything bigger is not read.
pub const MAX_FILE_BYTES: u64 = pled_harness_image::prepare::MAX_INPUT_BYTES as u64;

/// Most previews kept decoded at once; the screen shows far fewer.
pub const MAX_ENTRIES: usize = 64;
/// Most texture bytes kept at once. A preview is at most `440 x 176 x 4` = 310 KB.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Size of the preview box for an image of `width x height`: fixed height, width by aspect
/// ratio within `THUMB_MIN_W..=THUMB_MAX_W`; a square when the size is unknown.
pub fn thumb_size(width: Option<u32>, height: Option<u32>) -> (u32, u32) {
    match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            let ideal = (u64::from(THUMB_H) * u64::from(w) + u64::from(h) / 2) / u64::from(h);
            let ideal = u32::try_from(ideal).unwrap_or(THUMB_MAX_W);
            (ideal.clamp(THUMB_MIN_W, THUMB_MAX_W), THUMB_H)
        }
        _ => (THUMB_H, THUMB_H),
    }
}

/// The largest centred rectangle of `w x h` with the aspect ratio `tw : th`, as
/// `(x, y, width, height)`: what an `object-fit: cover` preview shows.
pub fn cover_crop(w: u32, h: u32, tw: u32, th: u32) -> (u32, u32, u32, u32) {
    if w == 0 || h == 0 || tw == 0 || th == 0 {
        return (0, 0, w, h);
    }
    let (cw, ch) = if u64::from(w) * u64::from(th) >= u64::from(h) * u64::from(tw) {
        let cw = u64::from(h) * u64::from(tw) / u64::from(th);
        (u32::try_from(cw).unwrap_or(w).clamp(1, w), h)
    } else {
        let ch = u64::from(w) * u64::from(th) / u64::from(tw);
        (w, u32::try_from(ch).unwrap_or(h).clamp(1, h))
    };
    ((w - cw) / 2, (h - ch) / 2, cw, ch)
}

/// Fits `w x h` inside a `max_edge` square without enlarging it.
pub fn fit_within(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= max_edge || long == 0 {
        return (w, h);
    }
    let scale = |side: u32| {
        let v = u64::from(side) * u64::from(max_edge) / u64::from(long);
        u32::try_from(v).unwrap_or(max_edge).max(1)
    };
    (scale(w), scale(h))
}

/// Text of the fallback chip (no readable file): the name and size, as before previews existed.
pub fn chip_label(image: &ImageRef, index: usize) -> String {
    let base = image
        .name
        .clone()
        .unwrap_or_else(|| t!("transcript-image-default-name", number = index + 1));
    match (image.width, image.height) {
        (Some(w), Some(h)) => format!("{base} ({w}×{h})"),
        _ => base,
    }
}

/// Hover text of a preview: the name, the pixel size and the size on disk when known.
pub fn tooltip_label(image: &ImageRef, index: usize, file_bytes: Option<u64>) -> String {
    let mut parts = vec![
        image
            .name
            .clone()
            .unwrap_or_else(|| t!("transcript-image-default-name", number = index + 1)),
    ];
    if let (Some(w), Some(h)) = (image.width, image.height) {
        parts.push(format!("{w}×{h}"));
    }
    if let Some(bytes) = file_bytes {
        parts.push(pled_harness_types::format_bytes(
            usize::try_from(bytes).unwrap_or(usize::MAX),
        ));
    }
    parts.join(" · ")
}

/// A decoded picture in the BGRA byte order GPUI textures use.
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Decoded {
    /// Wraps the pixels as a GPUI texture source.
    pub fn into_render_image(self) -> Option<Arc<RenderImage>> {
        let rgba = RgbaImage::from_raw(self.width, self.height, self.bgra)?;
        Some(Arc::new(RenderImage::new(vec![Frame::new(rgba)])))
    }
}

fn into_bgra(img: image::DynamicImage) -> Decoded {
    let mut rgba = img.into_rgba8();
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    for px in pixels {
        px.swap(0, 2);
    }
    Decoded {
        width: rgba.width(),
        height: rgba.height(),
        bgra: rgba.into_raw(),
    }
}

/// Decodes `raw`, crops it to the `tw x th` box like `object-fit: cover` and downscales the
/// crop to at most `DECODE_SCALE` texture pixels per box pixel. The full-size pixels live only
/// for the duration of this call; the result is at most `2 tw x 2 th x 4` bytes.
// Stored images come out of `pled_harness_image::prepare` (long side <= 1568), so the decode is
// bounded; the file size is checked before reading in `thumb_cache`.
pub fn decode_thumb(raw: &[u8], tw: u32, th: u32) -> Option<Decoded> {
    let img = ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let (x, y, cw, ch) = cover_crop(img.width(), img.height(), tw, th);
    let cropped = img.crop_imm(x, y, cw, ch);
    let (dw, dh) = (cw.min(tw * DECODE_SCALE), ch.min(th * DECODE_SCALE));
    let scaled = if (dw, dh) == (cw, ch) {
        cropped
    } else {
        cropped.thumbnail_exact(dw, dh)
    };
    Some(into_bgra(scaled))
}

/// The host prepares one PNG or JPEG. Enforce the wire and pixel caps here too,
/// before allocating decoded pixels, even if the host sends something else.
pub(super) fn decode_remote(data: &str) -> Option<Decoded> {
    use base64::prelude::*;
    use pled_harness_image::prepare::{MAX_LONG_SIDE, MAX_PREPARED_BYTES};

    if data.len() > MAX_PREPARED_BYTES.div_ceil(3) * 4 {
        return None;
    }
    let raw = BASE64_STANDARD.decode(data).ok()?;
    if raw.len() > MAX_PREPARED_BYTES {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_LONG_SIDE);
    limits.max_image_height = Some(MAX_LONG_SIDE);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    Some(into_bgra(reader.decode().ok()?))
}

/// Decodes `raw` whole, downscaled to `max_edge` on the long side (the lightbox texture).
pub fn decode_full(raw: &[u8], max_edge: u32) -> Option<Decoded> {
    let img = ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let (w, h) = fit_within(img.width(), img.height(), max_edge);
    let img = if (w, h) == (img.width(), img.height()) {
        img
    } else {
        img.thumbnail_exact(w, h)
    };
    Some(into_bgra(img))
}

struct Slot<V> {
    value: V,
    bytes: usize,
    used: u64,
}

/// A map capped by entry count and by total bytes; the least recently used entries go first.
///
/// Owner: [`super::thumb_cache::ThumbCache`]. The caller gets every dropped value back so it can
/// release the GPU texture behind it.
pub struct Lru<V> {
    map: HashMap<String, Slot<V>>,
    bytes: usize,
    tick: u64,
    max_entries: usize,
    max_bytes: usize,
}

impl<V> Lru<V> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            bytes: 0,
            tick: 0,
            max_entries,
            max_bytes,
        }
    }

    /// The value for `key`, marked as just used.
    pub fn get(&mut self, key: &str) -> Option<&V> {
        self.tick += 1;
        let tick = self.tick;
        self.map.get_mut(key).map(|slot| {
            slot.used = tick;
            &slot.value
        })
    }

    /// Stores `value` (`bytes` large) and returns what had to go: the replaced value and the
    /// least recently used ones until both caps hold. The new entry is always kept.
    pub fn insert(&mut self, key: String, value: V, bytes: usize) -> Vec<V> {
        self.tick += 1;
        let mut dropped = Vec::new();
        if let Some(old) = self.map.insert(
            key,
            Slot {
                value,
                bytes,
                used: self.tick,
            },
        ) {
            self.bytes -= old.bytes;
            dropped.push(old.value);
        }
        self.bytes += bytes;
        while self.map.len() > 1
            && (self.map.len() > self.max_entries || self.bytes > self.max_bytes)
        {
            let Some(oldest) = self
                .map
                .iter()
                .min_by_key(|(_, slot)| slot.used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(slot) = self.map.remove(&oldest) {
                self.bytes -= slot.bytes;
                dropped.push(slot.value);
            }
        }
        dropped
    }

    /// Empties the map and returns every value.
    pub fn drain(&mut self) -> Vec<V> {
        self.bytes = 0;
        self.map.drain().map(|(_, slot)| slot.value).collect()
    }
}

#[cfg(test)]
impl<V> Lru<V> {
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
#[path = "thumbs_tests.rs"]
mod thumbs_tests;
