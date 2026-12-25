use super::strip_ansi;

#[test]
fn removes_csi_osc_and_charset_sequences() {
    let input = "\u{1b}[31mPASSED\u{1b}[0m \u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7} \u{1b}(Bplain\u{1b}[K!";
    assert_eq!(strip_ansi(input), "PASSED link plain!");
}

#[test]
fn osc_terminated_by_string_terminator() {
    assert_eq!(strip_ansi("a\u{1b}]0;title\u{1b}\\b"), "ab");
}

#[test]
fn plain_text_is_unchanged() {
    assert_eq!(strip_ansi("hello\nworld\n"), "hello\nworld\n");
    assert_eq!(strip_ansi(""), "");
}

#[test]
fn crlf_becomes_lf() {
    assert_eq!(strip_ansi("a\r\nb\r\n"), "a\nb\n");
}

#[test]
fn progress_bar_redraws_keep_last_frame() {
    assert_eq!(strip_ansi("10%\r50%\r100%\ndone"), "100%\ndone");
}

#[test]
fn trailing_carriage_return_slice_is_skipped() {
    assert_eq!(strip_ansi("work\rfinal\r"), "final");
}

#[test]
fn preserves_utf8_after_escape() {
    assert_eq!(strip_ansi("\u{1b}[1mпривет ✓\u{1b}[0m"), "привет ✓");
    // A lone trailing ESC and an ESC before a multi-byte char never split it.
    assert_eq!(strip_ansi("x\u{1b}"), "x");
    assert_eq!(strip_ansi("\u{1b}é"), "");
}
