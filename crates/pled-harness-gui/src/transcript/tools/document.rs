//! `read` of a PDF or Office file as a transcript row: which paths are documents (they get the
//! `Open` action) and the short mode/pages note of the header.

use serde_json::Value;

/// Thumbnails shown in one expanded row; the rest of the call's images are counted as `+N more`.
pub(crate) const MAX_RESULT_IMAGES: usize = 8;

/// Extensions `read` turns into text (and pictures) that the system has a viewer for.
const DOCUMENT_EXTENSIONS: [&str; 6] = ["pdf", "docx", "pptx", "xlsx", "xls", "ods"];

fn extension(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?;
    let (_, ext) = name.rsplit_once('.')?;
    Some(ext.to_ascii_lowercase())
}

/// A PDF or Office file by its extension.
pub(crate) fn is_document_path(path: &str) -> bool {
    extension(path).is_some_and(|ext| DOCUMENT_EXTENSIONS.contains(&ext.as_str()))
}

/// What a PDF read asked for, as `render p1`: the mode when it is not the default text one and
/// the page selection. `None` for other files and for a plain whole-document read.
pub(crate) fn read_note(path: &str, arguments: &Value) -> Option<String> {
    if extension(path).as_deref() != Some("pdf") {
        return None;
    }
    let text = |key: &str| {
        arguments
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let mode = text("mode").filter(|mode| *mode != "markdown");
    let pages = text("pages").map(|pages| format!("p{pages}"));
    let note = [mode.map(str::to_owned), pages]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    (!note.is_empty()).then_some(note)
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod document_tests;
