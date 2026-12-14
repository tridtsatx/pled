//! Hard caps for PDF reading and worker process isolation.
//!
//! Every value that enters the model context or crosses the worker boundary has an
//! explicit ceiling here so untrusted PDFs cannot OOM, hang, or flood the context.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Largest PDF file read from disk (64 MiB).
pub const MAX_INPUT_BYTES: u64 = 64 * 1024 * 1024;

/// Largest stdout payload accepted from the worker process (32 MiB).
pub const MAX_WORKER_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

/// Largest stderr snippet retained from a crashed worker (8 KiB).
pub const MAX_WORKER_STDERR_BYTES: usize = 8 * 1024;

/// Cap on markdown text returned by a single `read` call (200 KiB).
pub const MAX_MARKDOWN_BYTES: usize = 200 * 1024;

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

/// Target longest side (in pixels) when rasterizing PDF pages.
pub const MAX_RENDER_LONG_SIDE: u32 = pled_harness_image::prepare::MAX_LONG_SIDE;

/// Maximum pixel count of a single decoded embedded image (decompression-bomb guard).
pub const MAX_EMBEDDED_IMAGE_PIXELS: u64 = pled_harness_image::prepare::MAX_INPUT_PIXELS;

/// Maximum caption length included in an image placeholder (in chars).
pub const MAX_CAPTION_CHARS: usize = 120;

/// Default wall-clock deadline for one worker invocation.
pub const DEFAULT_WORKER_TIMEOUT_SECS: u64 = 30;

/// Default memory cap for the worker process (1.5 GiB).
///
/// On Unix (`RLIMIT_AS`) this caps virtual address space, which includes the binary,
/// shared libraries, thread stacks (`RAYON_NUM_THREADS=1`), and allocator arenas.
/// On Windows (`JOB_OBJECT_LIMIT_JOB_MEMORY`) this caps committed memory of the job.
pub const DEFAULT_WORKER_MEMORY_BYTES: u64 = 1536 * 1024 * 1024;

/// Configurable per-invocation caps passed to the worker runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerLimits {
    pub timeout_secs: u64,
    pub memory_bytes: u64,
    pub max_input_bytes: u64,
    pub max_output_bytes: usize,
    pub max_markdown_bytes: usize,
    pub default_markdown_pages: usize,
    pub max_markdown_pages: usize,
    pub max_render_pages: usize,
    pub max_auto_render_scanned_pages: usize,
    pub max_images_per_call: usize,
}

impl Default for WorkerLimits {
    fn default() -> Self {
        Self {
            timeout_secs: DEFAULT_WORKER_TIMEOUT_SECS,
            memory_bytes: DEFAULT_WORKER_MEMORY_BYTES,
            max_input_bytes: MAX_INPUT_BYTES,
            max_output_bytes: MAX_WORKER_OUTPUT_BYTES,
            max_markdown_bytes: MAX_MARKDOWN_BYTES,
            default_markdown_pages: DEFAULT_MARKDOWN_PAGES,
            max_markdown_pages: MAX_MARKDOWN_PAGES,
            max_render_pages: MAX_RENDER_PAGES,
            max_auto_render_scanned_pages: MAX_AUTO_RENDER_SCANNED_PAGES,
            max_images_per_call: MAX_IMAGES_PER_CALL,
        }
    }
}

impl WorkerLimits {
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.max(1))
    }
}
