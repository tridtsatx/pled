//! `read` on an Office document (`.docx`, `.pptx`, `.xlsx`, `.xls`, `.ods`):
//! converts the file into compact Markdown on the blocking pool under
//! `pled-harness-office`'s size/ZIP/XML/cell budgets, then pages and caps it
//! with `read`'s plain-numbered `Listing` (no edit anchors, no ledger entry).

use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

use super::helpers::preview_body;
use super::read::InputMode;
use super::read::{DEFAULT_LINE_LIMIT, Listing, ReadInput, continuation};
use crate::{ToolError, ToolOutput};

#[cfg(test)]
#[path = "read_office_tests.rs"]
mod read_office_tests;

/// Whether `path` has an Office document extension routed to `pled-harness-office`.
pub(super) fn is_office_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "docx" | "pptx" | "xlsx" | "xls" | "ods"
    )
}

pub(super) async fn read_office(
    full_path: &Path,
    shown_path: &str,
    args: &ReadInput,
) -> Result<ToolOutput, ToolError> {
    if args.mode.unwrap_or_default() != InputMode::Auto
        || args.symbol.is_some()
        || !args.expand.is_empty()
        || args.pages.is_some()
        || !args.images.is_empty()
    {
        return Err(ToolError::invalid(
            "`mode`, `symbol`, `expand`, `pages` and `images` are not supported for Office \
             documents; use offset/limit",
        ));
    }

    let ext = full_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let path_owned = full_path.to_path_buf();
    let shown_owned = shown_path.to_string();

    let markdown = tokio::task::spawn_blocking(move || -> Result<String, ToolError> {
        let meta = std::fs::metadata(&path_owned)?;
        if !meta.is_file() {
            return Err(ToolError::failed(format!(
                "cannot read {shown_owned}: not a regular file"
            )));
        }
        let cap = pled_harness_office::MAX_FILE_BYTES as u64;
        if meta.len() > cap {
            return Err(ToolError::failed(format!(
                "cannot read office document {shown_owned}: file exceeds the {cap} byte limit"
            )));
        }
        let file = std::fs::File::open(&path_owned)?;
        let mut bytes = Vec::with_capacity(meta.len().min(cap) as usize);
        file.take(cap + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > cap {
            return Err(ToolError::failed(format!(
                "cannot read office document {shown_owned}: file grew past the {cap} byte limit"
            )));
        }
        pled_harness_office::read_to_markdown(&bytes, &ext).map_err(|err| {
            ToolError::failed(format!("cannot read office document {shown_owned}: {err}"))
        })
    })
    .await
    .map_err(|e| ToolError::failed(format!("office read task failed: {e}")))??;

    let offset = args.offset.unwrap_or(1);
    let limit = args.limit.unwrap_or(DEFAULT_LINE_LIMIT);
    let mut listing = Listing::new(false);
    let mut shown = 0usize;
    for line in markdown.lines().skip(offset - 1).take(limit) {
        if !listing.fits(line) && shown > 0 {
            break;
        }
        listing.push(offset - 1 + shown, line)?;
        shown += 1;
    }
    if let Some(note) = continuation(markdown.lines().count(), offset, shown) {
        let _ = write!(listing.text, "\n— {note}");
    }
    let preview = preview_body(&listing.text);
    Ok(ToolOutput::text(listing.text)
        .with_title(format!("Read {shown_path}"))
        .with_preview(preview))
}
