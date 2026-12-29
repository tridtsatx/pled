//! HTML/XML and CSS lexers. HTML keeps one piece of cross-line state beyond the
//! shared block comment: a tag whose `>` is on a later line ([`Tag`]), and the
//! body of `<style>` / `<script>`, which is handed to a lexer of its own
//! (CSS, JavaScript or JSON) until the closing tag.
//!
//! Deliberately not modelled: attribute values that span lines (the rest of the
//! tag is plain), `<style>`/`<script>` open tags that span lines, entities
//! outside text, SCSS/Less nesting (their `//` comments are recognised, nothing
//! else is).

use crate::syntax::code::is_op;
use crate::syntax::lang::Lang;
use crate::syntax::lexer::{
    Block, Lexer, Lx, TokenKind, block_comment, ident, is_ident_cont, is_ident_start, line_comment,
    quoted,
};

#[cfg(test)]
#[path = "web_tests.rs"]
mod web_tests;

/// What the tag being lexed will open once its `>` arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tag {
    /// Any other tag.
    Plain,
    /// `<style>`: its body is CSS.
    Style,
    /// `<script>`: its body is JavaScript, JSON, or (for an unknown `type=`) nothing
    /// worth highlighting.
    Script(Option<Lang>),
}

/// HTML / XML. A line starts in text mode, or inside a tag continued from above.
pub(crate) fn lex_html(lx: &mut Lx, block: &mut Option<Block>) {
    let mut tag = match block {
        Some(Block::HtmlTag(tag)) => Some(*tag),
        Some(
            Block::Until { .. }
            | Block::YamlScalar { .. }
            | Block::Embedded { .. }
            | Block::MarkdownFence { .. },
        )
        | None => None,
    };
    *block = None;
    while !lx.done() {
        if let Some(open) = tag {
            match lex_tag_body(lx, open) {
                TagEnd::Closed(open) => {
                    tag = None;
                    if let Some(embed) = embedded(open) {
                        *block = Some(embed);
                        return;
                    }
                }
                TagEnd::Continues(open) => {
                    *block = Some(Block::HtmlTag(open));
                    return;
                }
                // An attribute value ran off the line; its own block resumes in text mode.
                TagEnd::Handoff(next) => {
                    *block = Some(next);
                    return;
                }
            }
        } else {
            tag = lex_html_text(lx, block);
            if block.is_some() {
                return;
            }
        }
    }
    // The line ended right after a tag name or an attribute.
    if let Some(open) = tag {
        *block = Some(Block::HtmlTag(open));
    }
}

fn embedded(tag: Tag) -> Option<Block> {
    let (end, lang) = match tag {
        Tag::Plain | Tag::Script(None) => return None,
        Tag::Style => ("</style", Lang::Css),
        Tag::Script(Some(lang)) => ("</script", lang),
    };
    Some(Block::Embedded {
        end,
        inner: Box::new(Lexer::for_lang(lang)),
    })
}

/// Text mode up to and including the next construct; returns the tag it opened, if any.
fn lex_html_text(lx: &mut Lx, block: &mut Option<Block>) -> Option<Tag> {
    let c = lx.peek()?;
    if c == '&'
        && let Some(len) = entity_len(lx.rest())
    {
        lx.bump(len);
        lx.fill(TokenKind::Number);
        return None;
    }
    if c != '<' {
        // Plain text up to the next `<` or entity (a lone `&` is text too).
        lx.bump(c.len_utf8());
        lx.bump_while(|ch| ch != '<' && ch != '&');
        lx.skip();
        return None;
    }
    if lx.starts("<!--") {
        block_comment(lx, "<!--", "-->", block);
        return None;
    }
    if lx.starts("<![CDATA[") {
        quoted(lx, "<![CDATA[", "]]>", false, true, block);
        return None;
    }
    let rest = lx.rest();
    let after = &rest[1..];
    if after.starts_with(['!', '?']) {
        // `<!doctype html>`, `<?xml … ?>`: the word is a keyword, the rest an ordinary tag body.
        lx.bump(2);
        ident(lx, true);
        lx.fill(TokenKind::Keyword);
        // The `<` and the marker read as punctuation of the keyword: one token.
        return Some(Tag::Plain);
    }
    let closing = after.starts_with('/');
    let name_at = usize::from(closing);
    if !after[name_at..].starts_with(is_ident_start) {
        // A bare `<` in text.
        lx.bump(1);
        lx.skip();
        return None;
    }
    lx.bump(1 + name_at);
    lx.fill(TokenKind::Operator);
    let (start, end) = tag_name(lx);
    lx.fill(TokenKind::Keyword);
    let name = lx.line[start..end].to_ascii_lowercase();
    Some(match (closing, name.as_str()) {
        (false, "style") => Tag::Style,
        (false, "script") => Tag::Script(Some(Lang::TypeScript)),
        _ => Tag::Plain,
    })
}

/// A tag name: identifier characters plus `-`, `:` and `.` (custom elements, namespaces).
fn tag_name(lx: &mut Lx) -> (usize, usize) {
    let start = lx.pos;
    lx.bump_while(|c| is_ident_cont(c) || matches!(c, '-' | ':' | '.'));
    (start, lx.pos)
}

