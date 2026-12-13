use std::collections::VecDeque;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;

use pled_harness_render::{ColorMode, RenderOptions, Theme};

use super::*;

fn history(entries: &[&str]) -> VecDeque<String> {
    entries.iter().map(|s| s.to_string()).collect()
}

fn labels(search: &HistorySearch) -> Vec<&str> {
    search.visible().map(|h| h.label.as_str()).collect()
}

#[test]
fn empty_query_lists_newest_first_with_kind_counts() {
    let h = history(&["fix the test", "!cargo test", "explain\nthis"]);
    let search = HistorySearch::open(&h, None);
    assert_eq!(
        labels(&search),
        ["explain this", "cargo test", "fix the test"]
    );
    assert_eq!(search.count(Kind::Prompt), 2);
    assert_eq!(search.count(Kind::Bash), 1);
    assert_eq!(search.selected_hit().map(|h| h.index), Some(2));
    assert_eq!(search.selected_hit().map(|h| h.lines), Some(2));
}

#[test]
fn query_ranks_by_score_then_recency_and_highlights() {
    let h = history(&["cargo test old", "unrelated", "!cargo test", "card"]);
    let mut search = HistorySearch::open(&h, None);
    search.push_str("cargo test");
    // Both full matches score alike: the newer one leads.
    assert_eq!(labels(&search)[..2], ["cargo test", "cargo test old"]);
    assert!(!labels(&search).contains(&"unrelated"));
    let top = search.selected_hit().unwrap();
    assert_eq!(
        top.highlights,
        (0..10).filter(|i| *i != 5).collect::<Vec<_>>()
    );
    search.clear();
    assert_eq!(search.visible_len(), 4);
}

#[test]
fn tab_filters_by_kind_and_skips_empty_kinds() {
    let h = history(&["a prompt", "another"]);
    let mut search = HistorySearch::open(&h, None);
    search.cycle_kind(1);
    assert_eq!(search.kind(), Some(Kind::Prompt));
    // No bash entries: the ring goes straight back to `all`.
    search.cycle_kind(1);
    assert_eq!(search.kind(), None);

    let h = history(&["a prompt", "!ls"]);
    let mut search = HistorySearch::open(&h, None);
    search.cycle_kind(-1);
    assert_eq!(search.kind(), Some(Kind::Bash));
    assert_eq!(labels(&search), ["ls"]);
    assert_eq!(search.total(), 1);
}

#[test]
fn move_clamps_and_scroll_follows() {
    let entries: Vec<String> = (0..20).map(|i| format!("p{i}")).collect();
    let h: VecDeque<String> = entries.into();
    let mut search = HistorySearch::open(&h, None);
    search.move_by(7, 5);
    assert_eq!((search.selected(), search.scroll()), (7, 3));
    search.move_by(100, 5);
    assert_eq!(search.selected(), 19);
    search.move_by(-100, 5);
    assert_eq!((search.selected(), search.scroll()), (0, 0));
}

#[test]
fn labels_are_capped_and_single_line() {
    let long = format!("a\tb\n{}", "x".repeat(LABEL_MAX_CHARS * 2));
    let search = HistorySearch::open(&history(&[&long]), None);
    let hit = search.selected_hit().unwrap();
    assert_eq!(hit.label.chars().count(), LABEL_MAX_CHARS);
    assert!(hit.label.starts_with("a b "));
}

fn render(search: &HistorySearch) -> String {
    let opts =
        RenderOptions::with_theme_color(100, false, Theme::truecolor(), ColorMode::Truecolor);
    let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
    term.draw(|f| {
        let area = crate::ui::search::area(Rect::new(0, 0, 100, 20), search.visible_len());
        draw(f, area, search, &opts);
    })
    .unwrap();
    let buf = term.backend().buffer().clone();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn draws_the_search_box_with_history_rows() {
    let h = history(&["fix the test", "!cargo test"]);
    let search = HistorySearch::open(&h, Some("ctrl+r".into()));
    let screen = render(&search);
    assert!(screen.contains("History"), "{screen}");
    assert!(screen.contains("ctrl+r"), "{screen}");
    assert!(screen.contains("2 results"), "{screen}");
    assert!(screen.contains("prompts 1"), "{screen}");
    assert!(screen.contains("$ cargo test"), "{screen}");
    assert!(screen.contains("▸ fix the test"), "{screen}");
    assert!(screen.contains("enter puts it in the prompt"), "{screen}");
    assert!(screen.contains("ctrl+r older"), "{screen}");
}

#[test]
fn draws_the_empty_states() {
    let empty = HistorySearch::open(&VecDeque::new(), None);
    assert!(render(&empty).contains("no history yet"));
    let mut search = HistorySearch::open(&history(&["abc"]), None);
    search.push_str("zzz");
    assert!(render(&search).contains("no matches"));
}
