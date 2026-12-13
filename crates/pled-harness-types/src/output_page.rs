//! Paging over a byte stream of text (a task's spool, a stored tool result)
//! for `Request::ReadToolOutput`.
//!
//! The reader fetches a window of at most the page size starting at the
//! client's offset; [`cut_page`] decides which part of that window is the
//! page: it never starts or ends inside a UTF-8 sequence, and a page that does
//! not reach the end of the stream ends on a line break when the window holds
//! one, so a client's next offset (the previous page's end) is always a clean
//! start. Pure: no IO, no allocation.

/// What of a read window is the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageCut {
    /// Absolute offset of the first byte of the page.
    pub start: u64,
    /// Bytes of the window skipped at its front (a start inside a UTF-8
    /// sequence moves on to the next character).
    pub skip: usize,
    /// Bytes of the page.
    pub len: usize,
    /// Absolute offset the next page starts at; `None` when the stream ends
    /// with this page.
    pub next: Option<u64>,
}

fn is_continuation(byte: u8) -> bool {
    byte & 0b1100_0000 == 0b1000_0000
}

/// The page inside `window`, the bytes read from absolute `offset` of a stream
/// of `total` bytes. An empty window (`offset` at or past the end) is an empty
/// last page.
pub fn cut_page(window: &[u8], offset: u64, total: u64) -> PageCut {
    // Only a start in the middle of the stream can land inside a character; the stream's own
    // first bytes are what they are.
    let skip = if offset == 0 {
        0
    } else {
        window
            .iter()
            .take(3)
            .take_while(|byte| is_continuation(**byte))
            .count()
    };
    let body = &window[skip..];
    let start = offset + skip as u64;
    let at_end = start + body.len() as u64 >= total;
    let len = if at_end {
        body.len()
    } else if let Some(newline) = body.iter().rposition(|byte| *byte == b'\n') {
        newline + 1
    } else {
        // No line break in the window: end on a whole character.
        complete_prefix(body)
    };
    let end = start + len as u64;
    PageCut {
        start,
        skip,
        len,
        next: (end < total).then_some(end),
    }
}

/// Length of `body` without a UTF-8 sequence the window cut in two.
fn complete_prefix(body: &[u8]) -> usize {
    let n = body.len();
    for back in 1..=n.min(4) {
        let at = n - back;
        let lead = body[at];
        if is_continuation(lead) {
            continue;
        }
        let need = match lead {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 1,
        };
        return if back >= need { n } else { at };
    }
    n
}

/// Bytes of `window` through its first line break: what a window cut from the middle of a
/// stream drops so the page starts on a whole line. `0` when there is no break (one very long
/// line: the page then starts mid-line, there is nothing better to start on).
pub fn first_line_end(window: &[u8]) -> usize {
    window
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(0, |newline| newline + 1)
}

/// Clamps a client's page size: `0` asks for the default, anything above the
/// cap is cut to it.
pub fn page_size(asked: u32, default: u32, max: u32) -> usize {
    let size = if asked == 0 { default } else { asked };
    size.min(max) as usize
}

#[cfg(test)]
#[path = "output_page_tests.rs"]
mod output_page_tests;