/// `&amp;`, `&#38;`, `&#x26;` at the start of `text`: its byte length.
fn entity_len(text: &str) -> Option<usize> {
    let body = text.strip_prefix('&')?;
    let semi = body.find(';')?;
    let name = &body[..semi];
    let valid = !name.is_empty()
        && name.len() <= 10
        && match name.strip_prefix('#') {
            Some(digits) => {
                let hex = digits.strip_prefix(['x', 'X']);
                match hex {
                    Some(h) => !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()),
                    None => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
                }
            }
            None => name.chars().all(|c| c.is_ascii_alphanumeric()),
        };
    valid.then_some(semi + 2)
}

enum TagEnd {
    /// The `>` was consumed; the tag may open an embedded body.
    Closed(Tag),
    /// The line ended inside the tag.
    Continues(Tag),
    /// An attribute value runs on past this line; this block owns the next one.
    Handoff(Block),
}

/// Attributes up to the closing `>` (or the end of the line).
fn lex_tag_body(lx: &mut Lx, mut tag: Tag) -> TagEnd {
    // The attribute whose value is next: `type` on a `<script>` picks the body's language.
    let mut last_attr_is_type = false;
    let mut after_eq = false;
    while !lx.done() {
        let Some(c) = lx.peek() else { break };
        if c.is_whitespace() {
            lx.bump_while(char::is_whitespace);
            lx.skip();
        } else if lx.starts("/>") || lx.starts("?>") {
            lx.bump(2);
            lx.fill(TokenKind::Operator);
            // Self-closing: there is no body to embed.
            return TagEnd::Closed(Tag::Plain);
        } else if c == '>' {
            lx.bump(1);
            lx.fill(TokenKind::Operator);
            return TagEnd::Closed(tag);
        } else if c == '=' {
            lx.bump(1);
            lx.fill(TokenKind::Operator);
            after_eq = true;
        } else if c == '"' || c == '\'' {
            let start = lx.pos;
            let open = c.to_string();
            let closed = {
                lx.bump(1);
                lx.eat_until(&open, false)
            };
            lx.fill(TokenKind::String);
            if !closed {
                return TagEnd::Handoff(Block::Until {
                    end: open,
                    kind: TokenKind::String,
                    escape: false,
                });
            }
            if last_attr_is_type && let Tag::Script(_) = tag {
                tag = Tag::Script(script_lang(&lx.line[start + 1..lx.pos - 1]));
            }
            last_attr_is_type = false;
            after_eq = false;
        } else if after_eq {
            // Unquoted value.
            let start = lx.pos;
            lx.bump_while(|ch| !ch.is_whitespace() && ch != '>');
            lx.fill(TokenKind::String);
            if last_attr_is_type && let Tag::Script(_) = tag {
                tag = Tag::Script(script_lang(&lx.line[start..lx.pos]));
            }
            last_attr_is_type = false;
            after_eq = false;
        } else {
            let start = lx.pos;
            lx.bump_while(|ch| !ch.is_whitespace() && !matches!(ch, '=' | '>' | '/' | '"' | '\''));
            if lx.pos == start {
                lx.bump(c.len_utf8());
                lx.skip();
                continue;
            }
            last_attr_is_type = lx.line[start..lx.pos].eq_ignore_ascii_case("type");
            lx.fill(TokenKind::Type);
        }
    }
    TagEnd::Continues(tag)
}

/// The language of a `<script type="…">` body; `None` for types that are not code.
fn script_lang(ty: &str) -> Option<Lang> {
    let ty = ty.trim().to_ascii_lowercase();
    if ty.is_empty()
        || [
            "javascript",
            "ecmascript",
            "module",
            "babel",
            "jsx",
            "tsx",
            "typescript",
        ]
        .iter()
        .any(|known| ty.contains(known))
    {
        Some(Lang::TypeScript)
    } else if ty.contains("json") || ty == "importmap" || ty == "speculationrules" {
        Some(Lang::Json)
    } else {
        None
    }
}

// --- CSS ----------------------------------------------------------------

