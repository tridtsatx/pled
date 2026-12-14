//! Request and result types of the PDF jobs the document worker runs.
//!
//! The wire envelope (one JSON document each way over the worker's stdio) lives in
//! `pled-harness-docworker`; these are the PDF payloads it carries.

use std::path::PathBuf;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::PdfError;
use crate::limits::{MAX_IMAGE_ID_CHARS, MAX_PAGES_SPEC_CHARS, PdfLimits};

/// Requested operation mode for a PDF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkerMode {
    #[default]
    Markdown,
    Images,
    Render,
}

/// One PDF job.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfRequest {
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
    pub limits: PdfLimits,
}

fn default_true() -> bool {
    true
}

impl PdfRequest {
    /// Shape checks that need no file: bounded selector strings and image-id list. Run in the
    /// parent before anything is spawned, so a hostile selector never reaches the worker.
    pub fn validate(&self) -> Result<(), PdfError> {
        if let Some(pages) = &self.pages
            && pages.chars().count() > MAX_PAGES_SPEC_CHARS
        {
            return Err(PdfError::InvalidPageSpec(format!(
                "`pages` is longer than {MAX_PAGES_SPEC_CHARS} characters"
            )));
        }
        if self.images.len() > self.limits.max_images_per_call {
            return Err(PdfError::TooManyImages {
                requested: self.images.len(),
                limit: self.limits.max_images_per_call,
            });
        }
        if let Some(id) = self
            .images
            .iter()
            .find(|id| id.chars().count() > MAX_IMAGE_ID_CHARS)
        {
            return Err(PdfError::InvalidImageId(
                id.chars().take(MAX_IMAGE_ID_CHARS).collect(),
            ));
        }
        Ok(())
    }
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

    pub fn decode_bytes(&self) -> Result<Vec<u8>, base64::DecodeError> {
        base64::engine::general_purpose::STANDARD.decode(&self.data_base64)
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
    /// The character cap cut the output: `next_page` is where to continue.
    pub truncated_chars: bool,
    /// The first page alone was over the cap and was cut mid-page.
    #[serde(default)]
    pub page_clipped: bool,
    pub next_page: Option<u32>,
    pub markdown: String,
    /// 1-based pages within `shown_pages` that had no usable text layer.
    pub scanned_pages: Vec<u32>,
    /// Automatically rasterized scanned pages (empty if `render_scanned` was false).
    pub rendered_scanned_pages: Vec<RenderedPage>,
    /// Scanned pages within `shown_pages` not auto-rendered because of a cap (the per-call
    /// page cap or the response's image budget).
    pub unrendered_scanned_pages: Vec<u32>,
    /// Number of unique embedded image placeholders listed in `markdown`.
    pub listed_images: usize,
}

/// Result of `WorkerMode::Images`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagesResult {
    pub total_pages: u32,
    pub images: Vec<PreparedImagePayload>,
    /// Requested ids left out because the response's image budget ran out.
    #[serde(default)]
    pub omitted: Vec<String>,
}

/// Result of `WorkerMode::Render`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderResult {
    pub total_pages: u32,
    pub pages: Vec<RenderedPage>,
    pub truncated_pages: bool,
    pub next_page: Option<u32>,
    /// Selected pages left out because the response's image budget ran out.
    #[serde(default)]
    pub omitted_pages: Vec<u32>,
}

/// Successful outcome of a [`PdfRequest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfResponse {
    Markdown(MarkdownResult),
    Images(ImagesResult),
    Render(RenderResult),
}
