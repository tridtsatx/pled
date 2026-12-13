//! Bounded stdout line framing and capped stderr tail buffer.
//!
//! Every buffer has a fixed upper bound so runaway CLI output cannot grow
//! daemon memory without limit.

use std::collections::VecDeque;

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// Default maximum bytes accepted for one stdout JSON line (4 MiB).
pub(crate) const DEFAULT_MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum leading bytes retained from an oversized line so the caller can
/// classify the frame type (e.g. `result` vs `system`) before dropping it.
pub(crate) const OVERSIZED_PREFIX_BYTES: usize = 4096;

/// Maximum stderr tail kept per live process (matches `TransportError::Exited` doc: ≤ 2 KB).
pub(crate) const MAX_STDERR_TAIL_BYTES: usize = 2048;

/// Rolling tail buffer for child stderr, strictly capped at `cap` bytes.
pub(crate) struct StderrTail {
    buf: VecDeque<u8>,
    cap: usize,
}

impl StderrTail {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            buf: VecDeque::new(),
            cap,
        }
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        if self.cap == 0 || bytes.is_empty() {
            return;
        }
        if bytes.len() >= self.cap {
            self.buf.clear();
            let start = bytes.len() - self.cap;
            self.buf.extend(&bytes[start..]);
            return;
        }
        let excess = (self.buf.len() + bytes.len()).saturating_sub(self.cap);
        for _ in 0..excess {
            self.buf.pop_front();
        }
        self.buf.extend(bytes);
    }

    pub(crate) fn to_string_lossy(&self) -> String {
        let mut raw: Vec<u8> = self.buf.iter().copied().collect();
        // If truncation landed in the middle of a multi-byte UTF-8 sequence,
        // skip the leading continuation bytes so the tail starts cleanly.
        let skip = raw
            .iter()
            .take(3)
            .take_while(|&&b| (b & 0b1100_0000) == 0b1000_0000)
            .count();
        if skip > 0 {
            raw.drain(..skip);
        }
        String::from_utf8_lossy(&raw).trim().to_string()
    }
}

/// Outcome of reading one newline-delimited frame with a strict memory cap.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LineRead {
    Line(Vec<u8>),
    Oversized {
        discarded_bytes: usize,
        /// Leading bytes of the discarded line (capped at `min(max_line_bytes, OVERSIZED_PREFIX_BYTES)`).
        prefix: Vec<u8>,
    },
    Eof,
}

fn capture_oversized_prefix(buf: &[u8], next_chunk: &[u8], cap: usize) -> Vec<u8> {
    let take_buf = buf.len().min(cap);
    let rem = cap.saturating_sub(take_buf);
    let take_next = next_chunk.len().min(rem);
    let mut prefix = Vec::with_capacity(take_buf + take_next);
    prefix.extend_from_slice(&buf[..take_buf]);
    prefix.extend_from_slice(&next_chunk[..take_next]);
    prefix
}

/// Line reader that never allocates more than `max_line_bytes` for a single line.
///
/// Oversized lines are discarded cleanly up to the next `\n` (or EOF) so later
/// frames on the same stream remain synchronized.
pub(crate) struct BoundedLineReader<R> {
    reader: R,
    max_line_bytes: usize,
}

impl<R: AsyncBufRead + Unpin> BoundedLineReader<R> {
    pub(crate) fn new(reader: R, max_line_bytes: usize) -> Self {
        Self {
            reader,
            max_line_bytes,
        }
    }

    pub(crate) fn max_line_bytes(&self) -> usize {
        self.max_line_bytes
    }

