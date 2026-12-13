//! Intra-line word-mark computation and unchanged context folding for diffs.

use std::ops::Range;
use std::time::Duration;

use similar::{ChangeTag, TextDiff};

use super::diff_model::{DiffBlock, DiffRow, DiffRowKind};

const INLINE_DIFF_TIMEOUT: Duration = Duration::from_millis(500);
const INLINE_WORD_MAX_CHARS: usize = 2000;

/// Pairs consecutive removed/added line runs and populates each row's `word_marks`.
pub(crate) fn annotate_word_marks(rows: &mut [DiffRow]) {
    let mut i = 0;
    while i < rows.len() {
        if rows[i].kind != DiffRowKind::Remove {
            i += 1;
            continue;
        }
        let del_start = i;
        while i < rows.len() && rows[i].kind == DiffRowKind::Remove {
            i += 1;
        }
        let add_start = i;
        while i < rows.len() && rows[i].kind == DiffRowKind::Add {
            i += 1;
        }
        let pair_count = (add_start - del_start).min(i - add_start);

        for offset in 0..pair_count {
            let (old_marks, new_marks) = compute_word_marks(
                rows[del_start + offset].text.as_ref(),
                rows[add_start + offset].text.as_ref(),
            );
            rows[del_start + offset].word_marks = old_marks;
            rows[add_start + offset].word_marks = new_marks;
        }
    }
}

/// Computes sorted, non-overlapping UTF-8-aligned byte ranges highlighting word-level changes
/// between paired `old` and `new` lines.
pub fn compute_word_marks(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if old == new || old.is_empty() || new.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if old.len() > INLINE_WORD_MAX_CHARS || new.len() > INLINE_WORD_MAX_CHARS {
        return fallback_prefix_suffix_marks(old, new);
    }

    let old_tokens = tokenize_inline_slices(old);
    let new_tokens = tokenize_inline_slices(new);

    let old_slices: Vec<&str> = old_tokens.iter().map(|t| t.text).collect();
    let new_slices: Vec<&str> = new_tokens.iter().map(|t| t.text).collect();

    let diff = TextDiff::configure()
        .timeout(INLINE_DIFF_TIMEOUT)
        .diff_slices(&old_slices, &new_slices);

    let mut old_marks: Vec<Range<usize>> = Vec::new();
    let mut new_marks: Vec<Range<usize>> = Vec::new();
    let mut has_common_word_anchor = false;

    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Equal => {
                if let Some(ix) = change.old_index()
                    && old_tokens[ix].is_non_whitespace
                {
                    has_common_word_anchor = true;
                }
            }
            ChangeTag::Delete => {
                if let Some(ix) = change.old_index() {
                    push_merged_range(&mut old_marks, old_tokens[ix].range.clone());
                }
            }
            ChangeTag::Insert => {
                if let Some(ix) = change.new_index() {
                    push_merged_range(&mut new_marks, new_tokens[ix].range.clone());
                }
            }
        }
    }

    if !has_common_word_anchor {
        return (Vec::new(), Vec::new());
    }

    (old_marks, new_marks)
}

struct InlineToken<'a> {
    text: &'a str,
    range: Range<usize>,
    is_non_whitespace: bool,
}

fn tokenize_inline_slices(s: &str) -> Vec<InlineToken<'_>> {
    let mut out = Vec::new();
    let mut chars = s.char_indices().peekable();

    while let Some((start, ch)) = chars.next() {
        if is_word_char(ch) {
            let mut end = start + ch.len_utf8();
            while let Some(&(next_ix, next_ch)) = chars.peek() {
                if !is_word_char(next_ch) {
                    break;
                }
                end = next_ix + next_ch.len_utf8();
                chars.next();
            }
            out.push(InlineToken {
                text: &s[start..end],
                range: start..end,
                is_non_whitespace: true,
            });
        } else {
            let end = start + ch.len_utf8();
            out.push(InlineToken {
                text: &s[start..end],
                range: start..end,
                is_non_whitespace: !ch.is_whitespace(),
            });
        }
    }

    out
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn push_merged_range(list: &mut Vec<Range<usize>>, range: Range<usize>) {
    if range.is_empty() {
        return;
    }
    if let Some(last) = list.last_mut()
        && last.end == range.start
    {
        last.end = range.end;
        return;
    }
    list.push(range);
}

