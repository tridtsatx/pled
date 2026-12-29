use super::*;
use crate::syntax::{Lang, Lexer};

fn parts(lang: Lang, line: &str) -> Vec<(Option<TokenKind>, &str)> {
    let mut lx = Lexer::for_lang(lang);
    lx.lex_line(line)
        .iter()
        .map(|t| (t.kind, &line[t.range.clone()]))
        .collect()
}

fn has(parts: &[(Option<TokenKind>, &str)], kind: TokenKind, text: &str) -> bool {
    parts.iter().any(|(k, s)| *k == Some(kind) && *s == text)
}

#[test]
fn toml_sample() {
    let p = parts(Lang::Toml, "[package]\n");
    assert!(has(&p, TokenKind::Type, "[package]"));
    let p = parts(Lang::Toml, "name = \"pled\" # comment");
    assert!(has(&p, TokenKind::Function, "name"));
    assert!(has(&p, TokenKind::Operator, "="));
    assert!(has(&p, TokenKind::String, "\"pled\""));
    assert!(has(&p, TokenKind::Comment, "# comment"));
    let mut lx = Lexer::for_lang(Lang::Toml);
    let t2 = lx.lex_line("date = 1979-05-27T07:32:00Z");
    assert!(t2.iter().any(|t| t.kind == Some(TokenKind::Number)
        && &"date = 1979-05-27T07:32:00Z"[t.range.clone()] == "1979-05-27T07:32:00Z"));
    let t3 = lx.lex_line("ok = true");
    assert!(t3.iter().any(|t| t.kind == Some(TokenKind::Keyword)));
}

#[test]
fn yaml_sample() {
    let p = parts(Lang::Yaml, "- name: test # c");
    assert!(has(&p, TokenKind::Operator, "-"));
    assert!(has(&p, TokenKind::Function, "name"));
    assert!(has(&p, TokenKind::Comment, "# c"));
    let p = parts(Lang::Yaml, "key: [1, on]");
    assert!(has(&p, TokenKind::Function, "key"));
    assert!(has(&p, TokenKind::Keyword, "on"));
    // `#` mid-word is not a comment in YAML either.
    let p = parts(Lang::Yaml, "a: b#c");
    assert!(!p.iter().any(|(k, _)| *k == Some(TokenKind::Comment)));
}

#[test]
fn yaml_block_scalar_owns_indented_lines() {
    let mut lx = Lexer::for_lang(Lang::Yaml);
    lx.lex_line("script: |");
    assert!(lx.in_block());
    let toks = lx.lex_line("  echo hi # not a comment");
    assert!(lx.in_block());
    assert_eq!(toks.len(), 1);
    assert_eq!(toks[0].kind, Some(TokenKind::String));
    let toks = lx.lex_line("next: 1");
    assert!(!lx.in_block());
    assert!(toks.iter().any(|t| t.kind == Some(TokenKind::Function)));
}

#[test]
fn bash_sample() {
    let p = parts(Lang::Bash, "if [ -f f ]; then echo $X | grep -q x # c");
    assert!(has(&p, TokenKind::Keyword, "if"));
    assert!(has(&p, TokenKind::Keyword, "then"));
    assert!(has(&p, TokenKind::Function, "echo"));
    assert!(has(&p, TokenKind::Type, "$X"));
    assert!(has(&p, TokenKind::Operator, "|"));
    assert!(has(&p, TokenKind::Keyword, "-q"));
    assert!(has(&p, TokenKind::Comment, "# c"));
}

#[test]
fn bash_assignment_is_not_a_command() {
    let p = parts(Lang::Bash, "FOO=bar");
    assert!(has(&p, TokenKind::Type, "FOO"));
    assert!(!p.iter().any(|(k, _)| *k == Some(TokenKind::Function)));
    let p = parts(Lang::Bash, "ls -la # tail");
    assert!(has(&p, TokenKind::Function, "ls"));
    assert!(has(&p, TokenKind::Keyword, "-la"));
}

#[test]
fn markdown_sample() {
    let p = parts(Lang::Markdown, "# Title");
    assert!(has(&p, TokenKind::Keyword, "#"));
    assert!(has(&p, TokenKind::Type, " Title"));
    let p = parts(Lang::Markdown, "- use `code` and **bold** and [t](u)");
    assert!(has(&p, TokenKind::Operator, "-"));
    assert!(has(&p, TokenKind::String, "`code`"));
    assert!(has(&p, TokenKind::Type, "**bold**"));
    assert!(has(&p, TokenKind::Function, "[t]"));
    assert!(has(&p, TokenKind::String, "(u)"));
}

