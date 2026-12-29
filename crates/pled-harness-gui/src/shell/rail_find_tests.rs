use gpui::{Bounds, point, px, size};

use super::*;

#[test]
fn open_close_reset_and_active_needle_gate_highlighting() {
    let mut state = RailFindState::new();
    assert!(!state.is_open());
    assert_eq!(state.active_needle(), None);
    assert!(state.to_highlight().is_none());

    state.set_query("Foo");
    assert_eq!(
        state.active_needle(),
        None,
        "closed find keeps highlighting off"
    );

    state.open();
    assert!(state.is_open());
    assert_eq!(state.active_needle(), Some("foo"));
    assert!(state.to_highlight().is_some());

    state.recompute_in_texts(["foo bar foo"]);
    assert_eq!(state.match_count(), 2);
    assert_eq!(state.active_index(), Some(0));
    assert!(state.pending_scroll());

    state.close();
    assert!(!state.is_open());
    assert_eq!(state.query(), "");
    assert_eq!(state.match_count(), 0);
    assert_eq!(state.active_index(), None);
    assert!(!state.pending_scroll());
    assert!(state.to_highlight().is_none());
}

#[test]
fn case_insensitive_ascii_and_unicode_matches() {
    assert_eq!(
        RailFindState::matches_in_text("ab AB aB", "ab"),
        vec![0..2, 3..5, 6..8]
    );
    assert_eq!(
        RailFindState::matches_in_text("aaaa", "aa"),
        vec![0..2, 2..4],
        "non-overlapping matches"
    );
    assert_eq!(
        RailFindState::matches_in_text("hello", ""),
        Vec::<std::ops::Range<usize>>::new()
    );

    let cyr = "Привет, ПРИВЕТ!";
    let ranges = RailFindState::matches_in_text(cyr, "привет");
    let slices: Vec<&str> = ranges.into_iter().map(|r| &cyr[r]).collect();
    assert_eq!(slices, vec!["Привет", "ПРИВЕТ"]);

    // Expanding lowercase char (`İ` -> `i\u{307}`) must stay on valid UTF-8 boundaries.
    let turkish = "İstanbul İZMİR";
    let t_ranges = RailFindState::matches_in_text(turkish, "i\u{307}stanbul");
    assert_eq!(t_ranges.len(), 1);
    assert_eq!(&turkish[t_ranges[0].clone()], "İstanbul");
}

#[test]
fn next_and_prev_wrap_around_and_arm_scroll() {
    let mut state = RailFindState::new();
    state.open();
    state.set_query("hit");
    state.recompute_in_texts(["hit one", "no match", "hit two hit"]);
    assert_eq!(state.match_count(), 3);
    assert_eq!(state.active_index(), Some(0));
    assert_eq!(state.counter_label(), "1 / 3");
    assert!(state.take_pending_scroll());
    assert!(!state.pending_scroll());

    assert_eq!(state.next(), Some(1));
    assert_eq!(state.counter_label(), "2 / 3");
    assert!(state.take_pending_scroll());

    assert_eq!(state.next(), Some(2));
    assert_eq!(state.next(), Some(0), "wraps forward");
    assert_eq!(state.prev(), Some(2), "wraps backward");
    assert_eq!(state.active_match().map(|m| m.section), Some(2));
    assert!(state.pending_scroll());
}

#[test]
fn caps_matches_at_limit_and_reports_truncated() {
    let mut state = RailFindState::new();
    state.open();
    state.set_query("a");
    let big = "a".repeat(MAX_FIND_MATCHES + 50);
    state.recompute_in_texts([big.as_str()]);
    assert_eq!(state.match_count(), MAX_FIND_MATCHES);
    assert!(state.is_truncated());
    assert_eq!(state.counter_label(), format!("1 / {MAX_FIND_MATCHES}+"));
}

#[test]
fn counter_label_handles_empty_and_zero_matches() {
    let mut state = RailFindState::new();
    state.open();
    assert_eq!(state.counter_label(), "");
    state.set_query("missing");
    state.recompute_in_texts(["nothing here"]);
    assert_eq!(state.counter_label(), "0 / 0");
    assert_eq!(state.next(), None);
    assert_eq!(state.prev(), None);
}

#[test]
fn scroll_offset_to_reveal_skips_visible_and_clamps_out_of_view() {
    let viewport = Bounds::new(point(px(0.0), px(100.0)), size(px(300.0), px(400.0)));
    let visible = Bounds::new(point(px(0.0), px(200.0)), size(px(200.0), px(20.0)));
    assert_eq!(
        scroll_offset_to_reveal(viewport, visible, px(-50.0), px(1000.0)),
        None
    );

    let below = Bounds::new(point(px(0.0), px(700.0)), size(px(200.0), px(20.0)));
    let scrolled =
        scroll_offset_to_reveal(viewport, below, px(0.0), px(1000.0)).expect("should scroll down");
    assert!(f32::from(scrolled) < 0.0 && f32::from(scrolled) >= -1000.0);

    // Clamps to top (`0.0`).
    let above = Bounds::new(point(px(0.0), px(-400.0)), size(px(200.0), px(20.0)));
    assert_eq!(
        scroll_offset_to_reveal(viewport, above, px(-10.0), px(1000.0)),
        Some(px(0.0))
    );
}

#[test]
fn key_routing_closes_find_before_rail() {
    assert_eq!(
        handle_rail_find_key(false, "f", false, true),
        RailFindKeyAction::Open
    );
    assert_eq!(
        handle_rail_find_key(false, "escape", false, false),
        RailFindKeyAction::Ignore
    );
    assert_eq!(
        handle_rail_find_key(true, "escape", false, false),
        RailFindKeyAction::Close
    );
    assert_eq!(
        handle_rail_find_key(true, "enter", false, false),
        RailFindKeyAction::Next
    );
    assert_eq!(
        handle_rail_find_key(true, "enter", true, false),
        RailFindKeyAction::Prev
    );
}
