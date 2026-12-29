//! Blocking I/O for a single `read`. Sniff and consume the same open file;
//! metadata decides the branch, `take` enforces the limit even if the file grows.

use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::Path;

use pled_harness_image::prepare::MAX_INPUT_BYTES;

use super::{BINARY_SNIFF_BYTES, DEFAULT_LINE_LIMIT, MAX_READ_BYTES, ReadInput};
use crate::ToolError;
use crate::builtin::read_image::looks_like_image;

pub(super) const MAX_LINE_BYTES: usize = crate::registry::MAX_TOOL_OUTPUT_BYTES;
pub(super) const MAX_WINDOW_BYTES: usize = 2 * MAX_LINE_BYTES;
// Also bound the overhead of tiny lines (offsets, strings and the partial ledger).
pub(super) const MAX_WINDOW_LINES: usize = 20_000;

pub(super) enum Loaded {
    Image(Vec<u8>),
    Pdf,
    Text(String),
    Window { lines: Vec<String>, capped: bool },
}

pub(super) fn load_file(file: &mut File, args: &ReadInput) -> Result<Loaded, ToolError> {
    let size = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(BINARY_SNIFF_BYTES);
    file.by_ref()
        .take(BINARY_SNIFF_BYTES as u64)
        .read_to_end(&mut bytes)?;
    if pled_harness_doc_types::pdf::looks_like_pdf(&bytes)
        || pled_harness_doc_types::pdf::has_pdf_extension(Path::new(&args.path))
    {
        let limit = pled_harness_doc_types::pdf::limits::MAX_INPUT_BYTES;
        if size > limit {
            let error = pled_harness_doc_types::pdf::PdfError::InputTooLarge { size, limit };
            return Err(ToolError::failed(format!(
                "cannot read pdf {}: {error}",
                args.path
            )));
        }
        return Ok(Loaded::Pdf);
    }
    let image = looks_like_image(&bytes);
    let cap = if image {
        MAX_INPUT_BYTES as u64
    } else {
        if bytes.contains(&0) {
            return Err(ToolError::failed(format!(
                "cannot read binary file: {}",
                args.path
            )));
        }
        if size > MAX_READ_BYTES {
            if args.symbol.is_some() || !args.expand.is_empty() {
                return Err(ToolError::invalid(format!(
                    "{} is larger than the {MAX_READ_BYTES} byte read cap, so `symbol`/`expand` \
                     cannot outline it; read a range with offset/limit or search it with grep",
                    args.path
                )));
            }
            let reader = BufReader::new(Cursor::new(bytes).chain(file));
            let (lines, capped) = read_line_range(
                reader,
                args.offset.unwrap_or(1),
                args.limit.unwrap_or(DEFAULT_LINE_LIMIT),
            )?;
            return Ok(Loaded::Window { lines, capped });
        }
        MAX_READ_BYTES
    };
    if size > cap {
        let error = pled_harness_image::PrepareError::InputTooLarge {
            size: usize::try_from(size).unwrap_or(usize::MAX),
            limit: MAX_INPUT_BYTES,
        };
        return Err(ToolError::failed(format!(
            "cannot read image {}: {error}",
            args.path
        )));
    }
    let remaining = cap + 1 - bytes.len() as u64;
    bytes.reserve_exact((size as usize + 1).saturating_sub(bytes.len()));
    file.take(remaining).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Err(ToolError::failed(format!(
            "{} grew past the {cap} byte read cap",
            args.path
        )));
    }
    if image {
        Ok(Loaded::Image(bytes))
    } else {
        String::from_utf8(bytes)
            .map(Loaded::Text)
            .map_err(invalid_utf8)
    }
}

fn invalid_utf8(error: std::string::FromUtf8Error) -> ToolError {
    ToolError::failed(format!("file is not valid UTF-8: {error}"))
}

pub(super) fn long_line(number: usize) -> ToolError {
    ToolError::failed(format!(
        "line {number} exceeds the {MAX_LINE_BYTES} byte read cap; use grep or skip it with offset={}",
        number.saturating_add(1)
    ))
}

/// Skip without storing bytes; read at most one byte past the remaining budget
/// so EOF without a newline is distinguishable from a partial line.
pub(super) fn read_line_range(
    mut reader: impl BufRead,
    offset: usize,
    limit: usize,
) -> Result<(Vec<String>, bool), ToolError> {
    for _ in 1..offset {
        if reader.skip_until(b'\n')? == 0 {
            return Ok((Vec::new(), false));
        }
    }
    let mut lines = Vec::new();
    let mut left = MAX_WINDOW_BYTES;
    while lines.len() < limit {
        if left == 0 || lines.len() == MAX_WINDOW_LINES {
            return Ok((lines, !reader.fill_buf()?.is_empty()));
        }
        let mut buf = Vec::new();
        let cap = left.min(MAX_LINE_BYTES + 2);
        let n = reader
            .by_ref()
            .take(cap as u64 + 1)
            .read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        if n > left {
            return Ok((lines, true));
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        if buf.len() > MAX_LINE_BYTES {
            if lines.is_empty() {
                return Err(long_line(offset));
            }
            return Ok((lines, true));
        }
        left -= n;
        lines.push(String::from_utf8(buf).map_err(invalid_utf8)?);
    }
    Ok((lines, false))
}
