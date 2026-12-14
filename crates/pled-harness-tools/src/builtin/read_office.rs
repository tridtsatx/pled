//! `read` on an Office document (`.docx`, `.pptx`, `.xlsx`, `.xls`, `.ods`):
//! converts the file into compact Markdown in the sandboxed `pled doc-worker` child (the
//! parsers size buffers from file-controlled numbers, so never in the daemon), then pages
//! and caps it with `read`'s plain-numbered `Listing` (no edit anchors, no ledger entry).

use std::fmt::Write as _;
use std::path::Path;

use pled_harness_docworker::{OfficeRequest, WorkerLimits, run_office};

use super::helpers::preview_body;
use super::read::InputMode;
use super::read::{DEFAULT_LINE_LIMIT, Listing, ReadInput, continuation};
use crate::registry::MAX_TOOL_OUTPUT_BYTES;
use crate::{ToolCtx, ToolError, ToolOutput};

#[cfg(test)]
#[path = "read_office_tests.rs"]
mod read_office_tests;

/// Room kept for the footers (`— N more lines; read with offset=…`, the cut note).
const FOOTER_RESERVE_CHARS: usize = 300;
/// A listing budget never shrinks below this, however small the cap.
const MIN_BUDGET_CHARS: usize = 256;
/// Shortest wrapped row.
const MIN_WRAP_CHARS: usize = 64;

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

/// The characters one listing may hold so that the finished result stays inside the output
/// cap: the turn loop would otherwise cut its middle while the footer named the next
/// `offset` as if every row before it had been delivered.
pub(super) fn listing_budget(output_cap_chars: usize) -> usize {
    output_cap_chars
        .min(MAX_TOOL_OUTPUT_BYTES)
        .saturating_sub(FOOTER_RESERVE_CHARS)
        .max(MIN_BUDGET_CHARS)
}

/// The longest row (in chars) of a listing with `budget` chars: half of it, so at least two
/// rows share a page, and a quarter of the byte cap per row so a row of multi-byte text
/// still passes `Listing`'s per-line cap.
pub(super) fn wrap_width(budget: usize) -> usize {
    (budget / 2).clamp(MIN_WRAP_CHARS, MAX_TOOL_OUTPUT_BYTES / 4)
}

/// `text` as rows of at most `width` chars: a spreadsheet row with a huge cell is read in
/// pieces through `offset`, never refused with "use grep".
pub(super) fn wrapped_lines(text: &str, width: usize) -> impl Iterator<Item = &str> {
    text.lines().flat_map(move |line| {
        let mut rest = line;
        let mut first = true;
        std::iter::from_fn(move || {
            if rest.is_empty() {
                // A blank line is one blank row; the tail of a wrapped line ends here.
                return std::mem::take(&mut first).then_some("");
            }
            first = false;
            let cut = rest
                .char_indices()
                .nth(width)
                .map_or(rest.len(), |(i, _)| i);
            let (head, tail) = rest.split_at(cut);
            rest = tail;
            Some(head)
        })
    })
}

/// Chars one numbered row takes in a `Listing` without anchors: `{number:>6}\t{line}` and the
/// newline that separates it from the previous row.
fn row_chars(number: usize, line: &str) -> usize {
    let digits = number.checked_ilog10().map_or(1, |d| d as usize + 1);
    digits.max(6) + 1 + line.chars().count() + 1
}

pub(super) async fn read_office(
    full_path: &Path,
    shown_path: &str,
    args: &ReadInput,
    ctx: &ToolCtx,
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
    let req = OfficeRequest::new(full_path.to_path_buf(), ext);
    let shown_owned = shown_path.to_string();

    let converted = tokio::task::spawn_blocking(move || run_office(req, WorkerLimits::default()))
        .await
        .map_err(|e| ToolError::failed(format!("office read task failed: {e}")))?
        .map_err(|err| {
            ToolError::failed(format!("cannot read office document {shown_owned}: {err}"))
        })?;
    let markdown = converted.markdown;

    let offset = args.offset.unwrap_or(1);
    let limit = args.limit.unwrap_or(DEFAULT_LINE_LIMIT);
    let budget = listing_budget(ctx.output_cap_chars);
    let width = wrap_width(budget);
    let mut listing = Listing::new(false);
    let mut shown = 0usize;
    let mut used = 0usize;
    for line in wrapped_lines(&markdown, width).skip(offset - 1).take(limit) {
        let cost = row_chars(offset + shown, line);
        if shown > 0 && (used + cost > budget || !listing.fits(line)) {
            break;
        }
        listing.push(offset - 1 + shown, line)?;
        used += cost;
        shown += 1;
    }
    if let Some(note) = continuation(wrapped_lines(&markdown, width).count(), offset, shown) {
        let _ = write!(listing.text, "\n— {note}");
    }
    if converted.truncated {
        let _ = write!(
            listing.text,
            "\n— the document is larger than the converter's text cap; its end is not available"
        );
    }
    let preview = preview_body(&listing.text);
    Ok(ToolOutput::text(listing.text)
        .with_title(format!("Read {shown_path}"))
        .with_preview(preview))
}