    pub(crate) async fn next_line(&mut self) -> std::io::Result<LineRead> {
        let mut buf: Vec<u8> = Vec::new();
        let mut discarding = false;
        let mut discarded_bytes: usize = 0;
        let mut prefix: Vec<u8> = Vec::new();
        let prefix_cap = self.max_line_bytes.min(OVERSIZED_PREFIX_BYTES);

        loop {
            let available = self.reader.fill_buf().await?;
            if available.is_empty() {
                if discarding {
                    return Ok(LineRead::Oversized {
                        discarded_bytes,
                        prefix,
                    });
                }
                if !buf.is_empty() {
                    if buf.ends_with(b"\r") {
                        buf.pop();
                    }
                    return Ok(LineRead::Line(buf));
                }
                return Ok(LineRead::Eof);
            }

            if let Some(pos) = available.iter().position(|&b| b == b'\n') {
                let chunk = &available[..pos];
                let consume_len = pos + 1;
                if discarding {
                    discarded_bytes = discarded_bytes.saturating_add(chunk.len());
                    self.reader.consume(consume_len);
                    return Ok(LineRead::Oversized {
                        discarded_bytes,
                        prefix,
                    });
                }
                if buf.len().saturating_add(chunk.len()) > self.max_line_bytes {
                    discarded_bytes = buf.len().saturating_add(chunk.len());
                    prefix = capture_oversized_prefix(&buf, chunk, prefix_cap);
                    buf.clear();
                    self.reader.consume(consume_len);
                    return Ok(LineRead::Oversized {
                        discarded_bytes,
                        prefix,
                    });
                }
                buf.extend_from_slice(chunk);
                self.reader.consume(consume_len);
                if buf.ends_with(b"\r") {
                    buf.pop();
                }
                return Ok(LineRead::Line(buf));
            }

            let len = available.len();
            if discarding {
                discarded_bytes = discarded_bytes.saturating_add(len);
                self.reader.consume(len);
            } else if buf.len().saturating_add(len) > self.max_line_bytes {
                discarding = true;
                discarded_bytes = buf.len().saturating_add(len);
                prefix = capture_oversized_prefix(&buf, available, prefix_cap);
                buf.clear();
                buf.shrink_to(0);
                self.reader.consume(len);
            } else {
                buf.extend_from_slice(available);
                self.reader.consume(len);
            }
        }
    }
}

/// Detect whether an oversized stdout JSON line is a turn-ending `result` event
/// from its leading prefix bytes.
///
/// Handles both `{"type":"result",...}` and Claude Code 2.1.326's field order
/// where `duration_api_ms` / `total_cost_usd` / `result` precede `"type":"result"`.
pub(crate) fn is_oversized_result_line(prefix: &[u8]) -> bool {
    let mut saw_result_marker_key = false;
    let mut i = 0;
    let mut depth: usize = 0;

    while i < prefix.len() {
        match prefix[i] {
            b'{' | b'[' => {
                depth = depth.saturating_add(1);
                i += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'"' => {
                let Some((key, after_str)) = read_json_string_token(prefix, i) else {
                    break;
                };
                i = after_str;
                if depth == 1 {
                    let mut j = skip_ascii_ws(prefix, i);
                    if j < prefix.len() && prefix[j] == b':' {
                        j = skip_ascii_ws(prefix, j + 1);
                        if key == b"type" {
                            if j < prefix.len()
                                && prefix[j] == b'"'
                                && let Some((val, _)) = read_json_string_token(prefix, j)
                            {
                                return val == b"result";
                            }
                            return false;
                        }
                        if matches!(
                            key,
                            b"total_cost_usd"
                                | b"duration_api_ms"
                                | b"model_usage_since_last_result"
                        ) {
                            saw_result_marker_key = true;
                        }
                        i = j;
                    }
                }
            }
            _ => i += 1,
        }
    }

    saw_result_marker_key
}

fn skip_ascii_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Starting at `bytes[start] == b'"'`, returns `(inner_bytes, index_after_closing_quote)`.
fn read_json_string_token(bytes: &[u8], start: usize) -> Option<(&[u8], usize)> {
    let mut i = start.checked_add(1)?;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                i = i.checked_add(2)?;
            }
            b'"' => return Some((&bytes[start + 1..i], i + 1)),
            _ => i += 1,
        }
    }
    None
}
