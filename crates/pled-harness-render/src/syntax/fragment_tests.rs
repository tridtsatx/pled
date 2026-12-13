use crate::syntax::{Lang, Lexer, Token, TokenKind};

fn kinds(lexer: &mut Lexer, line: &str) -> Vec<(Option<TokenKind>, String)> {
    let toks: Vec<Token> = lexer.lex_line(line);
    toks.into_iter()
        .map(|t| (t.kind, line[t.range].to_owned()))
        .collect()
}

fn has(parts: &[(Option<TokenKind>, String)], kind: TokenKind, text: &str) -> bool {
    parts.iter().any(|(k, s)| *k == Some(kind) && s == text)
}

fn html(sample: &str) -> Lexer {
    Lexer::for_fragment(Lang::Html, sample)
}

#[test]
fn slice_ending_in_a_closing_script_tag_starts_in_javascript() {
    let sample = "  const x = \"a\"; // c\n  f(1);\n</script>\n<p>hi</p>";
    let mut lx = html(sample);
    assert!(lx.in_block());
    let p = kinds(&mut lx, "  const x = \"a\"; // c");
    assert!(has(&p, TokenKind::Keyword, "const"));
    assert!(has(&p, TokenKind::String, "\"a\""));
    assert!(has(&p, TokenKind::Comment, "// c"));
    kinds(&mut lx, "  f(1);");
    kinds(&mut lx, "</script>");
    let p = kinds(&mut lx, "<p>hi</p>");
    assert!(has(&p, TokenKind::Keyword, "p"));
}

#[test]
fn slice_ending_in_a_closing_style_tag_starts_in_css() {
    let mut lx = html("a { color: red; }\n</style>");
    let p = kinds(&mut lx, "a { color: red; }");
    assert!(has(&p, TokenKind::Function, "color"));
}

#[test]
fn slice_that_opens_the_script_first_starts_in_markup() {
    let mut lx = html("<div>\n<script>\nlet a = 1;\n</script>");
    assert!(!lx.in_block());
    let p = kinds(&mut lx, "<div>");
    assert!(has(&p, TokenKind::Keyword, "div"));
}

#[test]
fn markup_free_slices_are_sniffed() {
    let mut lx = html("for (let i = 0; i<n; i++) {\n  el.innerHTML = '<b>' + i;\n}");
    assert!(lx.in_block());
    let p = kinds(&mut lx, "for (let i = 0; i<n; i++) {");
    assert!(has(&p, TokenKind::Keyword, "for"));

    let mut lx = html(".a > .b { margin: 0 auto; }");
    let p = kinds(&mut lx, ".a > .b { margin: 0 auto; }");
    assert!(has(&p, TokenKind::Function, "margin"));
}

#[test]
fn prose_and_markup_stay_plain() {
    assert!(!html("just some text").in_block());
    assert!(!html("  <div class=\"a\">\n    if (x) {\n").in_block());
    assert!(!html("<p onclick=\"if (a) { b(); }\">x</p>").in_block());
    assert!(!html("").in_block());
}

#[test]
fn script_like_names_are_not_script_tags() {
    // `<scripted>` and `</styles>` are ordinary tags.
    assert!(!html("<scripted>\n</styles>").in_block());
}

#[test]
fn other_languages_ignore_the_sample() {
    assert!(!Lexer::for_fragment(Lang::Rust, "</script>").in_block());
    assert!(Lexer::detect_fragment("a.html", "x = 1;\n</script>").is_some_and(|l| l.in_block()));
    assert!(Lexer::detect_fragment("a.unknown", "x").is_none());
}
