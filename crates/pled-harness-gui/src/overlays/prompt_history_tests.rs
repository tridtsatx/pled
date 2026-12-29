use super::{
    MAX_PROMPT_HISTORY_ENTRIES, MAX_PROMPT_HISTORY_ENTRY_BYTES, MAX_PROMPT_HISTORY_RESULTS,
    collapse_preview, filter_history_entries, normalize_history_entries, step_history_selection,
};

fn assert_valid_highlights(text: &str, ranges: &[std::ops::Range<usize>]) {
    let mut prev_end = 0usize;
    for r in ranges {
        assert!(r.start < r.end, "empty range {r:?} in {text:?}");
        assert!(
            r.end <= text.len(),
            "range {r:?} out of bounds for {text:?}"
        );
        assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        assert!(r.start >= prev_end, "overlapping range {r:?}");
        prev_end = r.end;
    }
}

#[test]
fn empty_query_preserves_recency_order_and_respects_limit() {
    let entries = vec![
        "newest prompt".to_owned(),
        "second prompt".to_owned(),
        "oldest prompt".to_owned(),
    ];
    let ranked = filter_history_entries(&entries, "   ", 2);
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0].entry_index, 0);
    assert_eq!(ranked[1].entry_index, 1);
    assert_eq!(ranked[0].score, 0);
    assert!(ranked[0].highlights.is_empty());
    assert!(filter_history_entries(&entries, "", 0).is_empty());
}

#[test]
fn fuzzy_matching_ranks_stronger_hits_first_and_breaks_ties_by_recency() {
    let entries = vec![
        "refactor parser module error handling".to_owned(),
        "fix login bug".to_owned(),
        "r e f a c t o r   p a r s e r".to_owned(),
        "refactor parser".to_owned(),
    ];
    let hits = filter_history_entries(&entries, "refactor parser", MAX_PROMPT_HISTORY_RESULTS);
    assert!(hits.len() >= 2);
    // Exact prefix matches share top score (newer index 0 breaks tie ahead of index 3)
    // and outrank the widely spaced match.
    assert_eq!(hits[0].entry_index, 0);
    assert_eq!(hits[1].entry_index, 3);
    assert_eq!(hits[0].score, hits[1].score);
    if let Some(spaced) = hits.iter().find(|h| h.entry_index == 2) {
        assert!(hits[0].score > spaced.score);
    }
    for hit in &hits {
        assert_valid_highlights(&hit.preview, &hit.highlights);
    }

    // Identical matches break ties by smaller entry_index (newer first).
    let ties = vec![
        "check cargo clippy".to_owned(),
        "check cargo clippy".to_owned(),
    ];
    let tie_hits = filter_history_entries(&ties, "clippy", 10);
    assert_eq!(tie_hits.len(), 2);
    assert_eq!(tie_hits[0].entry_index, 0);
    assert_eq!(tie_hits[1].entry_index, 1);
}

#[test]
fn utf8_highlights_stay_on_char_boundaries_and_collapse_multiline_preview() {
    let multiline = "Исправить   ошибку\n\tв модуле   парсера\nи добавить тесты";
    let preview = collapse_preview(multiline);
    assert_eq!(
        preview,
        "Исправить ошибку в модуле парсера и добавить тесты"
    );

    let entries = vec![multiline.to_owned()];
    let hits = filter_history_entries(&entries, "парс", 10);
    assert_eq!(hits.len(), 1);
    assert_valid_highlights(&hits[0].preview, &hits[0].highlights);
    assert!(!hits[0].highlights.is_empty());
}

#[test]
fn keyboard_navigation_wraps_and_handles_empty_list() {
    assert_eq!(step_history_selection(0, 0, 1), 0);
    assert_eq!(step_history_selection(0, 0, -1), 0);
    assert_eq!(step_history_selection(0, 4, -1), 3);
    assert_eq!(step_history_selection(3, 4, 1), 0);
    assert_eq!(step_history_selection(1, 4, 1), 2);
    assert_eq!(step_history_selection(99, 4, 0), 3);
}

#[test]
fn normalize_dedups_drops_blank_and_oversized_and_enforces_cap() {
    let mut raw = vec![
        "  ".to_owned(),
        "x".repeat(MAX_PROMPT_HISTORY_ENTRY_BYTES + 1),
        "first".to_owned(),
        "second".to_owned(),
        "first".to_owned(),
    ];
    for i in 0..(MAX_PROMPT_HISTORY_ENTRIES + 50) {
        raw.push(format!("prompt-{i}"));
    }
    let normalized = normalize_history_entries(raw);
    assert_eq!(normalized.len(), MAX_PROMPT_HISTORY_ENTRIES);
    assert_eq!(normalized[0], "first");
    assert_eq!(normalized[1], "second");
    // Duplicate "first" was removed, so the third slot is prompt-0.
    assert_eq!(normalized[2], "prompt-0");
}

#[test]
fn handles_max_entries_of_max_size_without_panicking_or_overflowing_results() {
    let filler = "alpha beta gamma delta ".repeat(340); // ~7.8 KiB (< 8 KiB)
    let mut entries = Vec::with_capacity(MAX_PROMPT_HISTORY_ENTRIES);
    for i in 0..MAX_PROMPT_HISTORY_ENTRIES {
        if i == 1500 {
            entries.push(format!("needle_unique_token {filler}"));
        } else {
            entries.push(format!("entry-{i} {filler}"));
        }
    }
    let hits = filter_history_entries(&entries, "needle_unique_token", MAX_PROMPT_HISTORY_RESULTS);
    assert!(!hits.is_empty());
    assert_eq!(hits[0].entry_index, 1500);
    assert!(hits.len() <= MAX_PROMPT_HISTORY_RESULTS);
    assert_valid_highlights(&hits[0].preview, &hits[0].highlights);
}
