use super::*;

#[test]
fn strip_ansi_removes_csi_osc_and_charset_sequences() {
    let input = "\x1b[1;32mPASSED\x1b[0m \x1b]8;;https://example.com\x07link\x1b]8;;\x07 \x1b(Bplain\x1b[38;2;227;168;87m!";
    assert_eq!(strip_ansi(input), "PASSED link plain!");
}

#[test]
fn strip_ansi_preserves_utf8_and_normalizes_carriage_returns() {
    let input = "   Compiling αβγ\r\n   \x1b[33mProgress 20%\rProgress 100%\x1b[0m\r\nDone — ✓\r";
    assert_eq!(
        strip_ansi(input),
        "   Compiling αβγ\nProgress 100%\nDone — ✓"
    );
}

#[test]
fn cap_output_respects_line_and_byte_limits() {
    let text = "line1\nline2\nline3\nline4\n";
    let by_lines = cap_output(text, 2, 1024);
    assert_eq!(by_lines.text, "line1\nline2");
    assert_eq!(by_lines.shown_lines, 2);
    assert_eq!(by_lines.total_lines, 4);
    assert!(by_lines.truncated);

    let by_bytes = cap_output(text, 100, 12);
    assert_eq!(by_bytes.text, "line1\nline2");
    assert_eq!(by_bytes.shown_lines, 2);
    assert!(by_bytes.truncated);

    let full = cap_output(text, 10, 1024);
    assert_eq!(full.text, "line1\nline2\nline3\nline4");
    assert!(!full.truncated);
}

#[test]
fn cap_output_cuts_single_overlong_utf8_line_safely() {
    let line = "🦀".repeat(50);
    let capped = cap_output(&line, 10, 15);
    assert!(capped.truncated);
    assert_eq!(capped.shown_lines, 1);
    assert_eq!(capped.text, "🦀🦀🦀");
    assert_eq!(capped.shown_bytes, 12);
}

#[test]
fn tail_lines_keeps_the_newest_lines() {
    assert_eq!(tail_lines("a\nb\nc", 2), "b\nc");
    assert_eq!(tail_lines("a\nb\nc\n", 2), "b\nc");
    assert_eq!(tail_lines("a\nb", 5), "a\nb");
    assert_eq!(tail_lines("a\n\nc", 2), "\nc");
    assert_eq!(tail_lines("only", 1), "only");
    assert_eq!(tail_lines("a\nb", 0), "");
    assert_eq!(tail_lines("", 3), "");
}
