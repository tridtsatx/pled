//! Inline images on the text side: the image ids drawn into placeholder cells,
//! the half-block cells (the fallback, and the interim picture while a
//! graphics payload is encoded), and the file sizes the chips show.
//!
//! * Owner: one per [`crate::state::transcript::Transcript`] (the main dialog and
//!   the agent panel each have their own) and one for the input's paste strip.
//!   The decode jobs in flight are the app's ([`InlineImageJobs`], one per
//!   process), so a result lands in whichever cache still wants the image.
//! * Ids: a rendered line names its image by an id in its placeholder cells
//!   (`ui::image_rows`), and the frame's image pass (`ui::graphics`) maps the id
//!   back to the [`ImageKey`] here. Ids come from one process-wide counter, so
//!   two caches never hand out the same one and a kitty image id is never
//!   reused for other pixels. At most [`MAX_IDS`]; past that the map starts
//!   over and says so ([`ImageCellCache::take_ids_reset`]), and the transcript
//!   drops its cached lines so they are drawn again with fresh ids.
//! * Cells: keyed by [`ImageKey`] (source, columns, rows); at most
//!   [`MAX_ENTRIES`] entries and [`MAX_BYTES`] bytes, least recently used first;
//!   at most [`MAX_WANTS`] decodes waiting and [`MAX_IN_FLIGHT`] running. Cleared
//!   on terminal resize, `/clear` and snapshot reset. A failed decode is kept
//!   (as an error) so it is not retried every frame.
//! * Decoding never runs on the frame path or in a key handler: a miss records
//!   a want; the event loop decodes on a blocking thread ([`decode`]) and hands
//!   the cells back.
//! * Sizes: a chip asks once per source ([`ImageCellCache::want_size`]); the
//!   event loop reads the file's metadata ([`file_size`]) off the frame path —
//!   no decode — and the transcript redraws the chips showing it. At most
//!   [`MAX_SIZES`] remembered, then the map starts over.
//! * The cells are plain RGB data, independent of the theme, so a theme change
//!   needs no invalidation.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use pled_harness_image::{CellPx, GraphicsProtocol, InlineImage};

use super::lru::Lru;

#[cfg(test)]
#[path = "image_cache_tests.rs"]
mod image_cache_tests;

pub const MAX_ENTRIES: usize = 32;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Decodes one cache asks for between two passes of the event loop.
pub const MAX_WANTS: usize = 16;
/// Decodes running at once across the whole client.
pub const MAX_IN_FLIGHT: usize = 2;
/// Image ids one cache maps before it starts over.
pub const MAX_IDS: usize = 1024;
/// File sizes one cache remembers (one per source drawn).
pub const MAX_SIZES: usize = 256;

/// Where an image's bytes come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageSrc {
    /// The content-addressed store, by hash (transcript images).
    Stored(String),
    /// A file on disk (a paste not sent yet).
    File(PathBuf),
}

impl ImageSrc {
    /// The store hash, for a transcript image.
    pub fn hash(&self) -> Option<&str> {
        match self {
            ImageSrc::Stored(hash) => Some(hash),
            ImageSrc::File(_) => None,
        }
    }
}

/// One image at one cell size.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImageKey {
    pub src: ImageSrc,
    pub cols: u16,
    pub rows: u16,
}

impl ImageKey {
    pub fn stored(hash: &str, cols: u16, rows: u16) -> Self {
        Self {
            src: ImageSrc::Stored(hash.to_string()),
            cols,
            rows,
        }
    }

    /// The store hash, for a transcript image.
    pub fn hash(&self) -> Option<&str> {
        self.src.hash()
    }
}

/// The image settings a frame draws with (`[ui] image*`, the detected
/// protocol, the cell size). Copied into every cache once per frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSettings {
    /// `None`: `[ui] images = off` or an ASCII-only terminal — chips only.
    pub protocol: Option<GraphicsProtocol>,
    /// Half blocks where graphics cannot be drawn; off leaves the space blank.
    pub halfblocks: bool,
    pub cell: CellPx,
    pub max_cols: u16,
    pub max_rows: u16,
    /// Newest images per transcript drawn with real graphics.
    pub live: u16,
    /// Keep the `@path` of an attached image in the message text.
    pub show_path: bool,
    /// The terminal takes 24-bit colour (else half blocks fold to ANSI-16).
    pub truecolor: bool,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            protocol: Some(GraphicsProtocol::HalfBlocks),
            halfblocks: true,
            cell: CellPx::FALLBACK,
            max_cols: 100,
            max_rows: 20,
            live: 8,
            show_path: false,
            truecolor: true,
        }
    }
}

