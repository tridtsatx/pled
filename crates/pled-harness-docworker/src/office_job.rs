//! The Office job, run inside the worker: bounded file read, conversion, character cap.
//!
//! `pled-harness-office` pre-sizes buffers from numbers a hostile file controls (shared
//! string counts, sheet dimensions, repeated rows); an allocation failure aborts the process,
//! which is why this runs here and not in the daemon.

use std::fs::File;
use std::io::Read as _;

use crate::protocol::{OfficeRequest, OfficeResult};

/// Convert `req.path` to markdown. The error is the message the caller shows.
pub(crate) fn run(req: &OfficeRequest) -> Result<OfficeResult, String> {
    let bytes = read_bounded(req).map_err(|e| format!("cannot read file: {e}"))?;
    let markdown =
        pled_harness_office::read_to_markdown(&bytes, &req.ext).map_err(|e| e.to_string())?;
    Ok(clip(markdown, req.max_markdown_chars))
}

fn read_bounded(req: &OfficeRequest) -> std::io::Result<Vec<u8>> {
    let cap = req.max_input_bytes;
    let file = File::open(&req.path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    if meta.len() > cap {
        return Err(std::io::Error::other(format!(
            "file is {} bytes, over the {cap} byte limit",
            meta.len()
        )));
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len().min(cap)).unwrap_or(0));
    file.take(cap.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Err(std::io::Error::other(format!(
            "file grew past the {cap} byte limit"
        )));
    }
    Ok(bytes)
}

/// Cut `markdown` to `max_chars`, back to the last line break when it ends mid-line.
pub(crate) fn clip(markdown: String, max_chars: usize) -> OfficeResult {
    let Some((end, _)) = markdown.char_indices().nth(max_chars) else {
        return OfficeResult {
            markdown,
            truncated: false,
        };
    };
    let prefix = &markdown[..end];
    let keep = match prefix.rfind('\n') {
        Some(nl) if nl > 0 => nl,
        _ => end,
    };
    OfficeResult {
        markdown: markdown[..keep].to_string(),
        truncated: true,
    }
}
