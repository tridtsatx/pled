use super::*;
use crate::syntax::{Lang, Lexer};

type Parts<'a> = Vec<(Option<TokenKind>, &'a str)>;

fn lex<'a>(lexer: &mut Lexer, line: &'a str) -> Parts<'a> {
    let toks = lexer.lex_line(line);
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

#[test]
fn ruby_basics() {
    let mut lx = Lexer::for_lang(Lang::Ruby);
    let p = lex(&mut lx, "class User < ApplicationRecord # model");
    assert!(has(&p, TokenKind::Keyword, "class"));
    assert!(has(&p, TokenKind::Type, "User"));
    assert!(has(&p, TokenKind::Type, "ApplicationRecord"));
    assert!(has(&p, TokenKind::Comment, "# model"));
    let p = lex(&mut lx, "  def full_name?(sep = ':')");
    assert!(has(&p, TokenKind::Keyword, "def"));
    assert!(has(&p, TokenKind::Function, "full_name?"));
    assert!(has(&p, TokenKind::String, "':'"));
    let p = lex(&mut lx, "  validates :name, presence: true, length: 3");
    assert!(has(&p, TokenKind::Number, ":name"));
    assert!(has(&p, TokenKind::Keyword, "true"));
    assert!(has(&p, TokenKind::Number, "3"));
    let p = lex(&mut lx, "  puts \"#{@user.name}\" unless x != nil");
    assert!(has(&p, TokenKind::Keyword, "unless"));
    assert!(has(&p, TokenKind::String, "\"#{@user.name}\""));
}

#[test]
fn ruby_block_comments_span_lines() {
    let mut lx = Lexer::for_lang(Lang::Ruby);
    let p = lex(&mut lx, "=begin");
    assert!(has(&p, TokenKind::Comment, "=begin"));
    assert!(lx.in_block());
    let p = lex(&mut lx, "anything # here");
    assert!(has(&p, TokenKind::Comment, "anything # here"));
    let p = lex(&mut lx, "=end");
    assert!(has(&p, TokenKind::Comment, "=end"));
    assert!(!lx.in_block());
    let p = lex(&mut lx, "x = 1 // not a comment in ruby");
    assert!(!p.iter().any(|(k, _)| *k == Some(TokenKind::Comment)));
}

#[test]
fn sql_basics() {
    let mut lx = Lexer::for_lang(Lang::Sql);
    let p = lex(
        &mut lx,
        "select id, name from users where age >= 18 -- adults",
    );
    assert!(has(&p, TokenKind::Keyword, "select"));
    assert!(has(&p, TokenKind::Keyword, "from"));
    assert!(has(&p, TokenKind::Keyword, "where"));
    assert!(has(&p, TokenKind::Number, "18"));
    assert!(has(&p, TokenKind::Comment, "-- adults"));
    let p = lex(
        &mut lx,
        "CREATE TABLE t (id BIGINT PRIMARY KEY, n VARCHAR(20) DEFAULT 'it''s');",
    );
    assert!(has(&p, TokenKind::Keyword, "CREATE"));
    assert!(has(&p, TokenKind::Type, "BIGINT"));
    assert!(has(&p, TokenKind::Type, "VARCHAR"));
    // A doubled quote reads as two adjacent strings, which merge into one token.
    assert!(has(&p, TokenKind::String, "'it''s'"));
    let p = lex(&mut lx, "SELECT COUNT(*) FROM t; /* tail");
    assert!(has(&p, TokenKind::Function, "COUNT"));
    assert!(has(&p, TokenKind::Comment, "/* tail"));
    assert!(lx.in_block());
    let p = lex(&mut lx, "end */ SELECT 1");
    assert!(has(&p, TokenKind::Keyword, "SELECT"));
}

#[test]
fn sql_string_may_span_lines() {
    let mut lx = Lexer::for_lang(Lang::Sql);
    lex(&mut lx, "insert into t values ('line one");
    assert!(lx.in_block());
    let p = lex(&mut lx, "line two', 2)");
    assert!(has(&p, TokenKind::String, "line two'"));
    assert!(!lx.in_block());
}
