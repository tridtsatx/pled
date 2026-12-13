use super::*;
use pled_harness_render::syntax::TokenKind;

#[test]
fn lex_code_lines_preserves_crlf_trim_and_multiline_state() {
    let sample = "/* block\r\ncomment */\r\nfn answer() -> u32 {\r\n    42\r\n}\r\n";
    let lines = lex_code_lines(sample, Some(Lang::Rust), None, 10);

    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0].line_number, 10);
    assert_eq!(lines[0].text, "/* block");
    assert_eq!(lines[1].text, "comment */");
    assert_eq!(lines[4].line_number, 14);

    assert!(
        lines[1]
            .tokens
            .iter()
            .any(|t| t.kind == Some(TokenKind::Comment))
    );
    assert!(
        lines[2]
            .tokens
            .iter()
            .any(|t| t.kind == Some(TokenKind::Keyword) && &lines[2].text[t.range.clone()] == "fn")
    );
    assert!(
        lines[3]
            .tokens
            .iter()
            .any(|t| t.kind == Some(TokenKind::Number) && &lines[3].text[t.range.clone()] == "42")
    );
}

#[test]
fn lex_code_lines_handles_empty_input_and_unknown_language() {
    let empty = lex_code_lines("", None, Some("plain.txt"), 1);
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].text, "");
    assert!(empty[0].tokens.is_empty());

    let plain = lex_code_lines("hello world", None, Some("notes.txt"), 5);
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].line_number, 5);
    assert!(plain[0].tokens.is_empty());
}

#[test]
fn line_syntax_highlights_produce_sorted_non_overlapping_ranges() {
    let theme = Theme::dark();
    let sample = "let total = 123;";
    let lines = lex_code_lines(sample, Some(Lang::Rust), None, 1);
    let hl = line_syntax_highlights(lines[0].text.len(), &lines[0].tokens, &theme);

    assert!(!hl.is_empty());
    let mut prev_end = 0;
    for (range, style) in &hl {
        assert!(range.start >= prev_end);
        assert!(range.start < range.end);
        assert!(range.end <= lines[0].text.len());
        assert!(style.color.is_some());
        prev_end = range.end;
    }

    assert_eq!(hl[0].1.color, Some(theme.syntax_color(TokenKind::Keyword)));
}

fn has_token(line: &LexedLine<'_>, kind: TokenKind, text: &str) -> bool {
    line.tokens
        .iter()
        .any(|t| t.kind == Some(kind) && &line.text[t.range.clone()] == text)
}

#[test]
fn html_script_and_style_bodies_are_highlighted_as_javascript_and_css() {
    let html =
        "<style>\n  a { color: #fff; }\n</style>\n<script>\n  const n = 42; // c\n</script>\n";
    let lines = lex_code_lines(html, None, Some("page.html"), 1);

    assert!(has_token(&lines[1], TokenKind::Function, "color"));
    assert!(has_token(&lines[1], TokenKind::Number, "#fff"));
    assert!(has_token(&lines[4], TokenKind::Keyword, "const"));
    assert!(has_token(&lines[4], TokenKind::Number, "42"));
    assert!(has_token(&lines[4], TokenKind::Comment, "// c"));
}

#[test]
fn html_slice_from_inside_a_script_or_style_body_is_highlighted() {
    // A file page, edit or hunk that starts after the opening tag.
    let script = lex_code_lines("  let a = 1;\n</script>\n", None, Some("a.html"), 1);
    assert!(has_token(&script[0], TokenKind::Keyword, "let"));

    let style = lex_code_lines("a { color: red; }\n</style>", None, Some("a.vue"), 1);
    assert!(has_token(&style[0], TokenKind::Function, "color"));

    // A slice with no tag at all is sniffed.
    let bare = lex_code_lines("function f() {\n  return 1;\n}", None, Some("a.html"), 1);
    assert!(has_token(&bare[0], TokenKind::Keyword, "function"));
}
