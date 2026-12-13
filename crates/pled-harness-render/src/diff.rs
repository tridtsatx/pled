//! Bounded unified diff generation for edit tools.

use std::time::Duration;

use pled_harness_types::DiffStat;
use similar::{ChangeTag, TextDiff};

#[cfg(test)]
#[path = "diff_tests.rs"]
mod diff_tests;

/// Wall-clock budget for the line diff. Myers is O((N+M)·D): rewriting most
/// of a multi-megabyte file would otherwise run for minutes. Past the budget
/// `similar` stops refining and emits a coarser (still exact) delete+insert
/// diff, so the text and the counts stay true — only less minimal.
pub const DIFF_TIMEOUT: Duration = Duration::from_millis(500);

/// Unified diff text with `context` lines and `a/<path>` / `b/<path>` headers,
/// plus its added/removed line counts — both from one diff pass, bounded by
/// [`DIFF_TIMEOUT`].
pub fn unified_diff(old: &str, new: &str, path: &str, context: usize) -> (String, DiffStat) {
    let diff = TextDiff::configure()
        .timeout(DIFF_TIMEOUT)
        .diff_lines(old, new);
    let mut stat = DiffStat {
        added: 0,
        removed: 0,
    };
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => stat.added += 1,
            ChangeTag::Delete => stat.removed += 1,
            ChangeTag::Equal => {}
        }
    }
    let a_header = format!("a/{path}");
    let b_header = format!("b/{path}");
    let text = diff
        .unified_diff()
        .context_radius(context)
        .header(&a_header, &b_header)
        .to_string();
    (text, stat)
}
