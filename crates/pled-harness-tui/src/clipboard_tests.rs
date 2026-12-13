use super::*;

#[test]
fn test_clipboard_base64_encode() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
    assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
    assert_eq!(base64_encode(b"hello world"), "aGVsbG8gd29ybGQ=");
}

#[test]
fn test_clipboard_osc52_sequence_bytes_known_string() {
    let bytes = osc52_sequence("hello", false);
    // Base64 of "hello" is "aGVsbG8="
    assert_eq!(bytes, b"\x1b]52;c;aGVsbG8=\x07");
}

#[test]
fn test_clipboard_osc52_sequence_tmux() {
    let bytes = osc52_sequence("hello", true);
    // Wrapped in tmux passthrough: \x1bPtmux;\x1b<seq>\x1b\
    assert_eq!(bytes, b"\x1bPtmux;\x1b\x1b]52;c;aGVsbG8=\x07\x1b\\");
}

#[test]
fn test_clipboard_remote_hint_text_is_the_english_message() {
    // The hint is Fluent text, not a constant of its own: assert it through the
    // message catalog so a reworded or untranslated string shows up here.
    let english = pled_harness_i18n::Localizer::builtin()
        .get("tui-clipboard-remote-hint", &[])
        .expect("tui-clipboard-remote-hint in en");
    assert!(english.contains("OSC52"), "{english}");
}