fn fallback_prefix_suffix_marks(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let prefix_bytes: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();

    let suffix_bytes: usize = old[prefix_bytes..]
        .chars()
        .rev()
        .zip(new[prefix_bytes..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();

    if prefix_bytes == 0 && suffix_bytes == 0 {
        return (Vec::new(), Vec::new());
    }

    let old_end = old.len().saturating_sub(suffix_bytes);
    let new_end = new.len().saturating_sub(suffix_bytes);
    let old_marks = (prefix_bytes < old_end)
        .then_some(prefix_bytes..old_end)
        .into_iter()
        .collect();
    let new_marks = (prefix_bytes < new_end)
        .then_some(prefix_bytes..new_end)
        .into_iter()
        .collect();

    (old_marks, new_marks)
}

/// Folds long runs of unchanged [`DiffRowKind::Context`] rows into [`DiffBlock::Collapsed`] blocks,
/// keeping `context_radius` visible lines around each change.
pub fn fold_context_rows(rows: Vec<DiffRow>, context_radius: usize) -> Vec<DiffBlock> {
    if rows.is_empty() {
        return Vec::new();
    }

    enum Segment {
        Context(Vec<DiffRow>),
        Changes(Vec<DiffRow>),
    }

    let mut segments: Vec<Segment> = Vec::new();
    for row in rows {
        let is_ctx = row.kind == DiffRowKind::Context;
        match (segments.last_mut(), is_ctx) {
            (Some(Segment::Context(list)), true) => list.push(row),
            (Some(Segment::Changes(list)), false) => list.push(row),
            (_, true) => segments.push(Segment::Context(vec![row])),
            (_, false) => segments.push(Segment::Changes(vec![row])),
        }
    }

    let mut blocks: Vec<DiffBlock> = Vec::new();
    let mut next_collapse_id = 0_usize;
    let total_segments = segments.len();

    for (seg_idx, segment) in segments.into_iter().enumerate() {
        match segment {
            Segment::Changes(changed) => push_rows_block(&mut blocks, changed),
            Segment::Context(ctx) => {
                fold_context_segment(
                    ctx,
                    seg_idx > 0,
                    seg_idx + 1 < total_segments,
                    context_radius,
                    &mut next_collapse_id,
                    &mut blocks,
                );
            }
        }
    }

    blocks
}

fn fold_context_segment(
    ctx: Vec<DiffRow>,
    has_prev: bool,
    has_next: bool,
    context_radius: usize,
    next_collapse_id: &mut usize,
    blocks: &mut Vec<DiffBlock>,
) {
    let lead_keep = if has_prev { context_radius } else { 0 };
    let trail_keep = if has_next { context_radius } else { 0 };
    let threshold = if !has_prev && !has_next {
        context_radius.saturating_mul(2) + 1
    } else {
        lead_keep.saturating_add(trail_keep) + 1
    };

    if ctx.len() <= threshold {
        push_rows_block(blocks, ctx);
        return;
    }

    let mid_len = ctx.len() - lead_keep - trail_keep;
    let mut iter = ctx.into_iter();
    let leading: Vec<DiffRow> = iter.by_ref().take(lead_keep).collect();
    let hidden: Vec<DiffRow> = iter.by_ref().take(mid_len).collect();
    let trailing: Vec<DiffRow> = iter.collect();

    push_rows_block(blocks, leading);
    blocks.push(DiffBlock::Collapsed {
        id: *next_collapse_id,
        rows: hidden,
    });
    *next_collapse_id += 1;
    push_rows_block(blocks, trailing);
}

fn push_rows_block(blocks: &mut Vec<DiffBlock>, mut rows: Vec<DiffRow>) {
    if rows.is_empty() {
        return;
    }
    if let Some(DiffBlock::Rows(existing)) = blocks.last_mut() {
        existing.append(&mut rows);
    } else {
        blocks.push(DiffBlock::Rows(rows));
    }
}
