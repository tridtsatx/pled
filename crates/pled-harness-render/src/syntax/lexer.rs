//! A line lexer: `lex_line` is called once per line and returns tokens that
//! partition the whole line, so a diff of a file fragment highlights without
//! seeing the file. The only state kept between lines is `block`: inside a
//! block comment, a raw/triple-quoted string, or a YAML block scalar.

use std::ops::Range;

use crate::syntax::clike;
use crate::syntax::clike_langs as cl;
use crate::syntax::code;
use crate::syntax::lang::Lang;
use crate::syntax::misc;
use crate::syntax::script;
use crate::syntax::web::{self, Tag};

#[cfg(test)]
#[path = "lexer_tests.rs"]
mod lexer_tests;

/// Lines longer than this are never tokenized (minified blobs stay cheap).
pub const MAX_LINE_CHARS: usize = 2000;

/// The seven semantic highlight kinds, mapped to colours by the frontend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Keyword,
    Function,
    Type,
    String,
    Number,
    Comment,
    Operator,
}

/// A byte range of the line tagged with a kind. `kind: None` is plain code —
/// the tokens tile the line end to end, so `sum(range.len()) == line.len()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Option<TokenKind>,
    pub range: Range<usize>,
}

/// What an open block construct is waiting for on the next lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    /// Emit `kind` until `end` appears (the terminator is part of the token).
    /// `escape` makes `\x` skip `x`, so `\"` cannot close a `"` string.
    Until {
        end: String,
        kind: TokenKind,
        escape: bool,
    },
    /// A YAML `|`/`>` scalar: content while indented deeper than `indent`.
    YamlScalar { indent: usize },
    /// An HTML tag whose closing `>` is on a later line.
    HtmlTag(Tag),
    /// The body of `<style>` / `<script>`: lexed by `inner` (CSS, JavaScript, JSON) until
    /// the closing tag `end` appears, which HTML takes over again.
    Embedded {
        end: &'static str,
        inner: Box<Lexer>,
    },
    /// A fenced code block inside Markdown (` ```lang ` or ` ~~~lang `): body lines are
    /// delegated to `inner` (if the language is recognized) until a matching closing fence.
    MarkdownFence {
        fence_char: u8,
        fence_len: usize,
        inner: Option<Box<Lexer>>,
    },
}

/// Stateful per-line lexer. Build once per file/diff section, feed lines in
/// order; `Lexer::for_lang` at a fragment start is fine too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lexer {
    lang: Lang,
    block: Option<Block>,
}

impl Lexer {
    pub fn for_lang(lang: Lang) -> Self {
        Self { lang, block: None }
    }

    /// `for_lang` for a slice taken from the middle of a document (a diff hunk, an edit, a
    /// file page): the start state is inferred from `sample`, so an HTML slice that lies
    /// inside a `<script>` / `<style>` body is lexed as JavaScript / CSS.
    pub fn for_fragment(lang: Lang, sample: &str) -> Self {
        let block = match lang {
            Lang::Html => crate::syntax::fragment::html_start(sample),
            Lang::Rust
            | Lang::Python
            | Lang::TypeScript
            | Lang::Json
            | Lang::Toml
            | Lang::Yaml
            | Lang::Bash
            | Lang::Markdown
            | Lang::Http
            | Lang::Java
            | Lang::Kotlin
            | Lang::C
            | Lang::Cpp
            | Lang::CSharp
            | Lang::Go
            | Lang::Swift
            | Lang::Scala
            | Lang::Dart
            | Lang::Php
            | Lang::Groovy
            | Lang::Css
            | Lang::Ruby
            | Lang::Sql => None,
        };
        Self { lang, block }
    }

    /// `detect_lang` + `for_fragment`. `None` when the language is unknown.
    pub fn detect_fragment(path_or_info: &str, sample: &str) -> Option<Self> {
        crate::syntax::detect_lang(path_or_info).map(|lang| Self::for_fragment(lang, sample))
    }