impl ImageSettings {
    /// Whether pictures are drawn at all (else every image is its chip).
    pub fn pictures(&self) -> bool {
        match self.protocol {
            None => false,
            Some(proto) => proto.is_graphics() || self.halfblocks,
        }
    }

    /// The part of the settings the rendered lines depend on: a change here
    /// invalidates the line cache, the rest is read by the frame's image pass.
    pub fn line_key(&self) -> (bool, CellPx, u16, u16, bool) {
        (
            self.pictures(),
            self.cell,
            self.max_cols,
            self.max_rows,
            self.show_path,
        )
    }
}

/// What the cache holds for a key.
#[derive(Clone, Debug)]
pub enum Lookup {
    Ready(Arc<InlineImage>),
    /// The decode failed; the message says why.
    Failed(String),
    /// Not decoded yet: a want was recorded.
    Pending,
}

type Decoded = Result<Arc<InlineImage>, String>;

/// What a decode job hands back.
pub type DecodeResult = Result<InlineImage, String>;

static NEXT_ID: AtomicU32 = AtomicU32::new(1);

/// A fresh image id, never 0 and never past what a placeholder cell carries.
fn next_id() -> u32 {
    loop {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed) & pled_harness_image::kitty::MAX_ID;
        if id != 0 {
            return id;
        }
    }
}

#[derive(Debug)]
pub struct ImageCellCache {
    pub settings: ImageSettings,
    entries: Lru<ImageKey, Decoded>,
    /// Keys drawn without cells, in first-asked order.
    wants: Vec<ImageKey>,
    ids: HashMap<ImageKey, u32>,
    by_id: HashMap<u32, ImageKey>,
    ids_reset: bool,
    sizes: HashMap<ImageSrc, u64>,
    /// Sources whose size was asked for (answered or not): asked once.
    size_asked: HashSet<ImageSrc>,
    size_wants: Vec<ImageSrc>,
}

impl Default for ImageCellCache {
    fn default() -> Self {
        Self {
            settings: ImageSettings::default(),
            entries: Lru::new(MAX_ENTRIES, MAX_BYTES),
            wants: Vec::new(),
            ids: HashMap::new(),
            by_id: HashMap::new(),
            ids_reset: false,
            sizes: HashMap::new(),
            size_asked: HashSet::new(),
            size_wants: Vec::new(),
        }
    }
}

