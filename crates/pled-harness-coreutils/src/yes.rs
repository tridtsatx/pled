//! `yes [STRING...]`: repeat a line forever.
//!
//! The crate's output model collects a utility's whole output, so [`yes`] (what [`crate::run`]
//! calls) stops at [`MAX_OUTPUT_BYTES`], whole lines only, with a note on stderr.
//! Pipelines like `yes | head -3` need a shell that can feed a pipe as the data is
//! produced via [`crate::run_streaming`], which uses [`stream`] and ends when the reader
//! closes its end, so `yes` never buffers more than one block.

use std::io::Write;
use std::path::Path;

use crate::{MAX_OUTPUT_BYTES, UtilError, UtilOutput, UtilResult};

#[cfg(test)]
#[path = "yes_tests.rs"]
mod yes_tests;

/// Bytes written per `write` call when streaming.
const BLOCK_BYTES: usize = 16 * 1024;

/// The line `yes` repeats, newline included.
pub(crate) fn line(args: &[String]) -> Result<Vec<u8>, UtilError> {
    let words = match args.first().map(String::as_str) {
        Some("--") => &args[1..],
        Some(flag) if flag.starts_with('-') && flag.len() > 1 => {
            return Err(UtilError::usage(format!("unsupported option {flag}")));
        }
        _ => args,
    };
    let mut line = if words.is_empty() {
        b"y".to_vec()
    } else {
        words.join(" ").into_bytes()
    };
    line.push(b'\n');
    Ok(line)
}

/// `line` repeated to fill `limit` bytes with whole lines (at least one line).
fn fill(line: &[u8], limit: usize) -> Vec<u8> {
    line.repeat((limit / line.len()).max(1))
}

/// Collected form: up to [`MAX_OUTPUT_BYTES`].
pub fn yes(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    let one = line(args)?;
    let mut out = UtilOutput::ok(fill(&one, MAX_OUTPUT_BYTES));
    out.truncated = true;
    out.stderr = format!(
        "yes: output limited to {MAX_OUTPUT_BYTES} bytes (use a streaming shell pipe for more)\n"
    );
    Ok(out)
}

/// Write `line` to `sink` until the sink fails; the error that ended it is returned (a
/// closed pipe is `ErrorKind::BrokenPipe`).
pub(crate) fn stream(line: &[u8], sink: &mut dyn Write) -> std::io::Error {
    let block = fill(line, BLOCK_BYTES);
    loop {
        if let Err(e) = sink.write_all(&block).and_then(|()| sink.flush()) {
            return e;
        }
    }
}
