//! Ruby and SQL lexers: the `#` / `--` comment languages the C-family table
//! cannot express (it treats `//` and `/* */` as comments unconditionally).
//!
//! Deliberately not modelled: Ruby heredocs, regex literals, `%w[]` literals and
//! string interpolation; SQL dollar-quoted bodies and dialect-specific keywords.

use crate::syntax::code::{is_op, word_kind};
use crate::syntax::lexer::{
    Block, Lx, TokenKind, block_comment, ident, is_ident_start, line_comment, number, quoted,
};

#[cfg(test)]
#[path = "script_tests.rs"]
mod script_tests;

const RUBY_KEYWORDS: &[&str] = &[
    "BEGIN",
    "END",
    "alias",
    "and",
    "begin",
    "break",
    "case",
    "class",
    "def",
    "defined?",
    "do",
    "else",
    "elsif",
    "end",
    "ensure",
    "false",
    "for",
    "if",
    "in",
    "module",
    "next",
    "nil",
    "not",
    "or",
    "redo",
    "rescue",
    "retry",
    "return",
    "self",
    "super",
    "then",
    "true",
    "undef",
    "unless",
    "until",
    "when",
    "while",
    "yield",
    "require",
    "require_relative",
    "include",
    "extend",
    "prepend",
    "attr_accessor",
    "attr_reader",
    "attr_writer",
    "private",
    "protected",
    "public",
    "raise",
    "lambda",
    "proc",
    "loop",
];

const SQL_KEYWORDS: &[&str] = &[
    "ADD",
    "ALL",
    "ALTER",
    "AND",
    "AS",
    "ASC",
    "BEGIN",
    "BETWEEN",
    "BY",
    "CASCADE",
    "CASE",
    "CHECK",
    "COLUMN",
    "COMMIT",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "DATABASE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DISTINCT",
    "DROP",
    "ELSE",
    "END",
    "EXCEPT",
    "EXISTS",
    "FALSE",
    "FOREIGN",
    "FROM",
    "FULL",
    "GRANT",
    "GROUP",
    "HAVING",
    "IF",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INTERSECT",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LEFT",
    "LIKE",
    "LIMIT",
    "NOT",
    "NULL",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OUTER",
    "PRIMARY",
    "REFERENCES",
    "REPLACE",
    "RETURNING",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "SELECT",
    "SET",
    "TABLE",
    "THEN",
    "TRANSACTION",
    "TRIGGER",
    "TRUE",
    "TRUNCATE",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VALUES",
    "VIEW",
    "WHEN",
    "WHERE",
    "WITH",
];

const SQL_TYPES: &[&str] = &[
    "BIGINT",
    "BIGSERIAL",
    "BLOB",
    "BOOLEAN",
    "BYTEA",
    "CHAR",
    "DATE",
    "DATETIME",
    "DECIMAL",
    "DOUBLE",
    "FLOAT",
    "INT",
    "INTEGER",
    "JSON",
    "JSONB",
    "NUMERIC",
    "REAL",
    "SERIAL",
    "SMALLINT",
    "TEXT",
    "TIME",
    "TIMESTAMP",
    "TIMESTAMPTZ",
    "UUID",
    "VARCHAR",
];

/// Ruby: `#` comments, `=begin`/`=end` blocks, `'` and `"` strings, `:symbol`s,
/// `Capitalized` constants as types, `name(` calls as functions.
pub(crate) fn lex_ruby(lx: &mut Lx, block: &mut Option<Block>) {
    if lx.line.starts_with("=begin") {
        block_comment(lx, "=begin", "=end", block);
    }
    while !lx.done() {
        let Some(c) = lx.peek() else { break };
        if c.is_whitespace() {
            lx.bump_while(char::is_whitespace);
            lx.skip();
        } else if c == '#' {
            line_comment(lx);
        } else if c == '"' || c == '\'' || c == '`' {
            let open = c.to_string();
            quoted(lx, &open, &open, true, false, block);
        } else if c == ':' && lx.rest()[1..].starts_with(is_ident_start) {
            lx.bump(1);
            ident(lx, false);
            lx.fill(TokenKind::Number);
        } else if c == '@' || c == '$' {
            // `@ivar`, `@@cvar`, `$global`: plain, but not operators.
            lx.bump_while(|ch| matches!(ch, '@' | '$'));
            ident(lx, false);
            lx.skip();
        } else if c.is_ascii_digit() {
            number(lx, false);
        } else if is_ident_start(c) {
            let (start, mut end) = ident(lx, false);
            // `empty?`, `save!`, `defined?`.
            if lx.peek().is_some_and(|ch| matches!(ch, '?' | '!')) && !lx.starts("!=") {
                lx.bump(1);
                end += 1;
            }
            match word_kind(&lx.line[start..end], lx, RUBY_KEYWORDS, &[], true) {
                Some(kind) => lx.fill(kind),
                None => lx.skip(),
            }
        } else if is_op(c) {
            lx.bump(c.len_utf8());
            lx.bump_while(|ch| is_op(ch) && !matches!(ch, '#' | ':' | '@'));
            lx.fill(TokenKind::Operator);
        } else {
            lx.bump(c.len_utf8());
            lx.skip();
        }
    }
}

/// SQL: `--` and `/* */` comments, `'` strings (a doubled quote is two adjacent strings),
/// `"` / `` ` `` quoted identifiers, case-insensitive keywords and type names.
pub(crate) fn lex_sql(lx: &mut Lx, block: &mut Option<Block>) {
    while !lx.done() {
        let Some(c) = lx.peek() else { break };
        if c.is_whitespace() {
            lx.bump_while(char::is_whitespace);
            lx.skip();
        } else if lx.starts("--") {
            line_comment(lx);
        } else if lx.starts("/*") {
            block_comment(lx, "/*", "*/", block);
        } else if c == '\'' {
            quoted(lx, "'", "'", false, true, block);
        } else if c == '"' || c == '`' {
            let open = c.to_string();
            quoted(lx, &open, &open, false, false, block);
        } else if c.is_ascii_digit() {
            number(lx, false);
        } else if is_ident_start(c) {
            let (start, end) = ident(lx, false);
            let upper = lx.line[start..end].to_ascii_uppercase();
            if SQL_KEYWORDS.contains(&upper.as_str()) {
                lx.fill(TokenKind::Keyword);
            } else if SQL_TYPES.contains(&upper.as_str()) {
                lx.fill(TokenKind::Type);
            } else if lx.starts("(") {
                lx.fill(TokenKind::Function);
            } else {
                lx.skip();
            }
        } else if is_op(c) {
            lx.bump(c.len_utf8());
            lx.bump_while(|ch| is_op(ch) && !matches!(ch, '-' | '/'));
            lx.fill(TokenKind::Operator);
        } else {
            lx.bump(c.len_utf8());
            lx.skip();
        }
    }
}
