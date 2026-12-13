//! Pure filtering behind the go-to-message list (`Ctrl+G`).

use pled_harness_i18n::t;

use std::ops::Range;

use crate::overlays::common::fuzzy_match_ranges;

/// Longest label shown for a message, in chars.
const LABEL_MAX_CHARS: usize = 120;
/// Rows kept: the newest ones, so a long session never builds a huge list.
pub const MAX_ROWS: usize = 200;

/// One message of yours in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JumpRow {
    /// Index of the entry in the transcript timeline.
    pub entry_ix: usize,
    pub turn: usize,
    /// First line of the message, capped.
    pub label: String,
    /// Byte ranges of `label` the query matched.
    pub highlights: Vec<Range<usize>>,
}

fn label_of(text: &str) -> String {
    let fallback = t!("shell-jump-attachment");
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or(&fallback);
    line.chars().take(LABEL_MAX_CHARS).collect()
}

/// The rows for `query` over `messages` (`(entry index, turn, text)`, oldest first): no query
/// lists the newest first; a query keeps the best matches first, newer ahead on a tie.
pub fn filter_rows(messages: &[(usize, usize, String)], query: &str) -> Vec<JumpRow> {
    let query = query.trim();
    let mut scored: Vec<(i32, JumpRow)> = messages
        .iter()
        .rev()
        .filter_map(|(entry_ix, turn, text)| {
            let label = label_of(text);
            let (score, highlights) = if query.is_empty() {
                (0, Vec::new())
            } else {
                // The whole message may match even when its first line does not.
                match fuzzy_match_ranges(query, &label) {
                    Some(found) => found,
                    None => (fuzzy_match_ranges(query, text)?.0 - 1_000, Vec::new()),
                }
            };
            Some((
                score,
                JumpRow {
                    entry_ix: *entry_ix,
                    turn: *turn,
                    label,
                    highlights,
                },
            ))
        })
        .collect();
    // Stable: equal scores keep the newest-first order of the iteration above.
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored
        .into_iter()
        .take(MAX_ROWS)
        .map(|(_, row)| row)
        .collect()
}

#[cfg(test)]
#[path = "message_jump_logic_tests.rs"]
mod message_jump_logic_tests;
