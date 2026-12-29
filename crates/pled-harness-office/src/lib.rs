//! Office document support for Pled Harness:
//!
//! - [`read`]: `.docx` / `.pptx` / `.xlsx` / `.xls` / `.ods` / `.csv` → compact Markdown
//!   under bounded ZIP/XML/row/cell safety limits.
//! - [`dsl`]: compact XML DSL (`<document>`, `<presentation>`, `<workbook>`) → canonical [`ast::Doc`]
//!   with warning/error diagnostics.
//! - [`docx`], [`pptx`], [`xlsx`], [`pdf`]: pure-Rust OOXML and offline PDF writers (with
//!   [`deck`] slide layout planner, [`chart`] plotters rasterizer, and [`xlsx::formula`] cached
//!   formula evaluator). Browser-rasterized `<diagram>` / `<formula>` / JSON `<chart type="…">`
//!   nodes return explicit errors rather than partial files.
//!
//! Provenance: ported from the plexify converter and docs-engine parser.

// Links the cargo-hakari feature-unification crate (.config/hakari.toml); nothing is imported.
use pled_harness_workspace_hack as _;

pub mod ast;
mod ast_captions;
pub mod chart;
pub mod deck;
pub mod docx;
pub mod dsl;
pub mod error;
pub mod frames;
pub mod ooxml;
pub mod pdf;
pub mod pptx;
pub mod read;
mod rels;
pub mod theme;
pub mod xlsx;

pub use dsl::{ParseOutput, parse_dsl};
pub use error::{OfficeError, OutputFormat, ParseDiagnostic, ParseDiagnosticCode, ParseErrorCode};
pub use ooxml::MAX_FILE_BYTES;
pub use read::read_to_markdown;
pub use xlsx::formula::{EvaluatedWorkbook, FormulaError, FormulaValue, evaluate_workbook};

/// Build an Office or PDF file (`.docx`, `.pptx`, `.xlsx`, or `.pdf`) from a parsed [`ast::Doc`].
pub fn build_doc(doc: &ast::Doc, format: OutputFormat) -> Result<Vec<u8>, OfficeError> {
    match format {
        OutputFormat::Docx => docx::render(doc),
        OutputFormat::Pptx => pptx::render(doc),
        OutputFormat::Xlsx => xlsx::render(doc),
        OutputFormat::Pdf => pdf::render(doc),
    }
}

/// Parse an XML DSL source string and build an Office file in one step.
///
/// Returns the generated file bytes together with any non-fatal parser diagnostics.
/// Source content the output would drop (blocking diagnostics) is an error, never a
/// silently partial file.
pub fn build_dsl(
    source: &str,
    format: OutputFormat,
) -> Result<(Vec<u8>, Vec<ParseDiagnostic>), OfficeError> {
    let parsed = parse_dsl(source)?;
    parsed.ensure_nothing_dropped()?;
    let bytes = build_doc(&parsed.doc, format)?;
    Ok((bytes, parsed.diagnostics))
}
