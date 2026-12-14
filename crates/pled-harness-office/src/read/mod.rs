//! Office document readers: DOCX, PPTX, XLSX, XLS, ODS, CSV → compact Markdown.
//!
//! Ported from plexify `apps/converter/src/{parse_docx.rs,parse_pptx.rs,table.rs}`.

pub mod docx;
pub mod pptx;
pub mod table;

use crate::error::OfficeError;

/// Convert raw Office or spreadsheet bytes to compact Markdown based on file extension.
///
/// Supported extensions (case-insensitive, with or without leading `.`):
/// `docx`, `pptx`, `xlsx`, `xlsm`, `xls`, `ods`, `csv`.
pub fn read_to_markdown(bytes: &[u8], ext: &str) -> Result<String, OfficeError> {
    let norm = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match norm.as_str() {
        "docx" => docx::to_markdown(bytes),
        "pptx" => pptx::to_markdown(bytes),
        "xlsx" | "xlsm" | "xls" | "ods" | "csv" => {
            table::to_markdown(bytes, &norm, &table::TableOptions::default())
        }
        other => Err(OfficeError::UnsupportedFormat(format!(
            "unsupported office read format '.{other}'"
        ))),
    }
}
