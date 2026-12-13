//! ANSI escape stripping, line-ending normalization, and bounded output capping.

/// Maximum lines rendered in an expanded tool output block inside the transcript list.
pub const MAX_EXPANDED_LINES: usize = 400;

/// Maximum UTF-8 bytes rendered in an expanded tool output block inside the transcript list.
pub const MAX_EXPANDED_BYTES: usize = 64 * 1024;

/// Result of slicing output text to fit [`MAX_EXPANDED_LINES`] and [`MAX_EXPANDED_BYTES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CappedOutput<'a> {
    pub text: &'a str,
    pub shown_lines: usize,
    pub total_lines: usize,
    pub shown_bytes: usize,
    pub total_bytes: usize,
    pub truncated: bool,
}

/// Strips ANSI escape sequences (CSI, OSC, charset shifts, 2-byte ESC) and resolves
/// `\r\n` / progress-bar `\r` overwrites so terminal control codes never leak into UI text.
pub fn strip_ansi(input: &str) -> String {
    let stripped_esc = if input.contains('\u{1b}') {
        strip_escape_sequences(input)
    } else {
        input.to_owned()
    };

    if !stripped_esc.contains('\r') {
        return stripped_esc;
    }

    normalize_carriage_returns(&stripped_esc)
}

fn strip_escape_sequences(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(esc_at) = rest.find('\u{1b}') {
        out.push_str(&rest[..esc_at]);
        let after_esc = &rest[esc_at + 1..];
        let bytes = after_esc.as_bytes();
        if bytes.is_empty() {
            rest = "";
            break;
        }

        let mut skip = match bytes[0] {
            // CSI: ESC [ params... final (0x40..=0x7E)
            b'[' => {
                let mut i = 1;
                while i < bytes.len() {
                    let b = bytes[i];
                    i += 1;
                    if (0x40..=0x7e).contains(&b) {
                        break;
                    }
                }
                i
            }
            // OSC: ESC ] ... (BEL or ST `ESC \`)
            b']' => {
                let mut i = 1;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                i
            }
            // Charset and other 2-byte ESC sequences
            b'(' | b')' | b'*' | b'+' | b'#' => bytes.len().min(2),
            _ => 1,
        };

        while skip < bytes.len() && !after_esc.is_char_boundary(skip) {
            skip += 1;
        }
        rest = &after_esc[skip..];
    }

    out.push_str(rest);
    out
}

fn normalize_carriage_returns(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut first_line = true;

    for raw_line in input.split('\n') {
        if !first_line {
            out.push('\n');
        }
        first_line = false;

        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if !line.contains('\r') {
            out.push_str(line);
            continue;
        }

        // Terminal progress lines rewrite the current row with `\r`: keep the last non-empty slice.
        let resolved = line
            .split('\r')
            .rfind(|part| !part.is_empty())
            .unwrap_or("");
        out.push_str(resolved);
    }

    out
}

/// The last `max_lines` lines of `text` (a trailing newline ends a line, it does not start one).
pub fn tail_lines(text: &str, max_lines: usize) -> &str {
    if max_lines == 0 {
        return "";
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    body.rmatch_indices('\n')
        .nth(max_lines - 1)
        .map_or(body, |(ix, _)| &body[ix + 1..])
}

/// Bounds `text` to at most `max_lines` lines and `max_bytes` bytes on valid UTF-8 boundaries.
pub fn cap_output(text: &str, max_lines: usize, max_bytes: usize) -> CappedOutput<'_> {
    let total_bytes = text.len();
    let total_lines = count_lines(text);

    if text.is_empty() || max_lines == 0 || max_bytes == 0 {
        return CappedOutput {
            text: "",
            shown_lines: 0,
            total_lines,
            shown_bytes: 0,
            total_bytes,
            truncated: !text.is_empty(),
        };
    }

    let mut cut_bytes = 0;
    let mut shown_lines = 0;

    for segment in text.split_inclusive('\n') {
        if shown_lines >= max_lines {
            break;
        }
        if cut_bytes + segment.len() > max_bytes {
            if shown_lines == 0 {
                // Single long line exceeds byte cap: cut on UTF-8 boundary so UI stays bounded.
                cut_bytes = floor_char_boundary(text, max_bytes);
                shown_lines = usize::from(cut_bytes > 0);
            }
            break;
        }
        cut_bytes += segment.len();
        shown_lines += 1;
    }

    let sliced = &text[..cut_bytes];
    let shown_slice = sliced.strip_suffix('\n').unwrap_or(sliced);
    let truncated = cut_bytes < total_bytes;

    CappedOutput {
        text: shown_slice,
        shown_lines,
        total_lines,
        shown_bytes: shown_slice.len(),
        total_bytes,
        truncated,
    }
}

/// Detects daemon/tool truncation markers inside captured command output.
pub fn contains_truncation_marker(text: &str) -> bool {
    text.contains("characters truncated ...]")
        || text.contains("[output truncated]")
        || text.contains("... [truncated")
        || text.contains("… [truncated")
}

fn count_lines(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let newlines = text.as_bytes().iter().filter(|&&b| b == b'\n').count();
    if text.ends_with('\n') {
        newlines
    } else {
        newlines + 1
    }
}

fn floor_char_boundary(text: &str, max_bytes: usize) -> usize {
    let mut end = max_bytes.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

#[cfg(test)]
#[path = "ansi_tests.rs"]
mod ansi_tests;
