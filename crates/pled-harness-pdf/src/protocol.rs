//! JSON wire protocol between parent process and `pled pdf-worker` child process.
//!
//! One request JSON document on stdin (closed at EOF), one response JSON document on stdout.

use std::path::PathBuf;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::error::WireError;
use crate::limits::WorkerLimits;

/// Requested operation mode for a PDF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkerMode {
    #[default]
    Markdown,
    Images,
    Render,
}

/// Test-only fault injection for exercising timeout, OOM, and panic isolation.
/// Only honored by the worker when `PLED_PDF_TEST_HOOK=1` is present in its environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TestFault {
    /// Sleep until killed by the parent timeout.
    Hang,
    /// Allocate and touch `mib` MiB to trigger the OS memory cap.
    Oom { mib: usize },
    /// Panic immediately inside the worker.
    Panic,
    /// Emit more stdout bytes than `max_output_bytes`.
    FloodOutput { bytes: usize },
}

/// Request written by the parent to the worker's stdin.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerRequest {
    pub path: PathBuf,
    pub mode: WorkerMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// Whether the caller's model supports vision (controls automatic rendering of scanned
    /// pages in `markdown` mode).
    #[serde(default = "default_true")]
    pub render_scanned: bool,
    #[serde(default)]
    pub limits: WorkerLimits,
    #[doc(hidden)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<TestFault>,
}

fn default_true() -> bool {
    true
}

/// An image already decoded, downscaled (`<= 1568px`), and re-encoded inside the worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreparedImagePayload {
    /// Label such as `"p3#2"` or `"page 3"`.
    pub label: String,
    pub page: u32,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    /// Standard base64 of the prepared PNG/JPEG bytes.
    pub data_base64: String,
}

impl PreparedImagePayload {
    pub fn from_prepared(
        label: String,
        page: u32,
        prepared: &pled_harness_image::Prepared,
    ) -> Self {
        Self {
            label,
            page,
            mime: prepared.mime.to_string(),
            width: prepared.width,
            height: prepared.height,
            data_base64: base64::engine::general_purpose::STANDARD.encode(&prepared.bytes),
        }
    }

    pub fn decode_bytes(&self) -> Result<Vec<u8>, crate::PdfError> {
        base64::engine::general_purpose::STANDARD
            .decode(&self.data_base64)
            .map_err(|e| crate::PdfError::Protocol(format!("invalid image base64: {e}")))
    }
}

/// Alias used for rasterized pages.
pub type RenderedPage = PreparedImagePayload;

/// Result of `WorkerMode::Markdown`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkdownResult {
    pub total_pages: u32,
    pub shown_pages: Vec<u32>,
    pub truncated_pages: bool,
    pub truncated_bytes: bool,
    pub next_page: Option<u32>,
    pub markdown: String,
    /// 1-based pages within `shown_pages` that had no usable text layer.
    pub scanned_pages: Vec<u32>,
    /// Automatically rasterized scanned pages (empty if `render_scanned` was false).
    pub rendered_scanned_pages: Vec<RenderedPage>,
    /// Scanned pages within `shown_pages` not auto-rendered because of the per-call cap.
    pub unrendered_scanned_pages: Vec<u32>,
    /// Number of unique embedded image placeholders listed in `markdown`.
    pub listed_images: usize,
}

/// Result of `WorkerMode::Images`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagesResult {
    pub total_pages: u32,
    pub images: Vec<PreparedImagePayload>,
}

/// Result of `WorkerMode::Render`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderResult {
    pub total_pages: u32,
    pub pages: Vec<RenderedPage>,
    pub truncated_pages: bool,
    pub next_page: Option<u32>,
}

/// Response written by the worker to stdout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WorkerResponse {
    Markdown(MarkdownResult),
    Images(ImagesResult),
    Render(RenderResult),
    Error { error: WireError },
}
