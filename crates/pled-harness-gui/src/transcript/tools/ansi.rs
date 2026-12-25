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

/// Strips ANSI escape sequences and resolves `\r\n` / progress-bar `\r` overwrites; see
/// [`pled_harness_types::strip_ansi`] (shared with the model-facing tool output).
pub fn strip_ansi(input: &str) -> String {
    pled_harness_types::strip_ansi(input)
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