    /// `detect_lang` + `for_lang`. `None` when the language is unknown.
    pub fn detect(path_or_info: &str) -> Option<Self> {
        crate::syntax::detect_lang(path_or_info).map(Self::for_lang)
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// True while inside a block comment / multiline string — a caller folding
    /// lines can keep the same lexer across the fold boundary harmlessly.
    pub fn in_block(&self) -> bool {
        self.block.is_some()
    }

    /// Tokenize one line. Tokens tile `[0, line.len())`; `kind` is `None` for
    /// unhighlighted text. Lines over `MAX_LINE_CHARS` come back as a single
    /// untagged token.
    pub fn lex_line(&mut self, line: &str) -> Vec<Token> {
        if line.len() > MAX_LINE_CHARS && line.chars().count() > MAX_LINE_CHARS {
            return vec![Token {
                kind: None,
                range: 0..line.len(),
            }];
        }
        let mut lx = Lx::new(line);
        // One pass, or more when a `<style>` / `<script>` opens mid-line and its body
        // starts on the same line.
        while self.continue_block(&mut lx) {
            self.lex_rest(&mut lx);
            if lx.done() || !matches!(self.block, Some(Block::Embedded { .. })) {
                break;
            }
        }
        lx.finish()
    }

    fn lex_rest(&mut self, lx: &mut Lx) {
        match self.lang {
            Lang::Rust => code::lex_rust(lx, &mut self.block),
            Lang::Python => code::lex_python(lx, &mut self.block),
            Lang::TypeScript => code::lex_tsjs(lx, &mut self.block),
            Lang::Json => code::lex_json(lx, &mut self.block),
            Lang::Toml => misc::lex_toml(lx, &mut self.block),
            Lang::Yaml => misc::lex_yaml(lx, &mut self.block),
            Lang::Bash => misc::lex_bash(lx, &mut self.block),
            Lang::Markdown => misc::lex_markdown(lx, &mut self.block),
            Lang::Http => misc::lex_http(lx, &mut self.block),
            Lang::Java => clike::lex(&cl::JAVA, lx, &mut self.block),
            Lang::Kotlin => clike::lex(&cl::KOTLIN, lx, &mut self.block),
            Lang::C => clike::lex(&cl::C, lx, &mut self.block),
            Lang::Cpp => clike::lex(&cl::CPP, lx, &mut self.block),
            Lang::CSharp => clike::lex(&cl::CSHARP, lx, &mut self.block),
            Lang::Go => clike::lex(&cl::GO, lx, &mut self.block),
            Lang::Swift => clike::lex(&cl::SWIFT, lx, &mut self.block),
            Lang::Scala => clike::lex(&cl::SCALA, lx, &mut self.block),
            Lang::Dart => clike::lex(&cl::DART, lx, &mut self.block),
            Lang::Php => clike::lex(&cl::PHP, lx, &mut self.block),
            Lang::Groovy => clike::lex(&cl::GROOVY, lx, &mut self.block),
            Lang::Html => web::lex_html(lx, &mut self.block),
            Lang::Css => web::lex_css(lx, &mut self.block),
            Lang::Ruby => script::lex_ruby(lx, &mut self.block),
            Lang::Sql => script::lex_sql(lx, &mut self.block),
        }
    }

    /// Consume the leading part of the line while `self.block` is open.
    /// Returns false when a YAML scalar still owns the whole line.
    fn continue_block(&mut self, lx: &mut Lx) -> bool {
        match self.block.take() {
            None => true,
            Some(Block::Until { end, kind, escape }) => {
                let closed = lx.eat_until(end.as_str(), escape);
                lx.fill(kind);
                if !closed {
                    self.block = Some(Block::Until { end, kind, escape });
                }
                true
            }
            Some(Block::HtmlTag(tag)) => {
                // `lex_html` resumes inside the tag.
                self.block = Some(Block::HtmlTag(tag));
                true
            }
            Some(Block::Embedded { end, mut inner }) => {
                let rest = lx.rest();
                let close = rest
                    .as_bytes()
                    .windows(end.len())
                    .position(|w| w.eq_ignore_ascii_case(end.as_bytes()));
                let code = &rest[..close.unwrap_or(rest.len())];
                let tokens = inner.lex_line(code);
                lx.append(&tokens, code.len());
                if close.is_none() {
                    self.block = Some(Block::Embedded { end, inner });
                    return false;
                }
                // The closing tag is HTML again.
                true
            }
            Some(Block::MarkdownFence {
                fence_char,
                fence_len,
                mut inner,
            }) => {
                let line = lx.line;
                let ws_len = line
                    .bytes()
                    .take_while(|b| matches!(b, b' ' | b'\t'))
                    .count();
                let after_ws = &line[ws_len..];
                let run_len = after_ws.bytes().take_while(|b| *b == fence_char).count();
                if run_len >= fence_len && after_ws[run_len..].trim().is_empty() {
                    lx.bump(ws_len);
                    lx.skip();
                    lx.bump(run_len);
                    lx.fill(TokenKind::Operator);
                    lx.pos = line.len();
                    lx.skip();
                    return false;
                }
                if let Some(ref mut inner_lex) = inner {
                    let tokens = inner_lex.lex_line(line);
                    lx.append(&tokens, line.len());
                } else {
                    lx.pos = line.len();
                    lx.skip();
                }
                self.block = Some(Block::MarkdownFence {
                    fence_char,
                    fence_len,
                    inner,
                });
                false
            }
            Some(Block::YamlScalar { indent }) => {
                let line = lx.line;
                let line_indent = misc::leading_indent(line);
                if line.trim().is_empty() || line_indent > indent {
                    lx.pos = line.len();
                    lx.fill(TokenKind::String);
                    self.block = Some(Block::YamlScalar { indent });
                    false
                } else {
                    true
                }
            }
        }
    }
}

/// Byte cursor over one line plus the token sink.
pub(crate) struct Lx<'a> {
    pub line: &'a str,
    pub pos: usize,
    out: Vec<Token>,
    mark: usize,
}