impl ImageCellCache {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.entries.bytes()
    }

    /// Drop the decoded cells and the wants. The ids stay: lines cached at
    /// this width still name them.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.wants.clear();
    }

    /// The cells for `key`. A miss records a want for the event loop and
    /// answers [`Lookup::Pending`]; nothing is decoded here.
    pub fn lookup(&mut self, key: &ImageKey) -> Lookup {
        match self.entries.get(key) {
            Some(Ok(image)) => Lookup::Ready(Arc::clone(image)),
            Some(Err(err)) => Lookup::Failed(err.clone()),
            None => {
                self.want(key);
                Lookup::Pending
            }
        }
    }

    /// Ask for a decode of `key` unless it is decoded or already asked for.
    pub fn want(&mut self, key: &ImageKey) {
        if !self.entries.contains(key) && !self.wants.contains(key) && self.wants.len() < MAX_WANTS
        {
            self.wants.push(key.clone());
        }
    }

    /// Keep a finished decode (success or failure).
    pub fn insert(&mut self, key: ImageKey, decoded: DecodeResult) {
        self.wants.retain(|want| *want != key);
        let decoded = decoded.map(Arc::new);
        let weight = decoded.as_ref().map_or(0, |image| image.approx_bytes());
        self.entries.insert(key, decoded, weight);
    }

    /// The decodes the last draw asked for, oldest first.
    pub fn take_wants(&mut self) -> Vec<ImageKey> {
        std::mem::take(&mut self.wants)
    }

    /// The source's size in bytes, once its metadata was read.
    pub fn size_of(&self, src: &ImageSrc) -> Option<u64> {
        self.sizes.get(src).copied()
    }

    /// Ask once for `src`'s size (a chip shows it); answered or not, it is
    /// not asked again.
    pub fn want_size(&mut self, src: &ImageSrc) {
        if self.sizes.contains_key(src)
            || self.size_asked.contains(src)
            || self.size_wants.len() >= MAX_WANTS
        {
            return;
        }
        if self.size_asked.len() >= MAX_SIZES {
            self.size_asked.clear();
            self.sizes.clear();
        }
        self.size_asked.insert(src.clone());
        self.size_wants.push(src.clone());
    }

    /// The sizes the last draw asked for.
    pub fn take_size_wants(&mut self) -> Vec<ImageSrc> {
        std::mem::take(&mut self.size_wants)
    }

    /// A size read came back (`None`: the file is gone, nothing to show).
    pub fn set_size(&mut self, src: &ImageSrc, size: Option<u64>) {
        let Some(size) = size else {
            return;
        };
        if self.sizes.len() >= MAX_SIZES && !self.sizes.contains_key(src) {
            // Start over: a chip whose size is dropped asks again.
            self.sizes.clear();
            self.size_asked.clear();
        }
        self.sizes.insert(src.clone(), size);
    }

    /// The id the placeholder cells of `key` carry; the same key keeps its id.
    pub fn placement_id(&mut self, key: &ImageKey) -> u32 {
        if let Some(id) = self.ids.get(key) {
            return *id;
        }
        if self.ids.len() >= MAX_IDS {
            self.ids.clear();
            self.by_id.clear();
            self.ids_reset = true;
        }
        let id = next_id();
        self.ids.insert(key.clone(), id);
        self.by_id.insert(id, key.clone());
        id
    }

    /// The key an id drawn by this cache names.
    pub fn key_of(&self, id: u32) -> Option<&ImageKey> {
        self.by_id.get(&id)
    }

    /// Whether any placeholder line of this cache may be on screen.
    pub fn has_ids(&self) -> bool {
        !self.by_id.is_empty()
    }

    /// True once after the id map started over.
    pub fn take_ids_reset(&mut self) -> bool {
        std::mem::take(&mut self.ids_reset)
    }
}

/// The decodes running on blocking threads, across every cache.
#[derive(Debug, Default)]
pub struct InlineImageJobs {
    in_flight: HashSet<ImageKey>,
}

impl InlineImageJobs {
    /// Claim `key` for a decode: false when it already runs or the pool is full
    /// (the cache keeps its want and asks again on a later draw).
    pub fn start(&mut self, key: &ImageKey) -> bool {
        if self.in_flight.contains(key) || self.in_flight.len() >= MAX_IN_FLIGHT {
            return false;
        }
        self.in_flight.insert(key.clone());
        true
    }

    /// A decode finished; false when nothing was waiting for it.
    pub fn finish(&mut self, key: &ImageKey) -> bool {
        self.in_flight.remove(key)
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }
}

/// The bytes of an image source: the store by hash, or a file (size-capped).
/// Blocking file IO: only on a blocking thread.
pub fn load(src: &ImageSrc) -> Result<Vec<u8>, String> {
    match src {
        ImageSrc::Stored(hash) => pled_harness_image::store::load(hash).map_err(|e| e.to_string()),
        ImageSrc::File(path) => {
            pled_harness_image::graphic::read_capped(path).map_err(|e| e.to_string())
        }
    }
}

/// Load `key`'s image and decode it to half-block cells. Blocking: file IO and
/// image decoding, so it runs on `spawn_blocking`, never in draw.
pub fn decode(key: &ImageKey) -> DecodeResult {
    let bytes = load(&key.src)?;
    pled_harness_image::render_inline(&bytes, key.cols, key.rows).map_err(|e| e.to_string())
}

/// The size of the file behind `src` from its metadata (nothing is read or
/// decoded); `None` when it is gone. Blocking (a stat): a blocking thread only.
pub fn file_size(src: &ImageSrc) -> Option<u64> {
    let path = match src {
        ImageSrc::Stored(hash) => pled_harness_image::store::global()?.path_of(hash)?,
        ImageSrc::File(path) => path.clone(),
    };
    std::fs::metadata(path).ok().map(|meta| meta.len())
}
