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

pub use pled_harness_doc_types::pdf::{has_pdf_extension, looks_like_pdf};

// Compile-time guard keeping `pled-harness-doc-types` PDF caps aligned with `pled-harness-image`.
const _: () = {
    assert!(limits::MAX_IMAGES_PER_CALL == pled_harness_image::prepare::MAX_IMAGES);
    assert!(limits::MAX_PREPARED_IMAGE_BYTES == pled_harness_image::prepare::MAX_PREPARED_BYTES);
    assert!(limits::MAX_RENDER_LONG_SIDE == pled_harness_image::prepare::MAX_LONG_SIDE);
    assert!(limits::MAX_EMBEDDED_IMAGE_PIXELS == pled_harness_image::prepare::MAX_INPUT_PIXELS);
};