impl<'a> Lx<'a> {
    pub fn new(line: &'a str) -> Self {
        Self {
            line,
            pos: 0,
            out: Vec::new(),
            mark: 0,
        }
    }

    pub fn rest(&self) -> &'a str {
        &self.line[self.pos..]
    }

    pub fn done(&self) -> bool {
        self.pos >= self.line.len()
    }

    pub fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    pub fn starts(&self, pat: &str) -> bool {
        self.rest().starts_with(pat)
    }

    /// The byte before `pos`, if any — comment rules like bash `#` need it.
    pub fn prev_byte(&self) -> Option<u8> {
        self.pos.checked_sub(1).map(|i| self.line.as_bytes()[i])
    }

    /// Advance `n` bytes without emitting.
    pub fn bump(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.line.len());
    }

    /// Advance while `pred` holds; returns the number of bytes consumed.
    pub fn bump_while(&mut self, pred: impl Fn(char) -> bool) -> usize {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if !pred(c) {
                break;
            }
            self.pos += c.len_utf8();
        }
        self.pos - start
    }

    /// Advance until `pat` appears; on success the terminator is consumed too
    /// and the return is true. `escape` skips the char after a backslash.
    pub fn eat_until(&mut self, pat: &str, escape: bool) -> bool {
        while !self.done() {
            if self.starts(pat) {
                self.bump(pat.len());
                return true;
            }
            if escape && self.peek() == Some('\\') {
                self.bump(1);
                if let Some(c) = self.peek() {
                    self.bump(c.len_utf8());
                }
                continue;
            }
            let c = self.peek();
            match c {
                Some(c) => self.bump(c.len_utf8()),
                None => break,
            }
        }
        false
    }

    /// Tag everything consumed since the last `fill`/`emit` with `kind`.
    pub fn fill(&mut self, kind: TokenKind) {
        self.emit(Some(kind));
    }

    /// Tag consumed text as unhighlighted. Equivalent to never filling —
    /// `finish` tags leftovers `None` — but merging keeps tokens few.
    pub fn skip(&mut self) {
        self.emit(None);
    }

    fn emit(&mut self, kind: Option<TokenKind>) {
        if self.pos <= self.mark {
            return;
        }
        let range = self.mark..self.pos;
        if let Some(last) = self.out.last_mut()
            && last.kind == kind
        {
            last.range.end = self.pos;
        } else {
            self.out.push(Token { kind, range });
        }
        self.mark = self.pos;
    }

    /// Take `tokens` that tile the next `len` bytes (lexed by an embedded lexer).
    pub fn append(&mut self, tokens: &[Token], len: usize) {
        let offset = self.pos;
        self.emit(None);
        for token in tokens {
            let range = token.range.start + offset..token.range.end + offset;
            match self.out.last_mut() {
                Some(last) if last.kind == token.kind => last.range.end = range.end,
                _ => self.out.push(Token {
                    kind: token.kind,
                    range,
                }),
            }
        }
        self.pos = (offset + len).min(self.line.len());
        self.mark = self.pos;
    }

    /// Fill trailing unmarked bytes and return the tokens.
    pub fn finish(mut self) -> Vec<Token> {
        self.emit(None);
        self.out
    }
}

