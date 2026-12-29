//! Lightweight, zero-engine document wire types, limits, and sniffers shared by
//! `pled-harness-docworker`, `pled-doc-worker`, `pled-harness-pdf`, `pled-harness-office`,
//! and `pled-harness-tools`.

pub mod office;
pub mod pdf;

use pled_harness_workspace_hack as _;

pub use office::{
    MAX_FILE_BYTES, OfficeBuildRequest, OfficeBuildResult, OfficeCheckRequest, OfficeCheckResult,
    OfficeError, OfficeRequest, OfficeResult, OutputFormat, ParseDiagnostic, ParseDiagnosticCode,
    ParseErrorCode,
};
pub use pdf::{
    ImagesResult, MarkdownResult, PdfError, PdfLimits, PdfRequest, PdfResponse,
    PreparedImagePayload, RenderResult, RenderedPage, WireError, WorkerMode, format_page_list,
    has_pdf_extension, limits as pdf_limits, looks_like_pdf,
};
