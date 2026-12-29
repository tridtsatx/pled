//! Offline Latin + Cyrillic PDF exporter using bundled IBM Plex Sans TrueType fonts.
//!
//! Renders `<document>`, `<presentation>`, and `<workbook>` ASTs (evaluating workbook formulas
//! for cached display values) with Type0 / CIDFontType2 + Identity-H encoding and `ToUnicode`
//! CMaps so Latin and Cyrillic text render accurately and remain searchable/copy-pasteable.

mod canvas;
mod deck_layout;
mod doc_blocks;
mod doc_layout;
mod font;
mod sheet_layout;

#[cfg(test)]
#[path = "pdf_tests.rs"]
mod pdf_tests;

use crate::ast::Doc;
use crate::error::OfficeError;

/// Render a parsed [`Doc`] (`<document>`, `<presentation>`, or `<workbook>`) to PDF bytes.
pub fn render(doc: &Doc) -> Result<Vec<u8>, OfficeError> {
    match doc {
        Doc::Document {
            children,
            page,
            header,
            footer,
            footnotes,
        } => doc_layout::render(
            children,
            page.as_ref(),
            header.as_ref(),
            footer.as_ref(),
            footnotes.as_deref(),
        ),
        Doc::Presentation { .. } => deck_layout::render(doc),
        Doc::Workbook { .. } => sheet_layout::render(doc),
    }
}
