use super::*;

#[test]
fn fuzzy_match_ranges_coalesces_adjacent_runs_and_preserves_utf8_boundaries() {
    let (score, ranges) = fuzzy_match_ranges("cp", "Compact now").expect("match");
    assert!(score > 0);
    // 'C' at 0..1, 'p' at 3..4
    assert_eq!(ranges, vec![0..1, 3..4]);

    let (_, merged) = fuzzy_match_ranges("comp", "Compact now").expect("match");
    assert_eq!(merged, vec![0..4]);

    // Case-insensitive match with multibyte UTF-8 characters ('f' 2..3 + 'é' 3..5 coalesce, skipping '_' at 5..6).
    let hay = "Café_mode";
    let (_, utf8_ranges) = fuzzy_match_ranges("fém", hay).expect("utf8 match");
    for r in &utf8_ranges {
        assert!(hay.is_char_boundary(r.start));
        assert!(hay.is_char_boundary(r.end));
    }
    assert_eq!(utf8_ranges, vec![2..5, 6..7]);
}

#[test]
fn fuzzy_match_ranges_returns_empty_ranges_for_blank_query() {
    assert_eq!(fuzzy_match_ranges("   ", "hello"), Some((0, Vec::new())));
    assert_eq!(fuzzy_match_ranges("zzz", "hello"), None);
}

#[test]
fn format_age_ago_formats_buckets_cleanly() {
    let now = 10_000_000_000;
    assert_eq!(format_age_ago(0, now), "—");
    assert_eq!(format_age_ago(now - 10_000, now), "now");
    assert_eq!(format_age_ago(now - 180_000, now), "3m");
    assert_eq!(format_age_ago(now - 7_200_000, now), "2h");
    assert_eq!(format_age_ago(now - 90_000_000, now), "yesterday");
    assert_eq!(format_age_ago(now - 3 * 86_400_000, now), "3d");
}

#[test]
fn whole_word_is_highlighted_not_the_greedy_letters() {
    // "n" of "Gemini" is NOT picked: the whole word "Neon" (bytes 9..13) is.
    let (_, ranges) = fuzzy_match_ranges("neon", "Gemini 4 Neon").expect("match");
    assert_eq!(ranges, vec![9..13]);
    // No shift on a parenthesised word.
    let text = "Orchestrator (Neon)";
    let (_, ranges) = fuzzy_match_ranges("neon", text).expect("match");
    assert_eq!(ranges, vec![14..18]);
    assert_eq!(&text[ranges[0].clone()], "Neon");
}

#[test]
fn cyrillic_highlights_are_byte_ranges_of_the_right_chars() {
    let text = "Оркестратор (Нео)";
    let (_, ranges) = fuzzy_match_ranges("нео", text).expect("match");
    assert_eq!(ranges.len(), 1);
    assert_eq!(&text[ranges[0].clone()], "Нео");
}
