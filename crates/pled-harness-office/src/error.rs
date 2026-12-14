//! Error and diagnostic types for `pled-harness-office`.

use std::fmt;

/// Machine-readable category of a DSL parse failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseDiagnosticCode {
    /// Something the author wrote will not be rendered (dropped furniture or layout-ignored block).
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseDiagnostic {
    pub code: ParseDiagnosticCode,
    pub message: String,
    /// True when `code == ParseDiagnosticCode::ContentDropped`.
    pub blocking: bool,
}

/// Target output format for `build`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Docx,
    Pptx,
    Xlsx,
}

impl OutputFormat {
    /// Resolve output format from a file extension (case-insensitive, with or without leading `.`).
    pub fn from_extension(ext: &str) -> Result<Self, OfficeError> {
        let norm = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        match norm.as_str() {
            "docx" => Ok(Self::Docx),
            "pptx" => Ok(Self::Pptx),
            "xlsx" => Ok(Self::Xlsx),
            "pdf" => Err(OfficeError::UnsupportedFormat(
                "PDF export is not supported in stage 1 (supported outputs: .docx, .pptx, .xlsx)"
                    .into(),
            )),
            other => Err(OfficeError::UnsupportedFormat(format!(
                "unsupported output format '.{other}' (expected .docx, .pptx, or .xlsx)"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Pptx => "pptx",
            Self::Xlsx => "xlsx",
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
