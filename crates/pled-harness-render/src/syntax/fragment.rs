//! Where a fragment starts. The lexer is line by line and normally starts at the top of
//! a file, but diffs, edit previews and file pages hand it a slice from the middle of a
//! document. For HTML that slice is often the body of a `<script>` or `<style>`, whose
//! opening tag is not in view: without this the whole slice would be lexed as markup text
//! and the embedded JavaScript/CSS would get no colour.
//!
//! The start state is inferred from the slice itself ([`html_start`]); other languages
//! have no embedded bodies and start in the plain state.

use crate::syntax::lang::Lang;
use crate::syntax::lexer::{Block, Lexer};

#[cfg(test)]
#[path = "fragment_tests.rs"]
mod fragment_tests;

/// Words that only JavaScript code has in an HTML slice with no markup.
const JS_WORDS: &[&str] = &[
    "function", "const", "let", "var", "return", "if", "else", "for", "while", "this", "document",
    "console", "await", "async", "switch", "throw", "try", "catch", "typeof",
];

/// The start block of an HTML slice: inside a `<script>` / `<style>` body when the first
/// script/style tag in view is a closing one, or when the slice holds code and no markup.
///
/// ponytail: the markup-free sniff is a word list; an unknown start falls back to plain
/// text, never to a wrong guess about structure, so the worst case is today's behaviour.
pub(crate) fn html_start(sample: &str) -> Option<Block> {
    match first_embed_tag(sample) {
        Some((true, _)) => None,
        Some((false, lang)) => Some(embedded_start(lang)),
        None if has_markup(sample) => None,
        None => sniff_code(sample).map(embedded_start),
    }
}

fn embedded_start(lang: Lang) -> Block {
    Block::Embedded {
        end: if lang == Lang::Css {
            "</style"
        } else {
            "</script"
        },
        inner: Box::new(Lexer::for_lang(lang)),
    }
}

/// The first `<script` / `<style` / `</script` / `</style` tag: `(opens, body language)`.
fn first_embed_tag(sample: &str) -> Option<(bool, Lang)> {
    let bytes = sample.as_bytes();
    let mut at = 0;
    while let Some(off) = sample[at..].find('<') {
        let lt = at + off;
        let (opens, name_at) = match bytes.get(lt + 1) {
            Some(b'/') => (false, lt + 2),
            _ => (true, lt + 1),
        };
        for (name, lang) in [("script", Lang::TypeScript), ("style", Lang::Css)] {
            let end = name_at + name.len();
            let Some(word) = bytes.get(name_at..end) else {
                continue;
            };
            let bounded = bytes
                .get(end)
                .is_none_or(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':')));
            if word.eq_ignore_ascii_case(name.as_bytes()) && bounded {
                return Some((opens, lang));
            }
        }
        at = lt + 1;
    }
    None
}

/// A line that starts with a tag, comment or declaration. A `<` elsewhere is not counted:
/// JavaScript has `i<n` and `'<b>'`, which must not turn a script body into markup.
fn has_markup(sample: &str) -> bool {
    sample.lines().any(|line| {
        line.trim_start()
            .strip_prefix('<')
            .and_then(|rest| rest.bytes().next())
            .is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!' | b'?'))
    })
}

/// JavaScript or CSS for a slice with no markup; `None` for prose.
fn sniff_code(sample: &str) -> Option<Lang> {
    if !sample.contains(['{', '}', ';', '=']) {
        return None;
    }
    let js = sample.contains("=>")
        || sample
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| JS_WORDS.contains(&word));
    if js {
        Some(Lang::TypeScript)
    } else if sample.contains('{') && sample.contains(':') && sample.contains(';') {
        Some(Lang::Css)
    } else {
        None
    }
}
