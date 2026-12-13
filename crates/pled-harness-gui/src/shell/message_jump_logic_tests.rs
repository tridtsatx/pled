use super::*;

fn messages() -> Vec<(usize, usize, String)> {
    vec![
        (0, 1, "fix the parser".to_owned()),
        (
            2,
            2,
            "now the lexer\nwith a second line about tokens".to_owned(),
        ),
        (4, 3, "thanks".to_owned()),
    ]
}

#[test]
fn no_query_lists_newest_first_with_first_lines() {
    let rows = filter_rows(&messages(), "");
    assert_eq!(rows.iter().map(|r| r.turn).collect::<Vec<_>>(), [3, 2, 1]);
    assert_eq!(rows[1].label, "now the lexer");
    assert!(rows.iter().all(|r| r.highlights.is_empty()));
}

#[test]
fn a_query_filters_ranks_and_highlights_the_whole_word() {
    let rows = filter_rows(&messages(), "lexer");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry_ix, 2);
    assert_eq!(rows[0].highlights, vec![8..13]);
    assert!(filter_rows(&messages(), "zzz").is_empty());
}

#[test]
fn a_match_beyond_the_first_line_still_lists_the_message_after_better_ones() {
    let rows = filter_rows(&messages(), "tokens");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].turn, 2);
    assert!(
        rows[0].highlights.is_empty(),
        "the label has nothing to underline"
    );
}

#[test]
fn the_list_is_capped_to_the_newest_messages() {
    let many: Vec<(usize, usize, String)> = (0..MAX_ROWS + 50)
        .map(|i| (i, i, format!("m{i}")))
        .collect();
    let rows = filter_rows(&many, "");
    assert_eq!(rows.len(), MAX_ROWS);
    assert_eq!(rows[0].entry_ix, MAX_ROWS + 49);
}
