use gpui::{Hsla, font};

use super::buffer::{EditGroup, TextBuffer, clamp_char_boundary};
use super::geometry::{
    RowSelectionSpan, VisualSubRow, build_text_runs, clamp_auto_height, scroll_x_for_cursor,
    scroll_y_for_cursor, selection_spans_for_rows, vertical_row_step, visual_row_for_offset,
};

#[test]
fn single_line_vs_multiline_sanitization_and_max_chars() {
    let mut single = TextBuffer::new(false);
    single.set_text("hello\r\nworld\n!");
    assert_eq!(single.text(), "hello  world !");

    let mut multi = TextBuffer::new(true);
    multi.set_text("line1\r\nline2\rline3");
    assert_eq!(multi.text(), "line1\nline2\nline3");

    let mut capped = TextBuffer::new(false);
    capped.set_max_chars(Some(5));
    capped.replace_range(0..0, "привет мир", Some(EditGroup::Other));
    assert_eq!(capped.text(), "приве");
    capped.replace_range(capped.len()..capped.len(), "🚀", Some(EditGroup::Other));
    assert_eq!(capped.text(), "приве");
}

#[test]
fn utf16_roundtrip_handles_emoji_and_cyrillic() {
    let mut buf = TextBuffer::new(true);
    buf.set_text("a🚀привет\nb");
    // 'a' = 1 u8 / 1 u16; '🚀' = 4 u8 / 2 u16; "привет" = 12 u8 / 6 u16; '\n' = 1/1; 'b' = 1/1
    assert_eq!(buf.len_utf16(), 11);
    assert_eq!(buf.offset_to_utf16(0), 0);
    assert_eq!(buf.offset_to_utf16(1), 1);
    assert_eq!(buf.offset_to_utf16(5), 3);
    assert_eq!(buf.offset_from_utf16(3), 5);
    assert_eq!(buf.offset_from_utf16(9), 17);
    assert_eq!(clamp_char_boundary(buf.text(), 3), 1);
}

#[test]
fn selection_reversal_and_ime_marked_range() {
    let mut buf = TextBuffer::new(true);
    buf.set_text("abcdef");
    buf.move_to(4);
    buf.select_to(1);
    assert_eq!(buf.selected_range(), 1..4);
    assert!(buf.selection_reversed());
    assert_eq!(buf.cursor_offset(), 1);

    buf.select_to(5);
    assert_eq!(buf.selected_range(), 4..5);
    assert!(!buf.selection_reversed());
    assert_eq!(buf.cursor_offset(), 5);

    buf.replace_and_mark_range(4..5, "日本語", Some(1..2));
    assert_eq!(buf.text(), "abcd日本語f");
    assert_eq!(buf.marked_range(), Some(4..13));
    assert_eq!(buf.selected_range(), 7..10);

    buf.unmark_text();
    assert_eq!(buf.marked_range(), None);
}

#[test]
fn word_boundaries_handle_identifiers_paths_and_newlines() {
    let mut buf = TextBuffer::new(true);
    buf.set_text("foo_bar  baz/qux\nnext");
    let end = buf.len();
    assert_eq!(buf.previous_word_boundary(end), 17); // "next"
    assert_eq!(buf.previous_word_boundary(17), 16); // cross '\n'
    assert_eq!(buf.previous_word_boundary(16), 13); // "qux"
    assert_eq!(buf.previous_word_boundary(13), 12); // "/"
    assert_eq!(buf.previous_word_boundary(12), 9); // "baz"
    assert_eq!(buf.previous_word_boundary(9), 0); // skip spaces + "foo_bar"

    assert_eq!(buf.next_word_boundary(0), 7); // "foo_bar"
    assert_eq!(buf.next_word_boundary(7), 12); // spaces + "baz"
    assert_eq!(buf.next_word_boundary(12), 13); // "/"
    assert_eq!(buf.next_word_boundary(13), 16); // "qux"
    assert_eq!(buf.next_word_boundary(16), 17); // '\n'
    assert_eq!(buf.next_word_boundary(17), end); // "next"
}