/// CSS (and the `//` comments of SCSS/Less). Without the file around it a line cannot
/// know whether a word is a selector or a value, so it leans on position: a word that
/// starts a statement and is followed by `:` is a property, bare words are tag selectors
/// only on lines that look like selector lines (`… {`, `…,`), values are left plain.
pub(crate) fn lex_css(lx: &mut Lx, block: &mut Option<Block>) {
    let trimmed = lx.line.trim();
    let selector_line = lx.line.contains('{') || trimmed.ends_with(',');
    let mut stmt_start = true;
    let mut in_value = false;
    let mut property_colon = false;
    while !lx.done() {
        let Some(c) = lx.peek() else { break };
        if c.is_whitespace() {
            lx.bump_while(char::is_whitespace);
            lx.skip();
        } else if lx.starts("/*") {
            block_comment(lx, "/*", "*/", block);
        } else if lx.starts("//") && lx.prev_byte() != Some(b':') {
            line_comment(lx);
        } else if c == '"' || c == '\'' {
            let open = c.to_string();
            quoted(lx, &open, &open, true, false, block);
            stmt_start = false;
        } else if c == '@' && lx.rest()[1..].starts_with(is_ident_start) {
            lx.bump(1);
            ident(lx, true);
            lx.fill(TokenKind::Keyword);
            stmt_start = false;
        } else if matches!(c, '{' | '}' | ';') {
            lx.bump(1);
            lx.fill(TokenKind::Operator);
            stmt_start = true;
            in_value = false;
            property_colon = false;
        } else if c == ':' {
            lx.bump(1);
            if property_colon {
                property_colon = false;
                in_value = true;
                lx.fill(TokenKind::Operator);
            } else if !in_value && (lx.starts(":") || lx.rest().starts_with(is_ident_start)) {
                // A pseudo-class / pseudo-element in a selector: `:hover`, `::before`.
                lx.bump_while(|ch| ch == ':');
                ident(lx, true);
                lx.fill(TokenKind::Type);
            } else {
                lx.fill(TokenKind::Operator);
            }
            stmt_start = false;
        } else if starts_css_number(lx) {
            css_number(lx);
            stmt_start = false;
        } else if c == '#' {
            lex_css_hash(lx, stmt_start);
            stmt_start = false;
        } else if c == '.' && lx.rest()[1..].starts_with(is_ident_start) {
            lx.bump(1);
            ident(lx, true);
            lx.fill(TokenKind::Type);
            stmt_start = false;
        } else if c == '!' && lx.rest()[1..].starts_with(is_ident_start) {
            lx.bump(1);
            ident(lx, false);
            lx.fill(TokenKind::Keyword);
            stmt_start = false;
        } else if is_css_ident_start(lx) {
            let (start, end) = css_ident(lx);
            let word_is_property = stmt_start && property_ahead(lx);
            if word_is_property {
                property_colon = true;
                lx.fill(TokenKind::Function);
            } else if lx.starts("(") {
                lx.fill(TokenKind::Function);
            } else if selector_line && !in_value && !lx.line[start..end].starts_with("--") {
                lx.fill(TokenKind::Keyword);
            } else {
                lx.skip();
            }
            stmt_start = false;
        } else if is_op(c) {
            // One punctuation char at a time: `(--accent)` must not swallow the `--`.
            lx.bump(c.len_utf8());
            lx.fill(TokenKind::Operator);
            stmt_start = false;
        } else {
            lx.bump(c.len_utf8());
            lx.skip();
            stmt_start = false;
        }
    }
}

fn is_css_ident_start(lx: &Lx) -> bool {
    let rest = lx.rest();
    let mut chars = rest.chars();
    match chars.next() {
        Some(c) if is_ident_start(c) => true,
        // `-webkit-box`, `--custom`.
        Some('-') => chars.next().is_some_and(|n| is_ident_start(n) || n == '-'),
        _ => false,
    }
}

/// An identifier with dashes (`font-family`, `--accent`, `-webkit-box`).
fn css_ident(lx: &mut Lx) -> (usize, usize) {
    let start = lx.pos;
    lx.bump_while(|c| is_ident_cont(c) || c == '-');
    (start, lx.pos)
}

/// The word just consumed is followed by a property colon: `name:` but not `name::` and not
/// `a:hover {` (a `{` after the colon makes it a selector).
fn property_ahead(lx: &Lx) -> bool {
    let rest = lx.rest().trim_start();
    let Some(after) = rest.strip_prefix(':') else {
        return false;
    };
    // Only this declaration counts: a `{` before its `;` or `}` makes it a selector.
    let declaration = after.split([';', '}']).next().unwrap_or("");
    !after.starts_with(':') && !declaration.contains('{')
}

fn starts_css_number(lx: &Lx) -> bool {
    let rest = lx.rest();
    let body = rest.strip_prefix(['-', '+']).unwrap_or(rest);
    let mut chars = body.chars();
    match chars.next() {
        Some(c) if c.is_ascii_digit() => true,
        Some('.') => chars.next().is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// `12`, `-1.5`, `.5`, with its unit (`px`, `rem`, `%`, `deg`).
fn css_number(lx: &mut Lx) {
    if matches!(lx.peek(), Some('-' | '+')) {
        lx.bump(1);
    }
    lx.bump_while(|c| c.is_ascii_digit() || c == '.');
    lx.bump_while(|c| c.is_ascii_alphabetic() || c == '%');
    lx.fill(TokenKind::Number);
}

/// `#id` selector at the start of a statement, a hex color anywhere else.
fn lex_css_hash(lx: &mut Lx, stmt_start: bool) {
    lx.bump(1);
    let digits = lx
        .rest()
        .chars()
        .take_while(char::is_ascii_hexdigit)
        .count();
    let word = lx
        .rest()
        .chars()
        .take_while(|c| is_ident_cont(*c) || *c == '-')
        .count();
    let is_color = !stmt_start && digits == word && matches!(digits, 3 | 4 | 6 | 8);
    lx.bump_while(|c| is_ident_cont(c) || c == '-');
    lx.fill(if is_color {
        TokenKind::Number
    } else {
        TokenKind::Type
    });
}
