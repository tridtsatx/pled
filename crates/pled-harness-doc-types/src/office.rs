//! Shared Office wire types, diagnostics, limits, and errors.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Largest Office or DSL XML file read or built (20 MiB).
pub const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;

/// Cap on Office markdown (in chars) one worker run returns (4 Mi chars).
pub const MAX_OFFICE_MARKDOWN_CHARS: usize = 4 * 1024 * 1024;

/// Machine-readable category of a DSL parse failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParseErrorCode {
    /// Input is not well-formed XML.
    XmlSyntax,
    /// Well-formed XML that violates the DSL grammar or value constraints.
    Grammar,
    /// Whole-artifact budget exceeded (slides, nodes, images, sheets, cells, text, styles).
    Limit,
}

impl fmt::Display for ParseErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::XmlSyntax => f.write_str("xml_syntax"),
            Self::Grammar => f.write_str("grammar"),
            Self::Limit => f.write_str("limit"),
        }
    }
}

/// Category of a non-fatal diagnostic emitted during a successful DSL parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParseDiagnosticCode {
    /// Something the author wrote will not be rendered.
    ContentDropped,
    /// Authoring slip repaired while preserving content.
    Mended,
    /// Attribute or formatting hint with no effect; no content lost.
    Ignored,
}

impl fmt::Display for ParseDiagnosticCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContentDropped => f.write_str("content_dropped"),
            Self::Mended => f.write_str("mended"),
            Self::Ignored => f.write_str("ignored"),
        }
    }
}

/// One diagnostic emitted during a successful DSL parse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseDiagnostic {
    pub code: ParseDiagnosticCode,
    pub message: String,
    /// True when `code == ParseDiagnosticCode::ContentDropped`.
    pub blocking: bool,
}

/// Target output format for `build`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    Docx,
    Pptx,
    Xlsx,
    Pdf,
}

impl OutputFormat {
    /// Resolve output format from a file extension (case-insensitive, with or without leading `.`).
    pub fn from_extension(ext: &str) -> Result<Self, OfficeError> {
        let norm = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        match norm.as_str() {
            "docx" => Ok(Self::Docx),
            "pptx" => Ok(Self::Pptx),
            "xlsx" => Ok(Self::Xlsx),
            "pdf" => Ok(Self::Pdf),
            other => Err(OfficeError::UnsupportedFormat(format!(
                "unsupported output format '.{other}' (expected .docx, .pptx, .xlsx, or .pdf)"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Pptx => "pptx",
            Self::Xlsx => "xlsx",
            Self::Pdf => "pdf",
        }
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Errors produced by `pled-harness-office`.
#[derive(Debug, thiserror::Error)]
pub enum OfficeError {
    #[error("input exceeds safety limit: {0}")]
    Limit(String),

    #[error("malformed office package or spreadsheet: {0}")]
    Malformed(String),

    #[error("invalid text encoding: {0}")]
    Encoding(String),

    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),

    #[error("cannot export <{root}> as .{format}; expected .{expected}")]
    IncompatibleFormat {
        root: &'static str,
        format: &'static str,
        expected: &'static str,
    },

    #[error("DSL parse error ({code}): {message}")]
    Parse {
        code: ParseErrorCode,
        message: String,
    },

    #[error("unsupported node in stage 1 export: {0}")]
    UnsupportedNode(String),

    #[error("invalid workbook or document data: {0}")]
    Validation(String),

    #[error("render failed: {0}")]
    Render(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl OfficeError {
    pub fn parse(code: ParseErrorCode, message: impl Into<String>) -> Self {
        Self::Parse {
            code,
            message: message.into(),
        }
    }
}

/// One Office read-to-markdown job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeRequest {
    pub path: PathBuf,
    /// Extension without the dot, any case (`docx`, `pptx`, `xlsx`, `xls`, `ods`).
    pub ext: String,
    pub max_input_bytes: u64,
    pub max_markdown_chars: usize,
}

impl OfficeRequest {
    pub fn new(path: PathBuf, ext: impl Into<String>) -> Self {
        Self {
            path,
            ext: ext.into(),
            max_input_bytes: MAX_FILE_BYTES as u64,
            max_markdown_chars: MAX_OFFICE_MARKDOWN_CHARS,
        }
    }
}

/// Markdown of one Office document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeResult {
    pub markdown: String,
    /// The text was cut at `max_markdown_chars`.
    pub truncated: bool,
}

/// Build an Office or PDF document from an XML DSL file inside `pled-doc-worker`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeBuildRequest {
    pub input: PathBuf,
    pub format: OutputFormat,
    pub max_input_bytes: u64,
}

impl OfficeBuildRequest {
    pub fn new(input: PathBuf, format: OutputFormat) -> Self {
        Self {
            input,
            format,
            max_input_bytes: MAX_FILE_BYTES as u64,
        }
    }
}

/// Built document bytes (standard base64) and parser diagnostics.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeBuildResult {
    pub bytes_base64: String,
    pub diagnostics: Vec<ParseDiagnostic>,
}

/// Parse and validate an XML DSL file inside `pled-doc-worker`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeCheckRequest {
    pub input: PathBuf,
    pub max_input_bytes: u64,
}

impl OfficeCheckRequest {
    pub fn new(input: PathBuf) -> Self {
        Self {
            input,
            max_input_bytes: MAX_FILE_BYTES as u64,
        }
    }
}

/// Validation summary of an XML DSL file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeCheckResult {
    pub root_name: String,
    pub diagnostics: Vec<ParseDiagnostic>,
}
