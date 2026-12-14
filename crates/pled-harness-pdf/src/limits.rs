//! Hard caps for PDF reading.
//!
//! Every value that enters the model context or crosses the worker boundary has an
//! explicit ceiling here so untrusted PDFs cannot OOM, hang, or flood the context.
//! Process-level caps (timeout, memory, output size) live in `pled-harness-docworker`.

use serde::{Deserialize, Serialize};

/// Largest PDF file read from disk (64 MiB).
pub const MAX_INPUT_BYTES: u64 = 64 * 1024 * 1024;

/// Ceiling on markdown text (in chars) returned by a single `read` call. The tool lowers it
/// to the room its own output cap leaves; this is only the ceiling for a very large cap.
pub const MAX_MARKDOWN_CHARS: usize = 200 * 1024;

/// Default number of pages returned when `pages` is omitted in `markdown` mode.
pub const DEFAULT_MARKDOWN_PAGES: usize = 20;

/// Maximum pages processed in a single `markdown` call even when explicitly requested.
pub const MAX_MARKDOWN_PAGES: usize = 50;

/// Maximum pages rasterized in a single `render` call.
pub const MAX_RENDER_PAGES: usize = 6;

/// Maximum scanned pages auto-rendered during a `markdown` call.
pub const MAX_AUTO_RENDER_SCANNED_PAGES: usize = 4;

/// Maximum embedded images returned in a single `images` call (matches `pled-harness-image`).
pub const MAX_IMAGES_PER_CALL: usize = pled_harness_image::prepare::MAX_IMAGES;

/// Largest prepared image a worker may return (`pled-harness-image`'s own cap, 5 MiB).
pub const MAX_PREPARED_IMAGE_BYTES: usize = pled_harness_image::prepare::MAX_PREPARED_BYTES;

/// Total base64 bytes of images one worker response may carry (24 MiB). A legitimate
/// 8 x 5 MiB set would overrun the worker's 32 MiB output cap, so images are admitted
/// against this running budget and the rest are reported as omitted.
pub const MAX_IMAGE_PAYLOAD_BYTES: usize = 24 * 1024 * 1024;

/// Target longest side (in pixels) when rasterizing PDF pages.
pub const MAX_RENDER_LONG_SIDE: u32 = pled_harness_image::prepare::MAX_LONG_SIDE;

/// Maximum pixel count of a single decoded embedded image (decompression-bomb guard).
pub const MAX_EMBEDDED_IMAGE_PIXELS: u64 = pled_harness_image::prepare::MAX_INPUT_PIXELS;

/// Maximum caption length included in an image placeholder (in chars).
pub const MAX_CAPTION_CHARS: usize = 120;

/// Longest `pages` selector accepted (chars); `"1-5,8,10-"` style specs are short.
pub const MAX_PAGES_SPEC_CHARS: usize = 256;

/// Longest image id accepted (chars); real ids look like `p3#2`.
pub const MAX_IMAGE_ID_CHARS: usize = 32;

/// Per-request content caps, passed to the worker with each [`crate::PdfRequest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PdfLimits {
    pub max_input_bytes: u64,
    pub max_markdown_chars: usize,
    pub default_markdown_pages: usize,
    pub max_markdown_pages: usize,
    pub max_render_pages: usize,
    pub max_auto_render_scanned_pages: usize,
    pub max_images_per_call: usize,
    /// Running base64 budget for every image the response carries.
    pub max_image_payload_bytes: usize,
}

impl Default for PdfLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: MAX_INPUT_BYTES,
            max_markdown_chars: MAX_MARKDOWN_CHARS,
            default_markdown_pages: DEFAULT_MARKDOWN_PAGES,
            max_markdown_pages: MAX_MARKDOWN_PAGES,
            max_render_pages: MAX_RENDER_PAGES,
            max_auto_render_scanned_pages: MAX_AUTO_RENDER_SCANNED_PAGES,
            max_images_per_call: MAX_IMAGES_PER_CALL,
            max_image_payload_bytes: MAX_IMAGE_PAYLOAD_BYTES,
        }
    }
}
