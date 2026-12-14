//! Sandboxed pure-Rust PDF reading for Pled Harness:
//!
//! - [`extract`]: PDF → compact markdown with headings, lists, tables, page markers,
//!   image placeholders (`[image p3#2 640×480, caption: …]`), cross-page image
//!   deduplication, and scanned-page detection with optional raster fallback.
//! - [`images`]: embedded Image XObject enumeration, content hashing, and pixel
//!   extraction + preparation through `pled-harness-image`.
//! - [`render`]: pure-Rust page rasterization via `hayro`, bounded to `MAX_LONG_SIDE`.
//! - [`worker`]: isolated child-process execution (`pled pdf-worker`) with wall-clock
//!   timeout, OS memory cap (`RLIMIT_AS` on Unix, Job Object on Windows), and input/output
//!   size caps so a hostile PDF cannot OOM, hang, or crash the daemon.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub mod error;
pub mod extract;
pub mod images;
pub mod limits;
mod markdown;
pub mod pages;
pub mod protocol;
pub mod render;
pub mod worker;

#[cfg(unix)]
mod worker_unix;
#[cfg(windows)]
mod worker_windows;

#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod test_worker;

pub use error::PdfError;
pub use limits::WorkerLimits;
pub use protocol::{
    ImagesResult, MarkdownResult, PreparedImagePayload, RenderResult, RenderedPage, TestFault,
    WorkerMode, WorkerRequest, WorkerResponse,
};

/// Subcommand name invoked when re-executing the `pled` binary as a PDF worker.
pub const WORKER_SUBCOMMAND: &str = "pdf-worker";

static PDF_WORKER: OnceLock<PathBuf> = OnceLock::new();

/// Register the executable that implements `pled pdf-worker`. The first call wins.
/// When unset, [`pdf_worker_exe`] falls back to `std::env::current_exe()`.
pub fn set_pdf_worker(exe: PathBuf) {
    let _ = PDF_WORKER.set(exe);
}

/// Resolve the worker executable path.
pub fn pdf_worker_exe() -> Result<PathBuf, PdfError> {
    if let Some(exe) = PDF_WORKER.get() {
        return Ok(exe.clone());
    }
    std::env::current_exe().map_err(PdfError::Io)
}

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
