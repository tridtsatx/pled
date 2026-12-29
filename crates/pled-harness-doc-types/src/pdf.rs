//! Shared PDF wire types, limits, errors, and lightweight sniffers.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::{Deserialize, Serialize};

pub mod limits {
    use serde::{Deserialize, Serialize};

    /// Largest PDF file read from disk (64 MiB).
    pub const MAX_INPUT_BYTES: u64 = 64 * 1024 * 1024;
    /// Ceiling on markdown text (in chars) returned by a single `read` call.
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
    pub const MAX_IMAGES_PER_CALL: usize = 8;
    /// Largest prepared image a worker may return (`pled-harness-image`'s own cap, 5 MiB).
    pub const MAX_PREPARED_IMAGE_BYTES: usize = 5 * 1024 * 1024;
    /// Total base64 bytes of images one worker response may carry (24 MiB).
    pub const MAX_IMAGE_PAYLOAD_BYTES: usize = 24 * 1024 * 1024;
    /// Target longest side (in pixels) when rasterizing PDF pages.
    pub const MAX_RENDER_LONG_SIDE: u32 = 1568;
    /// Maximum pixel count of a single decoded embedded image (decompression-bomb guard).
    pub const MAX_EMBEDDED_IMAGE_PIXELS: u64 = 80_000_000;
    /// Maximum caption length included in an image placeholder (in chars).
    pub const MAX_CAPTION_CHARS: usize = 120;
    /// Longest `pages` selector accepted (chars).
    pub const MAX_PAGES_SPEC_CHARS: usize = 256;
    /// Longest image id accepted (chars); real ids look like `p3#2`.
    pub const MAX_IMAGE_ID_CHARS: usize = 32;

    /// Per-request content caps, passed to the worker with each [`super::PdfRequest`].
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
}

pub use limits::PdfLimits;

/// Lossless wire representation of the errors the document worker's PDF jobs return.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WireError {
    InputTooLarge { size: u64, limit: u64 },
    InvalidPdf { message: String },
    InvalidPageSpec { message: String },
    InvalidImageId { id: String },
    TooManyImages { requested: usize, limit: usize },
    ImageNotFound { id: String, hint: String },
    Extract { message: String },
    Render { message: String },
    Io { message: String },
}

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("pdf io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("pdf file is {size} bytes, over the {limit} byte limit")]
    InputTooLarge { size: u64, limit: u64 },
    #[error("invalid pdf: {0}")]
    InvalidPdf(String),
    #[error("invalid page specification: {0}")]
    InvalidPageSpec(String),
    #[error("invalid image id {0:?}: expected format like \"p3#2\"")]
    InvalidImageId(String),
    #[error("requested {requested} images, over the per-call limit of {limit}")]
    TooManyImages { requested: usize, limit: usize },
    #[error("image {id} not found{hint}")]
    ImageNotFound { id: String, hint: String },
    #[error("pdf extraction failed: {0}")]
    Extract(String),
    #[error("pdf rendering failed: {0}")]
    Render(String),
}

impl PdfError {
    /// Whether this error represents bad caller arguments (maps to `ToolError::InvalidInput`).
    pub fn is_invalid_input(&self) -> bool {
        matches!(
            self,
            Self::InvalidPageSpec(_)
                | Self::InvalidImageId(_)
                | Self::TooManyImages { .. }
                | Self::ImageNotFound { .. }
        )
    }

    pub fn to_wire(&self) -> WireError {
        match self {
            Self::InputTooLarge { size, limit } => WireError::InputTooLarge {
                size: *size,
                limit: *limit,
            },
            Self::InvalidPdf(message) => WireError::InvalidPdf {
                message: message.clone(),
            },
            Self::InvalidPageSpec(message) => WireError::InvalidPageSpec {
                message: message.clone(),
            },
            Self::InvalidImageId(id) => WireError::InvalidImageId { id: id.clone() },
            Self::TooManyImages { requested, limit } => WireError::TooManyImages {
                requested: *requested,
                limit: *limit,
            },
            Self::ImageNotFound { id, hint } => WireError::ImageNotFound {
                id: id.clone(),
                hint: hint.clone(),
            },
            Self::Extract(message) => WireError::Extract {
                message: message.clone(),
            },
            Self::Render(message) => WireError::Render {
                message: message.clone(),
            },
            Self::Io(err) => WireError::Io {
                message: err.to_string(),
            },
        }
    }

    pub fn from_wire(wire: WireError) -> Self {
        match wire {
            WireError::InputTooLarge { size, limit } => Self::InputTooLarge { size, limit },
            WireError::InvalidPdf { message } => Self::InvalidPdf(message),
            WireError::InvalidPageSpec { message } => Self::InvalidPageSpec(message),
            WireError::InvalidImageId { id } => Self::InvalidImageId(id),
            WireError::TooManyImages { requested, limit } => {
                Self::TooManyImages { requested, limit }
            }
            WireError::ImageNotFound { id, hint } => Self::ImageNotFound { id, hint },
            WireError::Extract { message } => Self::Extract(message),
            WireError::Render { message } => Self::Render(message),
            WireError::Io { message } => Self::Io(std::io::Error::other(message)),
        }
    }
}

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
    /// Shape checks that need no file: bounded selector strings and image-id list.
    pub fn validate(&self) -> Result<(), PdfError> {
        if let Some(pages) = &self.pages
            && pages.chars().count() > limits::MAX_PAGES_SPEC_CHARS
        {
            return Err(PdfError::InvalidPageSpec(format!(
                "`pages` is longer than {} characters",
                limits::MAX_PAGES_SPEC_CHARS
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
            .find(|id| id.chars().count() > limits::MAX_IMAGE_ID_CHARS)
        {
            return Err(PdfError::InvalidImageId(
                id.chars().take(limits::MAX_IMAGE_ID_CHARS).collect(),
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
    pub fn from_raw(
        label: String,
        page: u32,
        mime: &str,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Self {
        Self {
            label,
            page,
            mime: mime.to_string(),
            width,
            height,
            data_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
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
    pub truncated_chars: bool,
    #[serde(default)]
    pub page_clipped: bool,
    pub next_page: Option<u32>,
    pub markdown: String,
    pub scanned_pages: Vec<u32>,
    pub rendered_scanned_pages: Vec<RenderedPage>,
    pub unrendered_scanned_pages: Vec<u32>,
    pub listed_images: usize,
}

/// Result of `WorkerMode::Images`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagesResult {
    pub total_pages: u32,
    pub images: Vec<PreparedImagePayload>,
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

/// Whether `bytes` begin with a PDF header (`%PDF-`, tolerating leading ASCII whitespace
/// or a UTF-8 BOM).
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

/// Format a sorted non-empty slice of 1-based pages compactly, e.g. `"1-5,8"`.
pub fn format_page_list(pages: &[u32]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < pages.len() {
        if !out.is_empty() {
            out.push(',');
        }
        let start = pages[i];
        let mut end = start;
        while i + 1 < pages.len() && pages[i + 1] == end.saturating_add(1) {
            i += 1;
            end = pages[i];
        }
        if start == end {
            out.push_str(&start.to_string());
        } else {
            out.push_str(&format!("{start}-{end}"));
        }
        i += 1;
    }
    out
}
