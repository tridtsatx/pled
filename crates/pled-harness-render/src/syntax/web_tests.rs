use super::*;
use crate::syntax::lexer::Token;
use crate::syntax::{Lang, Lexer};

type Parts<'a> = Vec<(Option<TokenKind>, &'a str)>;

fn lex<'a>(lexer: &mut Lexer, line: &'a str) -> Parts<'a> {
    let toks: Vec<Token> = lexer.lex_line(line);
    let mut at = 0;
    for t in &toks {
        assert_eq!(t.range.start, at, "gap in {line:?}");
        at = t.range.end;
    }
    assert_eq!(at, line.len(), "tokens do not cover {line:?}");
    toks.iter()
        .map(|t| (t.kind, &line[t.range.clone()]))
        .collect()
}

fn has(parts: &Parts, kind: TokenKind, text: &str) -> bool {
    parts.iter().any(|(k, s)| *k == Some(kind) && *s == text)
}

/// A token of `kind` containing `text` (adjacent tokens of one kind merge).
fn within(parts: &Parts, kind: TokenKind, text: &str) -> bool {
    parts
        .iter()
        .any(|(k, s)| *k == Some(kind) && s.contains(text))
}

fn html() -> Lexer {
    Lexer::for_lang(Lang::Html)
}

#[test]
fn doctype_and_simple_tags() {
    let mut lx = html();
    let p = lex(&mut lx, "<!doctype html>");
    assert!(has(&p, TokenKind::Keyword, "<!doctype"));
    let p = lex(&mut lx, "<html lang=\"ru\">");
    assert!(has(&p, TokenKind::Keyword, "html"));
    assert!(has(&p, TokenKind::Type, "lang"));
    assert!(has(&p, TokenKind::String, "\"ru\""));
    assert!(has(&p, TokenKind::Operator, ">"));
    let p = lex(&mut lx, "  <meta charset=utf-8 />");
    assert!(has(&p, TokenKind::Keyword, "meta"));
    assert!(has(&p, TokenKind::String, "utf-8"));
    assert!(has(&p, TokenKind::Operator, "/>"));
    let p = lex(&mut lx, "</body>");
    assert!(has(&p, TokenKind::Operator, "</"));
    assert!(has(&p, TokenKind::Keyword, "body"));
}

#[test]
fn text_entities_and_comments() {
    let mut lx = html();
    let p = lex(&mut lx, "<p>Tom &amp; Jerry &#169; a < b</p>");
    assert!(has(&p, TokenKind::Number, "&amp;"));
    assert!(has(&p, TokenKind::Number, "&#169;"));
    assert!(!lx.in_block());
    let p = lex(&mut lx, "<!-- note");
    assert!(has(&p, TokenKind::Comment, "<!-- note"));
    assert!(lx.in_block());
    let p = lex(&mut lx, "still comment --> <b>x</b>");
    assert!(has(&p, TokenKind::Comment, "still comment -->"));
    assert!(has(&p, TokenKind::Keyword, "b"));
    assert!(!lx.in_block());
}

#[test]
fn tag_continues_over_lines() {
    let mut lx = html();
    lex(&mut lx, "<div");
    assert!(lx.in_block());
    let p = lex(&mut lx, "  class=\"a b\"");
    assert!(has(&p, TokenKind::Type, "class"));
    assert!(has(&p, TokenKind::String, "\"a b\""));
    let p = lex(&mut lx, "  hidden>");
    assert!(has(&p, TokenKind::Type, "hidden"));
    assert!(has(&p, TokenKind::Operator, ">"));
    assert!(!lx.in_block());
}

#[test]
fn style_body_is_css_and_the_closing_tag_is_html_again() {
    let mut lx = html();
    let p = lex(&mut lx, "<style>");
    assert!(has(&p, TokenKind::Keyword, "style"));
    assert!(lx.in_block());
    let p = lex(&mut lx, "  .title{font-size:44px;color:#fff;margin:0 auto}");
    assert!(has(&p, TokenKind::Type, ".title"));
    assert!(has(&p, TokenKind::Function, "font-size"));
    assert!(has(&p, TokenKind::Number, "44px"));
    assert!(has(&p, TokenKind::Number, "#fff"));
    let p = lex(&mut lx, "  /* open comment");
    assert!(has(&p, TokenKind::Comment, "/* open comment"));
    let p = lex(&mut lx, "  close */ a{color:red}");
    assert!(has(&p, TokenKind::Comment, "  close */") || has(&p, TokenKind::Comment, "close */"));
    let p = lex(&mut lx, "</style><p>hi</p>");
    assert!(has(&p, TokenKind::Keyword, "style"));
    assert!(has(&p, TokenKind::Keyword, "p"));
    assert!(!lx.in_block());
}

