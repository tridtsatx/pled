//! Sandboxed pure-Rust PDF reading for Pled Harness:
//!
//! - [`extract`]: PDF → compact markdown with headings, lists, tables, page markers,
//!   image placeholders (`[image p3#2 640×480, caption: …]`), cross-page image
//!   deduplication, and scanned-page detection with optional raster fallback.
//! - [`images`]: embedded Image XObject enumeration, content hashing, and pixel
//!   extraction + preparation through `pled-harness-image`.
//! - [`render`]: pure-Rust page rasterization via `hayro`, bounded to `MAX_LONG_SIDE`.
//!
//! Parsing untrusted PDFs must never run in the daemon: `pled-harness-docworker` runs
//! [`extract::process_request_in_process`] inside its sandboxed child process.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::path::Path;

mod budget;
pub mod error;
pub mod extract;
pub mod images;
pub mod limits;
mod markdown;
pub mod pages;
pub mod protocol;
pub mod render;

#[cfg(test)]
mod test_fixtures;

pub use budget::ImageBudget;
pub use error::{PdfError, WireError};
pub use limits::PdfLimits;
pub use protocol::{
    ImagesResult, MarkdownResult, PdfRequest, PdfResponse, PreparedImagePayload, RenderResult,
    RenderedPage, WorkerMode,
};

/// Whether `bytes` begin with a PDF header (`%PDF-`, tolerating leading ASCII whitespace
/// or a UTF-8 BOM). Never scans inside arbitrary source code that merely quotes `"%PDF-"`.
pub fn looks_like_pdf(bytes: &[u8]) -> bool {
    let trimmed = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    trimmed.trim_ascii_start().starts_with(b"%PDF-")
}

/// Whether `path` has a `.pdf` extension (case-insensitive).
pub fn has_pdf_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}
