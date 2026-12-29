//! Compact delta reads when an agent already holds a clean full-file view and a
//! small edit changed only a few lines.
//!
//! Diffs run outside `LedgerState`'s mutex (prefetched through [`super::diff_memo`]).

use std::ops::Range;
use std::path::Path;
use std::sync::atomic::Ordering;

use pled_harness_tools::host::DeltaRead;
use pled_harness_types::{AgentId, estimate_tokens};

use super::ranges::{LineRanges, visible};
use super::snapshot::Snapshot;
use super::{FileLedger, ledger_key};

/// Maximum changed lines eligible for a delta read.
pub const DELTA_MAX_CHANGED_LINES: usize = 80;
/// Files shorter than this always return full text.
pub const DELTA_MIN_FILE_LINES: usize = 12;
/// Delta output must be strictly below this percentage of the full file size.
pub const DELTA_WORTH_PERCENT: usize = 50;
/// Unchanged context lines included around each changed hunk.
pub const DELTA_CONTEXT_LINES: usize = 2;

impl FileLedger {
    /// Check whether `agent` can receive a compact delta read of `path` at `text`
    /// instead of re-sending the entire file. Returns `None` when the file was not
    /// previously read whole, is unchanged, is tiny, or changed too much.
    pub async fn delta_read(
        &self,
        agent: &AgentId,
        path: &Path,
        text: &str,
        anchors: bool,
    ) -> Option<DeltaRead> {
        let key = ledger_key(path).await;
        let base = self.state().peek_delta_base(agent, &key)?;
        let snap = Snapshot::of(text);
        if snap.whole_only || snap.hash == base.hash {
            return None;
        }
        let total_lines = snap.line_count();
        if total_lines < DELTA_MIN_FILE_LINES {
            return None;
        }
        // Diff strictly outside the state mutex.
        self.prefetch(Some(base.clone()), &snap).await;
        let changes = self.memo.diff(&base, &snap);
        if changes.is_empty() {
            return None;
        }
        let changed_lines: usize = changes.iter().map(|c| c.size()).sum();
        if changed_lines == 0 || changed_lines > DELTA_MAX_CHANGED_LINES {
            return None;
        }
        let mut ranges = LineRanges::default();
        for change in changes.iter() {
            let vis = visible(&change.new, total_lines);
            let start = vis.start.saturating_sub(DELTA_CONTEXT_LINES);
            let end = vis.end.saturating_add(DELTA_CONTEXT_LINES).min(total_lines);
            ranges.insert(start..end);
        }
        let spans = ranges.spans().to_vec();
        if spans.is_empty() {
            return None;
        }
        let per_line_overhead = if anchors { 7 } else { 5 };
        let lines: Vec<&str> = text.lines().collect();
        let full_bytes: usize = text.len() + total_lines * per_line_overhead;
        let delta_body_bytes: usize = spans
            .iter()
            .flat_map(|r| r.clone())
            .filter_map(|i| lines.get(i))
            .map(|l| l.len() + per_line_overhead + 1)
            .sum();
        let header_overhead = 128 + spans.len() * 24;
        let delta_bytes = delta_body_bytes + header_overhead;
        if delta_bytes.saturating_mul(100) >= full_bytes.saturating_mul(DELTA_WORTH_PERCENT) {
            return None;
        }
        let full_tokens = u64::from(estimate_tokens(&"x".repeat(full_bytes)));
        let delta_tokens = u64::from(estimate_tokens(&"x".repeat(delta_bytes)));
        let saved_tokens = full_tokens.saturating_sub(delta_tokens);
        if saved_tokens == 0 {
            return None;
        }
        self.delta_tokens_saved
            .fetch_add(saved_tokens, Ordering::Relaxed);
        Some(DeltaRead {
            old_short: base.short(),
            new_short: snap.short(),
            total_lines,
            old_line_count: base.line_count(),
            changed_lines,
            ranges: spans,
            saved_tokens,
        })
    }
}

/// Ensure delta-read ranges are always strictly ordered and clamped to `total`.
#[allow(dead_code)]
pub(super) fn clamp_ranges(ranges: &[Range<usize>], total: usize) -> Vec<Range<usize>> {
    let mut out = LineRanges::default();
    for r in ranges {
        out.insert(r.start.min(total)..r.end.min(total));
    }
    out.spans().to_vec()
}
