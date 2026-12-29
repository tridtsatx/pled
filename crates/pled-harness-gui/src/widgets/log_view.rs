//! Splits a task's output into plain lines and JSON blocks.
//!
//! The output of a command is mixed: log lines around a pretty-printed
//! `docker manifest inspect`. The JSON parts are drawn as code (the shared
//! `CodeBlock`: JSON colors, horizontal scroll instead of breaking a string in
//! the middle), the rest stays plain text.
//!
//! Cost cap: a block opens at a line starting with `{` or `[`, ends at its
//! balancing bracket and counts only if the whole span parses as JSON. A block
//! is at most `MAX_BLOCK_BYTES`; all blocks of one output together at most
//! `MAX_JSON_BYTES`; every character the scanner looks at, including attempts
//! that did not end in JSON, is charged to `SCAN_BUDGET`. What is past a cap
//! stays plain text. Runs on the draw path over at most the 2 000 lines the
//! daemon tails, with no state kept between frames.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, StyledText, div};
use pled_harness_render::syntax::Lang;

use crate::theme::ActiveTheme as _;
use crate::widgets::CodeBlock;
use crate::widgets::code_block::{
    FindHighlight, MAX_FIND_MATCHES, active_match_probe, find_match_ranges, merge_find_highlights,
};

/// Longest JSON block drawn as code.
const MAX_BLOCK_BYTES: usize = 64 * 1024;
/// All JSON blocks of one output together.
const MAX_JSON_BYTES: usize = 256 * 1024;
/// Bytes the scanner may look at in one pass, successful or not.
const SCAN_BUDGET: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LogSegment {
    /// Lines `range` of the output, as plain text.
    Text(Range<usize>),
    /// Lines `range` of the output: one JSON value.
    Json(Range<usize>),
}

/// The output as elements, one per plain line and one code block per JSON block: what the
/// rail's task log and the inline output of a finished command both draw. `id` names the
/// owner, so two logs on screen keep their blocks apart.
pub(crate) fn log_elements(
    id: &ElementId,
    lines: &[String],
    segments: Vec<LogSegment>,
    cx: &App,
) -> Vec<AnyElement> {
    log_elements_with_find(id, lines, segments, None, cx)
}

/// Same as [`log_elements`], with optional case-insensitive find highlighting across plain
/// lines and JSON code blocks (zero overhead when `find` is `None`).
pub(crate) fn log_elements_with_find(
    id: &ElementId,
    lines: &[String],
    segments: Vec<LogSegment>,
    find: Option<&FindHighlight>,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let find = find.filter(|h| !h.query.is_empty());
    let mut match_cursor = 0usize;
    let mut out = Vec::new();
    for segment in segments {
        match segment {
            LogSegment::Text(range) => {
                for line in &lines[range] {
                    let Some(hl) = find else {
                        out.push(
                            div()
                                .w_full()
                                .min_w_0()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg)
                                .child(line.clone())
                                .into_any_element(),
                        );
                        continue;
                    };
                    let (matches, _) = find_match_ranges(line, hl.query.as_ref(), MAX_FIND_MATCHES);
                    if matches.is_empty() {
                        out.push(
                            div()
                                .w_full()
                                .min_w_0()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg)
                                .child(line.clone())
                                .into_any_element(),
                        );
                        continue;
                    }
                    let active_local = hl.active_ordinal.and_then(|ord| {
                        (ord >= match_cursor && ord < match_cursor + matches.len())
                            .then_some(ord - match_cursor)
                    });
                    let highlights =
                        merge_find_highlights(Vec::new(), &matches, active_local, theme);
                    let probe = (active_local.is_some())
                        .then(|| hl.active_bounds.clone())
                        .flatten()
                        .map(active_match_probe);
                    match_cursor += matches.len();
                    out.push(
                        div()
                            .relative()
                            .w_full()
                            .min_w_0()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg)
                            .child(StyledText::new(line.clone()).with_highlights(highlights))
                            .children(probe)
                            .into_any_element(),
                    );
                }
            }
            LogSegment::Json(range) => {
                let start = range.start;
                let text = lines[range].join("\n");
                let local_hl = find.map(|hl| {
                    let count = text
                        .split('\n')
                        .map(|l| {
                            find_match_ranges(l, hl.query.as_ref(), MAX_FIND_MATCHES)
                                .0
                                .len()
                        })
                        .sum::<usize>();
                    let active_ordinal = hl.active_ordinal.and_then(|ord| {
                        (ord >= match_cursor && ord < match_cursor + count)
                            .then_some(ord - match_cursor)
                    });
                    match_cursor += count;
                    FindHighlight {
                        query: hl.query.clone(),
                        active_ordinal,
                        active_bounds: active_ordinal.and_then(|_| hl.active_bounds.clone()),
                    }
                });
                out.push(
                    CodeBlock::new((id.clone(), format!("json-{start}")), text)
                        .lang(Lang::Json)
                        .show_header(false)
                        .find_highlight(local_hl)
                        .into_any_element(),
                );
            }
        }
    }
    out
}

/// A line the `Problems` tab keeps.
pub(crate) fn is_problem_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    ["error", "warn", "failed", "panic"]
        .iter()
        .any(|word| lower.contains(word))
}

/// The output as consecutive segments covering every line once, in order.
pub(crate) fn split_json_blocks(lines: &[String]) -> Vec<LogSegment> {
    let mut segments = Vec::new();
    let mut text_start = 0;
    let mut json_bytes = 0;
    let mut scanned = 0;
    let mut ix = 0;
    while ix < lines.len() {
        let opens = matches!(lines[ix].trim_start().as_bytes().first(), Some(b'{' | b'['));
        if !opens || scanned >= SCAN_BUDGET {
            ix += 1;
            continue;
        }
        let (end, bytes) = balanced_end(lines, ix);
        scanned += bytes;
        match end {
            Some(end)
                if bytes <= MAX_BLOCK_BYTES
                    && json_bytes + bytes <= MAX_JSON_BYTES
                    && is_json(&lines[ix..end]) =>
            {
                if text_start < ix {
                    segments.push(LogSegment::Text(text_start..ix));
                }
                segments.push(LogSegment::Json(ix..end));
                json_bytes += bytes;
                ix = end;
                text_start = end;
            }
            _ => ix += 1,
        }
    }
    if text_start < lines.len() {
        segments.push(LogSegment::Text(text_start..lines.len()));
    }
    segments
}

/// One past the line holding the bracket that balances the one opening
/// `lines[start]`, and the bytes looked at. `None` when it never balances
/// within `MAX_BLOCK_BYTES` (a block still being written, or not JSON at all).
fn balanced_end(lines: &[String], start: usize) -> (Option<usize>, usize) {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut bytes = 0;
    for (ix, line) in lines.iter().enumerate().skip(start) {
        bytes += line.len() + 1;
        for ch in line.chars() {
            if in_string {
                match (escaped, ch) {
                    (true, _) => escaped = false,
                    (false, '\\') => escaped = true,
                    (false, '"') => in_string = false,
                    _ => {}
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '{' | '[' => depth += 1,
                '}' | ']' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return (Some(ix + 1), bytes);
                    }
                }
                _ => {}
            }
        }
        // A string does not run over a line end in JSON: an unterminated one
        // is a log line with a stray quote, not a block.
        if in_string || bytes > MAX_BLOCK_BYTES {
            return (None, bytes);
        }
    }
    (None, bytes)
}

fn is_json(block: &[String]) -> bool {
    serde_json::from_str::<serde_json::Value>(&block.join("\n")).is_ok()
}

#[cfg(test)]
#[path = "log_view_tests.rs"]
mod log_view_tests;