#[test]
fn markdown_fenced_http_block_highlights_inner_line_without_snake_case_bleed() {
    let mut lx = Lexer::for_lang(Lang::Markdown);
    let open = lx.lex_line("```http");
    assert!(lx.in_block());
    let open_parts: Vec<_> = open
        .iter()
        .map(|t| (t.kind, &"```http"[t.range.clone()]))
        .collect();
    assert!(has(&open_parts, TokenKind::Operator, "```"));
    assert!(has(&open_parts, TokenKind::Type, "http"));

    let req = "POST /api/v1/album/official/{album_id}/fetch?quality=320";
    let body = lx.lex_line(req);
    assert!(lx.in_block());
    let body_parts: Vec<_> = body
        .iter()
        .map(|t| (t.kind, &req[t.range.clone()]))
        .collect();
    assert!(has(&body_parts, TokenKind::Keyword, "POST"));
    assert!(has(&body_parts, TokenKind::Type, "{album_id}"));
    assert!(
        body_parts
            .iter()
            .any(|(k, s)| k.is_none() && s.contains("/fetch?quality=320"))
    );

    let close = lx.lex_line("```");
    assert!(!lx.in_block());
    let close_parts: Vec<_> = close
        .iter()
        .map(|t| (t.kind, &"```"[t.range.clone()]))
        .collect();
    assert!(has(&close_parts, TokenKind::Operator, "```"));
}

#[test]
fn markdown_fenced_json_rust_unknown_and_tilde_blocks() {
    let mut lx = Lexer::for_lang(Lang::Markdown);
    lx.lex_line("```json");
    assert!(lx.in_block());
    let line = r#"{"ok": true, "n": 42}"#;
    let toks = lx.lex_line(line);
    let ps: Vec<_> = toks
        .iter()
        .map(|t| (t.kind, &line[t.range.clone()]))
        .collect();
    assert!(has(&ps, TokenKind::String, r#""ok""#));
    assert!(has(&ps, TokenKind::Keyword, "true"));
    assert!(has(&ps, TokenKind::Number, "42"));
    lx.lex_line("```");
    assert!(!lx.in_block());

    lx.lex_line("~~~rust");
    assert!(lx.in_block());
    let rs = "let x = 1;";
    let toks = lx.lex_line(rs);
    let ps: Vec<_> = toks
        .iter()
        .map(|t| (t.kind, &rs[t.range.clone()]))
        .collect();
    assert!(has(&ps, TokenKind::Keyword, "let"));
    lx.lex_line("~~~");
    assert!(!lx.in_block());

    lx.lex_line("```unknownlang");
    assert!(lx.in_block());
    let raw = "POST /x/{a_b}";
    let toks = lx.lex_line(raw);
    assert_eq!(toks.len(), 1);
    assert_eq!(toks[0].kind, None);
    lx.lex_line("```");
    assert!(!lx.in_block());
}

#[test]
fn markdown_ignores_midword_underscores_and_unclosed_delimiters() {
    let p = parts(
        Lang::Markdown,
        "album_id snake_case_var a*b _unclosed `tick [open",
    );
    assert!(
        p.iter().all(|(k, _)| k.is_none()),
        "unexpected highlights in plain prose: {p:?}"
    );
    let p = parts(
        Lang::Markdown,
        "*em* _it_ **bold** __strong__ ``a ` b`` [x](y)",
    );
    assert!(has(&p, TokenKind::Type, "*em*"));
    assert!(has(&p, TokenKind::Type, "_it_"));
    assert!(has(&p, TokenKind::Type, "**bold**"));
    assert!(has(&p, TokenKind::Type, "__strong__"));
    assert!(has(&p, TokenKind::String, "``a ` b``"));
    assert!(has(&p, TokenKind::Function, "[x]"));
    assert!(has(&p, TokenKind::String, "(y)"));
}

#[test]
fn http_request_status_header_comment_and_json_body() {
    let p = parts(Lang::Http, "### fetch album");
    assert!(has(&p, TokenKind::Comment, "### fetch album"));
    let p = parts(Lang::Http, "GET /items/{id} HTTP/1.1");
    assert!(has(&p, TokenKind::Keyword, "GET"));
    assert!(has(&p, TokenKind::Type, "{id}"));
    assert!(has(&p, TokenKind::Keyword, "HTTP/"));
    assert!(has(&p, TokenKind::Number, "1.1"));
    let p = parts(Lang::Http, "HTTP/1.1 200 OK");
    assert!(has(&p, TokenKind::Keyword, "HTTP/1.1"));
    assert!(has(&p, TokenKind::Number, "200"));
    assert!(has(&p, TokenKind::Type, "OK"));
    let p = parts(Lang::Http, "Content-Type: application/json");
    assert!(has(&p, TokenKind::Function, "Content-Type"));
    assert!(has(&p, TokenKind::Operator, ":"));
    let p = parts(Lang::Http, r#"{"count": 3, "ok": false}"#);
    assert!(has(&p, TokenKind::Number, "3"));
    assert!(has(&p, TokenKind::Keyword, "false"));
}
