//! One table-driven lexer for the C-family languages (Java, Kotlin, C, C++,
//! C#, Go, Swift, Scala, Dart, PHP, Groovy). The skeleton mirrors `lex_tsjs`;
//! per-language differences are a [`Spec`]: word tables plus a few flags.
//! Deliberately not modelled: nested block comments (Kotlin/Scala/Swift),
//! string interpolation, C++ digit separators (`1'000`).

use crate::syntax::code::{is_op, word_kind};
use crate::syntax::lexer::{
    Block, Lx, TokenKind, block_comment, ident, is_ident_start, line_comment, number, quoted,
};

#[cfg(test)]
#[path = "clike_tests.rs"]
mod clike_tests;

/// What a `#` means.
#[derive(Clone, Copy)]
pub(crate) enum Hash {
    /// Nothing special: an operator character.
    None,
    /// `#include` / `#define` / `#if`: at line start, `#word` is a keyword.
    Preproc,
    /// A comment to the end of the line, except `#[` (PHP attributes).
    Comment,
}

/// Everything that differs between the languages.
pub(crate) struct Spec {
    /// Space-separated word lists, all treated as keywords.
    pub keywords: &'static [&'static str],
    /// Space-separated builtin type names (primitives, common std types).
    pub types: &'static [&'static str],
    /// `Capitalized` identifiers are types (idiomatic where classes are
    /// capitalized; off for C/C++ where `ALL_CAPS` macros dominate).
    pub caps: bool,
    /// `@Name` is a function-coloured annotation (`@interface` a keyword).
    pub annotations: bool,
    pub hash: Hash,
    /// `"""` / `'''` strings that may span lines.
    pub triple: bool,
    /// Go raw strings in backticks, may span lines.
    pub backtick_raw: bool,
    /// C# `@"..."` verbatim and `$"..."` interpolated strings.
    pub csharp_strings: bool,
    /// C++ `R"(...)"` raw strings (without a custom delimiter).
    pub cpp_raw: bool,
    /// `$var` identifiers and `<?php` / `?>` tags.
    pub php: bool,
}

/// All flags off; language specs override what they need.
pub(crate) const BASE: Spec = Spec {
    keywords: &[],
    types: &[],
    caps: true,
    annotations: false,
    hash: Hash::None,
    triple: false,
    backtick_raw: false,
    csharp_strings: false,
    cpp_raw: false,
    php: false,
};

fn in_lists(lists: &[&str], word: &str) -> bool {
    lists
        .iter()
        .any(|l| l.split_ascii_whitespace().any(|w| w == word))
}

pub(crate) fn lex(spec: &Spec, lx: &mut Lx, block: &mut Option<Block>) {
    while !lx.done() {
        let Some(c) = lx.peek() else { break };
        if c.is_whitespace() {
            lx.bump_while(char::is_whitespace);
            lx.skip();
        } else if lx.starts("//") {
            line_comment(lx);
        } else if lx.starts("/*") {
            block_comment(lx, "/*", "*/", block);
        } else if (c == '#' && lex_hash(spec, lx))
            || (spec.php && lex_php_tag(lx))
            || lex_string(spec, lx, block)
        {
            // A preprocessor line, PHP tag or string literal was consumed.
        } else if c.is_ascii_digit() {
            number(lx, false);
        } else if c == '@' && spec.annotations && lx.rest()[1..].starts_with(is_ident_start) {
            lex_annotation(lx);
        } else if is_ident_start(c) || (spec.php && c == '$') {
            let s = lx.pos;
            if c == '$' {
                lx.bump(1);
            }
            let (_, e) = ident(lx, false);
            let word = &lx.line[s..e];
            let kind = if in_lists(spec.keywords, word) {
                Some(TokenKind::Keyword)
            } else {
                word_kind(word, lx, &[], &[], spec.caps)
                    .or_else(|| in_lists(spec.types, word).then_some(TokenKind::Type))
            };
            match kind {
                Some(kind) => lx.fill(kind),
                None => lx.skip(),
            }
        } else if is_op(c) {
            lx.bump_while(is_op);
            lx.fill(TokenKind::Operator);
        } else {
            lx.bump(c.len_utf8());
            lx.skip();
        }
    }
}

/// Handle a `#`; false means "not special here", the caller treats it as an
/// operator.
fn lex_hash(spec: &Spec, lx: &mut Lx) -> bool {
    match spec.hash {
        Hash::None => false,
        Hash::Comment => {
            if lx.rest()[1..].starts_with('[') {
                return false;
            }
            line_comment(lx);
            true
        }
        Hash::Preproc => {
            let line = lx.line;
            if !line[..lx.pos].trim().is_empty()
                || !lx.rest()[1..].trim_start().starts_with(is_ident_start)
            {
                return false;
            }
            lx.bump(1);
            lx.bump_while(char::is_whitespace);
            let (s, e) = ident(lx, false);
            lx.fill(TokenKind::Keyword);
            if matches!(&line[s..e], "include" | "import") {
                lx.bump_while(char::is_whitespace);
                lx.skip();
                if lx.starts("<") {
                    lx.bump(1);
                    lx.eat_until(">", false);
                    lx.fill(TokenKind::String);
                }
            }
            true
        }
    }
}

fn lex_php_tag(lx: &mut Lx) -> bool {
    for tag in ["<?php", "<?=", "?>"] {
        if lx.starts(tag) {
            lx.bump(tag.len());
            lx.fill(TokenKind::Keyword);
            return true;
        }
    }
    false
}

/// Any string/char literal; false when the cursor is not at one.
fn lex_string(spec: &Spec, lx: &mut Lx, block: &mut Option<Block>) -> bool {
    let rest = lx.rest();
    if spec.cpp_raw && rest.starts_with("R\"(") {
        quoted(lx, "R\"(", ")\"", false, true, block);
        return true;
    }
    if spec.csharp_strings {
        let n = rest
            .bytes()
            .take_while(|b| matches!(b, b'$' | b'@'))
            .count()
            .min(2);
        if n > 0 && rest[n..].starts_with('"') {
            let open = &rest[..=n];
            let verbatim = open.contains('@');
            quoted(lx, open, "\"", !verbatim, verbatim, block);
            return true;
        }
    }
    let (single, triple) = match rest.chars().next() {
        Some('"') => ("\"", "\"\"\""),
        Some('\'') => ("'", "'''"),
        Some('`') if spec.backtick_raw => {
            quoted(lx, "`", "`", false, true, block);
            return true;
        }
        _ => return false,
    };
    if spec.triple && rest.starts_with(triple) {
        quoted(lx, triple, triple, true, true, block);
    } else {
        quoted(lx, single, single, true, false, block);
    }
    true
}

/// `@Name`, `@a.b.Name`; `@interface` is a keyword.
fn lex_annotation(lx: &mut Lx) {
    lx.bump(1);
    let (s, e) = ident(lx, false);
    if &lx.line[s..e] == "interface" {
        lx.fill(TokenKind::Keyword);
        return;
    }
    while lx.starts(".") && lx.rest()[1..].starts_with(is_ident_start) {
        lx.bump(1);
        ident(lx, false);
    }
    lx.fill(TokenKind::Function);
}