#[test]
fn logical_line_navigation_preserves_sticky_goal_column() {
    let mut buf = TextBuffer::new(true);
    buf.set_text("abcdef\nhi\n123456");
    // Start at column 5 of line 2 ('6', byte 15).
    let (up1, goal1) = buf.logical_line_up(15, None);
    assert_eq!(goal1, 5);
    assert_eq!(up1, 9); // clamped to end of "hi"

    let (up2, goal2) = buf.logical_line_up(up1, Some(goal1));
    assert_eq!(goal2, 5);
    assert_eq!(up2, 5); // restored to col 5 on "abcdef"

    let (down1, goal3) = buf.logical_line_down(up2, Some(goal2));
    assert_eq!(goal3, 5);
    assert_eq!(down1, 9);

    let (down2, _) = buf.logical_line_down(down1, Some(goal3));
    assert_eq!(down2, 15);

    assert_eq!(buf.line_start(8), 7);
    assert_eq!(buf.line_end(8), 9);
}

#[test]
fn undo_redo_ring_coalesces_typing_and_enforces_entry_and_byte_caps() {
    let mut buf = TextBuffer::new(true);
    // Typing "abc" coalesces into a single undo step; space starts a new step.
    for ch in ["a", "b", "c"] {
        let end = buf.len();
        buf.replace_range(end..end, ch, Some(EditGroup::InsertChar));
    }
    assert_eq!(buf.undo_len(), 1);
    let end = buf.len();
    buf.replace_range(end..end, " ", Some(EditGroup::InsertChar));
    assert_eq!(buf.undo_len(), 2);

    assert!(buf.undo());
    assert_eq!(buf.text(), "abc");
    assert!(buf.undo());
    assert_eq!(buf.text(), "");
    assert!(!buf.undo());

    assert!(buf.redo());
    assert_eq!(buf.text(), "abc");
    // New edit clears redo stack.
    buf.replace_range(3..3, "!", Some(EditGroup::Other));
    assert_eq!(buf.redo_len(), 0);

    // Entry cap enforcement.
    let mut capped = TextBuffer::new(true);
    capped.set_undo_limits(4, 64 * 1024);
    for i in 0..10 {
        let end = capped.len();
        capped.replace_range(end..end, &format!("{i}"), Some(EditGroup::Other));
    }
    assert_eq!(capped.undo_len(), 4);
    let mut undo_steps = 0;
    while capped.undo() {
        undo_steps += 1;
    }
    assert_eq!(undo_steps, 4);
    assert_eq!(capped.text(), "012345");

    // Byte cap enforcement drops older large snapshots while keeping at least the newest.
    let mut byte_capped = TextBuffer::new(true);
    byte_capped.set_undo_limits(64, 300);
    let chunk = "x".repeat(120);
    for _ in 0..6 {
        let end = byte_capped.len();
        byte_capped.replace_range(end..end, &chunk, Some(EditGroup::Other));
    }
    assert!(byte_capped.undo_len() < 6);
    assert!(byte_capped.undo_len() >= 1);
}

