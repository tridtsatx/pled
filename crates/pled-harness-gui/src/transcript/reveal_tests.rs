use super::*;

fn frames(set: &mut RevealSet, start: Instant, n: u32, text: &str) {
    for i in 1..=n {
        set.advance(start + REVEAL_FRAME * i, |_| Some(text));
    }
}

#[test]
fn text_without_a_cursor_shows_in_full() {
    let set = RevealSet::default();
    assert_eq!(set.visible(1, "hello"), "hello");
    assert!(!set.pending());
}

#[test]
fn a_new_stream_starts_hidden_and_catches_up_frame_by_frame() {
    let start = Instant::now();
    let text = "x".repeat(300);
    let mut set = RevealSet::default();
    set.observe(1, &text, true, start);
    assert_eq!(set.visible(1, &text), "");
    assert!(set.pending());

    let mut last = 0;
    for i in 1..=60 {
        set.advance(start + REVEAL_FRAME * i, |_| Some(&text));
        let shown = set.visible_len(1, &text);
        assert!(shown >= last, "the cursor never moves back");
        assert!(
            shown - last <= 32,
            "at most the 960 cps ceiling per 33 ms frame"
        );
        last = shown;
    }
    assert_eq!(last, 300, "caught up with everything received");
    assert!(!set.pending());
}

#[test]
fn reveal_keeps_up_with_text_that_keeps_arriving() {
    let start = Instant::now();
    let mut set = RevealSet::default();
    let mut text = String::new();
    // ~400 chars/s arriving, 30 frames per second, for ten seconds.
    for i in 1..=300u32 {
        text.push_str(&"y".repeat(13));
        let now = start + REVEAL_FRAME * i;
        set.observe(1, &text, true, now);
        set.advance(now, |_| Some(&text));
    }
    let lag = text.len() - set.visible_len(1, &text);
    assert!(lag < 200, "lag stays small while streaming, got {lag}");
}

#[test]
fn a_huge_burst_jumps_to_within_the_lag_cap() {
    let start = Instant::now();
    let text = "z".repeat(50_000);
    let mut set = RevealSet::default();
    set.observe(1, &text, true, start);
    assert_eq!(text.len() - set.visible_len(1, &text), MAX_LAG_BYTES);
}

#[test]
fn the_cursor_stays_on_char_boundaries() {
    let start = Instant::now();
    let text = "héllo wörld 😀 ".repeat(120);
    let mut set = RevealSet::default();
    set.observe(1, &text, true, start);
    for i in 1..=200 {
        set.advance(start + REVEAL_FRAME * i, |_| Some(&text));
        // Slicing would panic off a boundary.
        let _ = set.visible(1, &text);
    }
    assert_eq!(set.visible(1, &text), text);

    let cut = "a😀";
    let mut set = RevealSet::default();
    set.observe(2, cut, true, start);
    frames(&mut set, start, 3, cut);
    assert_eq!(set.visible(2, cut), cut);
}

#[test]
fn hidden_text_does_not_ask_for_frames() {
    let start = Instant::now();
    let text = "a".repeat(100);
    let mut set = RevealSet::default();
    set.observe(1, &text, false, start);
    assert!(!set.pending(), "a closed thought needs no timer");
    assert!(
        set.advance(start + REVEAL_FRAME, |_| Some(&text))
            .is_empty()
    );

    set.observe(1, &text, true, start + REVEAL_FRAME);
    assert!(set.pending(), "opening it starts the reveal");
}

#[test]
fn retain_drops_finished_streams_and_finish_all_shows_everything() {
    let start = Instant::now();
    let text = "b".repeat(100);
    let mut set = RevealSet::default();
    set.observe(1, &text, true, start);
    set.observe(2, &text, true, start);
    assert_eq!(set.finish_all().len(), 2);
    assert!(!set.pending());
    assert_eq!(set.visible(1, &text), text);

    let live: HashSet<u64> = [2].into_iter().collect();
    set.retain(&live);
    set.observe(2, "", true, start);
    assert_eq!(
        set.visible(1, "fresh"),
        "fresh",
        "a dropped id shows full text"
    );
}

#[test]
fn shrinking_text_clamps_the_cursor() {
    let start = Instant::now();
    let long = "c".repeat(100);
    let mut set = RevealSet::default();
    set.observe(1, &long, true, start);
    set.finish_all();
    set.observe(1, "short", true, start);
    assert_eq!(set.visible(1, "short"), "short");
}

#[test]
fn thinking_streams_only_for_the_single_active_streaming_thought() {
    let kind = TimelineEntryKind::Thinking {
        cell_id: 42,
        text: "weighing options".to_owned(),
        complete: false,
        duration_label: None,
        wait_label: None,
        ts_ms: 0,
    };
    assert_eq!(
        streaming_text(&kind, true, Some(42)),
        Some((42, "weighing options"))
    );
    assert_eq!(streaming_text(&kind, true, None), None);
    assert_eq!(streaming_text(&kind, true, Some(99)), None);
    assert_eq!(streaming_text(&kind, false, None), None);
}
