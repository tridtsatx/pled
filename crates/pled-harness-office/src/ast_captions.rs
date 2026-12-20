//! Caption and formula-number helpers shared by document renderers.
//!
//! Ported from plexify `apps/converter/src/ast.rs`.

use crate::ast::{Block, Run};

/// Default heading above `<figures/>` when no `title` attribute is given.
pub const DEFAULT_FIGURES_TITLE: &str = "Перечень рисунков";

/// Placeholder printed when `<figures/>` finds no figure captions.
pub const EMPTY_FIGURES_TEXT: &str = "Иллюстраций пока нет";

/// One figure caption entry collected for `<figures/>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureEntry {
    pub index: usize,
    pub number: String,
    pub text: String,
}

/// Collect top-level figure captions matching `Рисунок <N> – <title>`.
pub fn figure_entries(children: &[Block]) -> Vec<FigureEntry> {
    children
        .iter()
        .enumerate()
        .filter_map(|(index, b)| match b {
            Block::Paragraph { runs, .. } => {
                let text: String = runs.iter().map(|r| r.text.as_str()).collect();
                let text = text.trim();
                figure_caption_number(text).map(|number| FigureEntry {
                    index,
                    number,
                    text: text.to_string(),
                })
            }
            Block::Heading { .. }
            | Block::List { .. }
            | Block::Toc { .. }
            | Block::Figures { .. }
            | Block::PageBreak
            | Block::Table { .. }
            | Block::Image { .. }
            | Block::Chart { .. }
            | Block::Diagram { .. }
            | Block::ChartSpec { .. }
            | Block::Formula { .. }
            | Block::Quote { .. }
            | Block::Stat { .. }
            | Block::BigNumber { .. }
            | Block::Cards { .. }
            | Block::Price { .. }
            | Block::Cta { .. } => None,
        })
        .collect()
}

fn figure_caption_number(text: &str) -> Option<String> {
    caption_number_after(text, "Рисунок")
}

/// Extract a trailing right-aligned `(N)` formula number paragraph following an image.
pub fn formula_number(next: Option<&Block>) -> Option<String> {
    let Some(Block::Paragraph {
        align: Some(align),
        runs,
    }) = next
    else {
        return None;
    };
    if align != "right" {
        return None;
    }
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    let text = text.trim();
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    let ok = !inner.is_empty()
        && inner.chars().count() <= 16
        && !inner.contains(|c: char| c.is_whitespace() || c == '(' || c == ')');
    ok.then(|| text.to_string())
}

/// Whether `runs` form a `Таблица N – title` caption that must stay with the table below it.
pub fn is_table_caption(runs: &[Run]) -> bool {
    table_caption_number(runs).is_some()
}

/// Extract the number `N` from a `Таблица N – title` caption.
pub fn table_caption_number(runs: &[Run]) -> Option<String> {
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    caption_number_after(&text, "Таблица")
}

fn caption_number_after(text: &str, word: &str) -> Option<String> {
    let rest = skip_caption_space(text);
    let rest = strip_prefix_ci(rest, word)?;
    let rest = skip_caption_space(rest);
    let (number, rest) = caption_number(rest)?;
    let rest = skip_caption_space(rest);
    let mut chars = rest.chars();
    if !chars.next().is_some_and(is_caption_dash) {
        return None;
    }
    let tail = chars.as_str().trim_matches(is_caption_space);
    if tail.is_empty() || tail.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some(number)
}

fn strip_prefix_ci<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let mut rest = s;
    for w in word.chars() {
        let mut it = rest.chars();
        let c = it.next()?;
        if c != w && !c.to_lowercase().eq(w.to_lowercase()) {
            return None;
        }
        rest = it.as_str();
    }
    Some(rest)
}

fn is_caption_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn skip_caption_space(s: &str) -> &str {
    s.trim_start_matches(is_caption_space)
}

fn is_caption_dash(c: char) -> bool {
    matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}')
}

fn is_appendix_letter(c: char) -> bool {
    matches!(c, 'А'..='Я' | 'а'..='я' | 'A'..='Z' | 'a'..='z')
}

fn caption_number(s: &str) -> Option<(String, &str)> {
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let mut number = String::new();
    let mut rest = s;

    let mut probe = s.chars();
    if let Some(letter) = probe.next().filter(|c| is_appendix_letter(*c))
        && let Some(tail) = probe.as_str().strip_prefix('.')
        && digits(tail) > 0
    {
        number.push(letter);
        number.push('.');
        rest = tail;
    }

    let n = digits(rest);
    if n == 0 {
        return None;
    }
    number.push_str(&rest[..n]);
    rest = &rest[n..];

    while let Some(tail) = rest.strip_prefix('.') {
        let n = digits(tail);
        if n == 0 {
            break;
        }
        number.push('.');
        number.push_str(&tail[..n]);
        rest = &tail[n..];
    }
    Some((number, rest))
}