// --- Shared bites -------------------------------------------------------

pub(crate) fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

pub(crate) fn is_ident_cont(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `//` / `#` to the end of the line.
pub(crate) fn line_comment(lx: &mut Lx) {
    lx.pos = lx.line.len();
    lx.fill(TokenKind::Comment);
}

/// `/* … */`; an unterminated block sets `block` so the next line continues.
pub(crate) fn block_comment(lx: &mut Lx, open: &str, close: &str, block: &mut Option<Block>) {
    lx.bump(open.len());
    if lx.eat_until(close, false) {
        lx.fill(TokenKind::Comment);
    } else {
        lx.fill(TokenKind::Comment);
        *block = Some(Block::Until {
            end: close.to_string(),
            kind: TokenKind::Comment,
            escape: false,
        });
    }
}

/// A quoted string. `close` is usually the same as `open`; `multiline` strings
/// leave `block` set when the line runs out before the terminator.
pub(crate) fn quoted(
    lx: &mut Lx,
    open: &str,
    close: &str,
    escape: bool,
    multiline: bool,
    block: &mut Option<Block>,
) {
    lx.bump(open.len());
    if lx.eat_until(close, escape) {
        lx.fill(TokenKind::String);
    } else {
        lx.fill(TokenKind::String);
        if multiline {
            *block = Some(Block::Until {
                end: close.to_string(),
                kind: TokenKind::String,
                escape,
            });
        }
    }
}

/// A number run: digits plus the characters that complete literals. Code mode
/// (`loose: false`) joins `0x..`, `1_000`, `1.5`, `0..10`, and a `+`/`-` only
/// right after an exponent letter (`1e-3`). Loose mode (TOML/YAML/JSON) also
/// joins `-`, `:` and `+`, so dates like `1979-05-27T07:32:00Z` stay one token.
/// A leading `+`/`-` counts only when a digit follows.
pub(crate) fn number(lx: &mut Lx, loose: bool) {
    if matches!(lx.peek(), Some('-' | '+'))
        && lx.rest().chars().nth(1).is_some_and(|c| c.is_ascii_digit())
    {
        lx.bump(1);
    }
    let mut prev = '\0';
    while let Some(c) = lx.peek() {
        let ok = if loose {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-' | '+')
        } else {
            c.is_ascii_alphanumeric()
                || c == '_'
                || c == '.'
                || (matches!(c, '+' | '-') && matches!(prev, 'e' | 'E' | 'p' | 'P'))
        };
        if !ok {
            break;
        }
        prev = c;
        lx.pos += c.len_utf8();
    }
    lx.fill(TokenKind::Number);
}

/// An identifier/keyword run; `dash` lets `-` join (`toml-key`, `yaml-key`)
/// only between two identifier characters.
pub(crate) fn ident(lx: &mut Lx, dash: bool) -> (usize, usize) {
    let start = lx.pos;
    while let Some(c) = lx.peek() {
        if is_ident_cont(c) {
            lx.pos += c.len_utf8();
        } else if dash
            && c == '-'
            && lx.rest().chars().nth(1).is_some_and(is_ident_cont)
            && lx.pos > start
        {
            lx.pos += 1;
        } else {
            break;
        }
    }
    (start, lx.pos)
}
