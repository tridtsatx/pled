use pled_harness_render::syntax::TokenKind;

use super::*;

fn numbered(n: usize) -> String {
    (0..n).map(|i| format!("line {i}\n")).collect()
}

fn texts(lines: &[PreviewLine]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

#[test]
fn only_the_newest_lines_are_kept() {
    let lines = preview_lines(&numbered(30), None);
    assert_eq!(lines.len(), STREAM_PREVIEW_LINES);
    assert_eq!(lines.first().map(|l| l.text.as_str()), Some("line 18"));
    assert_eq!(lines.last().map(|l| l.text.as_str()), Some("line 29"));
}

#[test]
fn a_partial_last_line_and_blank_lines_are_kept_as_they_stream() {
    assert_eq!(texts(&preview_lines("a\n\nb", None)), ["a", "", "b"]);
    assert_eq!(texts(&preview_lines("a\nb\n", None)), ["a", "b"]);
    assert!(preview_lines("", Some(Lang::Rust)).is_empty());
}

#[test]
fn an_unknown_language_leaves_the_lines_plain() {
    let lines = preview_lines("fn main() {}\n", None);
    assert_eq!(texts(&lines), ["fn main() {}"]);
    assert!(lines[0].tokens.is_empty());
}

#[test]
fn a_known_language_tokens_tile_each_visible_line() {
    let lines = preview_lines("fn main() {\n    let x = 1;\n}\n", Some(Lang::Rust));
    assert_eq!(lines.len(), 3);
    assert_eq!(
        lines[0].tokens.first().and_then(|t| t.kind),
        Some(TokenKind::Keyword)
    );
    for line in &lines {
        let covered: usize = line.tokens.iter().map(|t| t.range.len()).sum();
        assert_eq!(covered, line.text.len(), "tokens tile {:?}", line.text);
    }
}

#[test]
fn a_block_comment_opened_above_the_window_still_colours_it() {
    // The comment opens 30 lines up: inside the warm-up span, outside the 12 visible lines.
    let output = format!("/* open\n{}", numbered(30));
    let lines = preview_lines(&output, Some(Lang::Rust));
    assert_eq!(lines.len(), STREAM_PREVIEW_LINES);
    assert!(
        lines
            .iter()
            .all(|l| l.tokens.iter().all(|t| t.kind == Some(TokenKind::Comment))),
        "every visible line is inside the comment"
    );
}

#[test]
fn state_further_up_than_the_warm_up_is_dropped_and_the_work_stays_bounded() {
    let output = format!(
        "/* open\n{}",
        numbered(STREAM_PREVIEW_LINES + WARMUP_LINES + 5)
    );
    let lines = preview_lines(&output, Some(Lang::Rust));
    assert_eq!(lines.len(), STREAM_PREVIEW_LINES);
    assert!(
        lines
            .iter()
            .any(|l| l.tokens.iter().any(|t| t.kind != Some(TokenKind::Comment))),
        "the comment is out of reach, so the lines lex from a fresh state"
    );
}

#[test]
fn long_lines_are_clipped_and_cr_is_dropped() {
    let long = "x".repeat(MAX_PREVIEW_LINE_CHARS * 3);
    let lines = preview_lines(&format!("{long}\nab\r\n"), None);
    assert_eq!(lines[0].text.chars().count(), MAX_PREVIEW_LINE_CHARS);
    assert_eq!(lines[1].text, "ab");
}

#[test]
fn clipping_respects_char_boundaries() {
    let wide = "é".repeat(MAX_PREVIEW_LINE_CHARS + 10);
    let lines = preview_lines(&wide, None);
    assert_eq!(lines[0].text.chars().count(), MAX_PREVIEW_LINE_CHARS);
}

#[test]
fn the_language_comes_from_the_target_path_of_an_edit_row() {
    assert_eq!(
        preview_lang(ToolKind::Edit, "src/main.rs"),
        Some(Lang::Rust)
    );
    assert_eq!(
        preview_lang(ToolKind::Edit, " app/index.ts "),
        Some(Lang::TypeScript)
    );
    assert_eq!(preview_lang(ToolKind::Edit, "Cargo.toml"), Some(Lang::Toml));
    // A summary that is prose, empty, or from another tool is not a path to trust.
    assert_eq!(preview_lang(ToolKind::Edit, "write the parser"), None);
    assert_eq!(preview_lang(ToolKind::Edit, ""), None);
    assert_eq!(preview_lang(ToolKind::Bash, "src/main.rs"), None);
}

#[test]
fn the_cache_relexes_only_when_the_output_or_language_changes() {
    let mut cache = PreviewCache::default();
    let first = cache.lines("a\nb\n", Some(Lang::Rust));
    let again = cache.lines("a\nb\n", Some(Lang::Rust));
    assert!(Rc::ptr_eq(&first, &again), "same version reuses the lines");
    let grown = cache.lines("a\nb\nc\n", Some(Lang::Rust));
    assert_eq!(grown.len(), 3);
    let other_lang = cache.lines("a\nb\nc\n", None);
    assert!(!Rc::ptr_eq(&grown, &other_lang));
}

#[test]
fn an_html_window_inside_a_script_body_is_javascript() {
    let lines = preview_lines("  let a = 1;\n  f(a);\n</script>\n", Some(Lang::Html));
    assert_eq!(
        lines[0]
            .tokens
            .iter()
            .find(|t| t.kind.is_some())
            .and_then(|t| t.kind),
        Some(TokenKind::Keyword)
    );
}