#[test]
fn script_body_is_javascript_and_json_by_type() {
    let mut lx = html();
    let p = lex(&mut lx, "<script>const x = \"a\"; // c");
    assert!(has(&p, TokenKind::Keyword, "script"));
    assert!(has(&p, TokenKind::Keyword, "const"));
    assert!(has(&p, TokenKind::String, "\"a\""));
    assert!(has(&p, TokenKind::Comment, "// c"));
    let p = lex(&mut lx, "  function f() { return 1 }");
    assert!(has(&p, TokenKind::Keyword, "function"));
    assert!(has(&p, TokenKind::Number, "1"));
    let p = lex(&mut lx, "</script>");
    assert!(has(&p, TokenKind::Keyword, "script"));
    assert!(!lx.in_block());

    let mut lx = html();
    lex(&mut lx, "<script type=\"application/json\" id=\"d\">");
    let p = lex(&mut lx, "{\"a\": true}");
    assert!(has(&p, TokenKind::Keyword, "true"));
    lex(&mut lx, "</script>");

    // A type that is not code leaves the body unhighlighted.
    let mut lx = html();
    lex(&mut lx, "<script type=\"text/template\">");
    let p = lex(&mut lx, "<b>const</b>");
    assert!(!has(&p, TokenKind::Keyword, "const"));
}

#[test]
fn style_and_script_on_one_line() {
    let mut lx = html();
    let p = lex(
        &mut lx,
        "<style>a{color:red}</style><script>let a=1</script>",
    );
    assert!(has(&p, TokenKind::Function, "color"));
    assert!(has(&p, TokenKind::Keyword, "let"));
    assert!(!lx.in_block());
}

#[test]
fn self_closing_script_tag_opens_no_body() {
    let mut lx = html();
    lex(&mut lx, "<script src=\"a.js\"/>");
    assert!(!lx.in_block());
}

fn css() -> Lexer {
    Lexer::for_lang(Lang::Css)
}

#[test]
fn css_rule_and_declarations() {
    let mut lx = css();
    let p = lex(&mut lx, "a.btn:hover, #main > li::before {");
    assert!(has(&p, TokenKind::Keyword, "a"));
    assert!(within(&p, TokenKind::Type, ".btn"));
    assert!(within(&p, TokenKind::Type, ":hover"));
    assert!(within(&p, TokenKind::Type, "#main"));
    assert!(within(&p, TokenKind::Type, "::before"));
    let p = lex(&mut lx, "  color: #0D1017;");
    assert!(has(&p, TokenKind::Function, "color"));
    assert!(has(&p, TokenKind::Number, "#0D1017"));
    let p = lex(&mut lx, "  margin: -1.5rem 0 .5em !important;");
    assert!(has(&p, TokenKind::Number, "-1.5rem"));
    assert!(has(&p, TokenKind::Number, ".5em"));
    assert!(has(&p, TokenKind::Keyword, "!important"));
    let p = lex(&mut lx, "  background: var(--accent) url(\"x.png\");");
    assert!(has(&p, TokenKind::Function, "var"));
    assert!(has(&p, TokenKind::String, "\"x.png\""));
    let p = lex(&mut lx, "}");
    assert!(has(&p, TokenKind::Operator, "}"));
}

#[test]
fn css_at_rules_comments_and_custom_properties() {
    let mut lx = css();
    let p = lex(&mut lx, "@media (max-width: 600px) {");
    assert!(has(&p, TokenKind::Keyword, "@media"));
    assert!(has(&p, TokenKind::Number, "600px"));
    let p = lex(&mut lx, "  --ink-2: rgba(0,0,0,.5); /* c */");
    assert!(has(&p, TokenKind::Function, "--ink-2"));
    assert!(has(&p, TokenKind::Function, "rgba"));
    assert!(has(&p, TokenKind::Comment, "/* c */"));
    let p = lex(&mut lx, "  background: url(http://x.test/a.png)");
    assert!(
        !p.iter().any(|(k, _)| *k == Some(TokenKind::Comment)),
        "{p:?}"
    );
    let p = lex(&mut lx, "// scss comment");
    assert!(has(&p, TokenKind::Comment, "// scss comment"));
}

#[test]
fn minified_css_on_one_line() {
    let mut lx = css();
    let p = lex(
        &mut lx,
        ".k::before{content:\"\";width:26px;height:2px}.t{font-size:44px}",
    );
    assert!(within(&p, TokenKind::Type, ".k"));
    assert!(within(&p, TokenKind::Type, "::before"));
    assert!(has(&p, TokenKind::Function, "content"));
    assert!(has(&p, TokenKind::Function, "width"));
    assert!(has(&p, TokenKind::Number, "26px"));
    assert!(has(&p, TokenKind::Function, "font-size"));
}

#[test]
fn truncated_garbage_still_tiles_every_line() {
    // The shape of a cut-off tool call: tokens must cover the line however it ends.
    for line in [
        ".term pre .src .k{color:#C792EA}.term pre .src .f{ Malformed",
        ".term .err{color:#FF7B72}.term .warn{color:#F5B449}.term .ok{color:var(--green)}.ter",
        "<div class=\"a",
        "<",
        "</",
        "<a href=",
        "&",
        "&amp",
    ] {
        lex(&mut css(), line);
        lex(&mut html(), line);
    }
}