#[test]
fn visual_row_wrap_mapping_stepping_and_selection_spans() {
    // Models "hello world\n\nfoo" with line 0 soft-wrapped at byte 6 ("hello " / "world"),
    // line 1 empty (12..12), line 2 "foo" (13..16).
    let rows = vec![
        VisualSubRow {
            line_ix: 0,
            byte_start: 0,
            byte_end: 6,
            start_x: 0.0,
            end_x: 42.0,
            top: 0.0,
            height: 21.0,
            soft_wrapped: true,
        },
        VisualSubRow {
            line_ix: 0,
            byte_start: 6,
            byte_end: 11,
            start_x: 42.0,
            end_x: 78.0,
            top: 21.0,
            height: 21.0,
            soft_wrapped: false,
        },
        VisualSubRow {
            line_ix: 1,
            byte_start: 12,
            byte_end: 12,
            start_x: 0.0,
            end_x: 0.0,
            top: 42.0,
            height: 21.0,
            soft_wrapped: false,
        },
        VisualSubRow {
            line_ix: 2,
            byte_start: 13,
            byte_end: 16,
            start_x: 0.0,
            end_x: 24.0,
            top: 63.0,
            height: 21.0,
            soft_wrapped: false,
        },
    ];

    // Soft-wrap boundary 6 maps to sub-row 1 (downstream), hard end 11 maps to sub-row 1.
    assert_eq!(visual_row_for_offset(&rows, 0), Some(0));
    assert_eq!(visual_row_for_offset(&rows, 5), Some(0));
    assert_eq!(visual_row_for_offset(&rows, 6), Some(1));
    assert_eq!(visual_row_for_offset(&rows, 11), Some(1));
    assert_eq!(visual_row_for_offset(&rows, 12), Some(2));
    assert_eq!(visual_row_for_offset(&rows, 13), Some(3));
    assert_eq!(visual_row_for_offset(&rows, 16), Some(3));

    assert_eq!(vertical_row_step(&rows, 0, -1), None);
    assert_eq!(vertical_row_step(&rows, 0, 1), Some(1));
    assert_eq!(vertical_row_step(&rows, 2, 1), Some(3));
    assert_eq!(vertical_row_step(&rows, 3, 1), None);

    let spans = selection_spans_for_rows(&rows, 3..15);
    assert_eq!(
        spans,
        vec![
            RowSelectionSpan {
                row_ix: 0,
                byte_start: 3,
                byte_end: 6,
                includes_newline: false,
            },
            RowSelectionSpan {
                row_ix: 1,
                byte_start: 6,
                byte_end: 11,
                includes_newline: true,
            },
            RowSelectionSpan {
                row_ix: 2,
                byte_start: 12,
                byte_end: 12,
                includes_newline: true,
            },
            RowSelectionSpan {
                row_ix: 3,
                byte_start: 13,
                byte_end: 15,
                includes_newline: false,
            },
        ]
    );
}

#[test]
fn auto_height_and_scroll_math_clamp_cleanly() {
    assert_eq!(clamp_auto_height(10.0, 21.0, 240.0), 21.0);
    assert_eq!(clamp_auto_height(84.0, 21.0, 240.0), 84.0);
    assert_eq!(clamp_auto_height(500.0, 21.0, 240.0), 240.0);

    // Cursor below viewport scrolls down just enough to reveal cursor_bottom.
    assert_eq!(scroll_y_for_cursor(0.0, 250.0, 271.0, 240.0, 420.0), 31.0);
    // Cursor above viewport scrolls up to cursor_top.
    assert_eq!(scroll_y_for_cursor(100.0, 42.0, 63.0, 240.0, 420.0), 42.0);
    // Content fits inside viewport -> always 0.
    assert_eq!(scroll_y_for_cursor(50.0, 21.0, 42.0, 240.0, 100.0), 0.0);

    // Single-line horizontal scroll follows cursor with 2px right margin.
    assert_eq!(scroll_x_for_cursor(0.0, 120.0, 100.0), 22.0);
    assert_eq!(scroll_x_for_cursor(40.0, 10.0, 100.0), 10.0);
    assert_eq!(scroll_x_for_cursor(20.0, 60.0, 100.0), 20.0);
}

#[test]
fn build_text_runs_snaps_marked_range_to_utf8_char_boundaries() {
    let text = "привет🚀мир";
    // Pass mid-codepoint byte offsets (1 is inside 'п', 13 is inside '🚀').
    let runs = build_text_runs(
        text,
        false,
        Some(&(1..13)),
        font("monospace"),
        Hsla::black(),
    );

    let mut cursor = 0usize;
    for run in &runs {
        cursor += run.len;
        assert!(
            text.is_char_boundary(cursor),
            "run ended at non-char boundary {cursor} in {text:?}"
        );
    }
    assert_eq!(cursor, text.len());

    // Out-of-bounds marked range also stays within text.len() and char boundaries.
    let oob_runs = build_text_runs(
        text,
        false,
        Some(&(5..999)),
        font("monospace"),
        Hsla::black(),
    );
    let mut oob_cursor = 0usize;
    for run in &oob_runs {
        oob_cursor += run.len;
        assert!(text.is_char_boundary(oob_cursor));
    }
    assert_eq!(oob_cursor, text.len());
}
