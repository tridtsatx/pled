//! Frontend-neutral markdown intermediate representation and parser.
//!
//! Built on `pulldown-cmark` with tables and strikethrough enabled, producing
//! a ratatui-free block/inline model consumed by both the terminal renderer
//! (`markdown`) and the desktop GUI.

#[path = "markdown_ir_parse.rs"]
mod markdown_ir_parse;

use std::ops::Range;

use pulldown_cmark::{Options, Parser};

use crate::syntax::Lang;

#[cfg(test)]
#[path = "markdown_ir_tests.rs"]
mod markdown_ir_tests;

/// Column alignment in a markdown table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAlignment {
    None,
    Left,
    Center,
    Right,
}

/// A styled inline text run inside a paragraph, heading, or list item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InlineRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub link: Option<String>,
}

impl InlineRun {
    /// Construct an unstyled plain-text run.
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// One item inside an ordered or unordered list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub blocks: Vec<Block>,
}

/// A block-level element in the parsed markdown document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<InlineRun>),
    Heading {
        level: u8,
        runs: Vec<InlineRun>,
    },
    Code {
        /// Raw fence info string (`None` for indented blocks or an empty fence).
        language: Option<String>,
        /// Detected lexer language for syntax highlighting, if known.
        lang: Option<Lang>,
        text: String,
        /// `false` when a fenced code block is still open at EOF (streaming).
        closed: bool,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    BlockQuote(Vec<Block>),
    ThematicBreak,
    Table {
        alignments: Vec<TableAlignment>,
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

/// Parse `markdown` into frontend-neutral block and inline IR.
pub fn parse(markdown: &str) -> Vec<Block> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);

    let mut state = markdown_ir_parse::ParseState::new(markdown);
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        state.handle_event(event, range);
    }
    state.finish()
}

/// Split `source` into a stable prefix (complete blocks) and a mutable tail (the last
/// block, which may still be streaming). Used by the streaming cell so that only the
/// tail is re-rendered on each delta. A fenced code block or table that is not closed
/// makes the whole block part of the tail.
pub fn split_stable_tail(source: &str) -> (&str, &str) {
    let mut search_end = source.len();

    while let Some(pos) = source[..search_end].rfind("\n\n") {
        let split_pos = pos + 2;

        let mut fence_count = 0usize;
        for line in source[..split_pos].lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fence_count += 1;
            }
        }

        if fence_count % 2 == 1 {
            search_end = pos;
            continue;
        }

        let line_before = source[..pos]
            .lines()
            .next_back()
            .map(str::trim)
            .unwrap_or("");
        let line_after = source[split_pos..]
            .lines()
            .next()
            .map(str::trim)
            .unwrap_or("");
        if line_before.starts_with('|') && line_after.starts_with('|') {
            search_end = pos;
            continue;
        }

        return (&source[..split_pos], &source[split_pos..]);
    }

    ("", source)
}

pub(crate) fn is_fence_closed(source: &str, range: Range<usize>, blockquote_depth: usize) -> bool {
    let Some(slice) = source.get(range.clone()) else {
        return true;
    };
    let trimmed = slice.trim_end_matches(['\r', '\n']);
    let mut lines = trimmed.lines();
    let Some(first_line) = lines.next() else {
        return false;
    };
    let Some(last_line) = lines.next_back() else {
        return false;
    };

    let line_start = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let prefix_cols = range.start - line_start;
    let Some((fence_char, fence_len, open_spaces)) = parse_opening_fence(first_line) else {
        return false;
    };
    let opening_indent = prefix_cols + open_spaces;

    is_closing_fence(
        last_line,
        fence_char,
        fence_len,
        opening_indent,
        blockquote_depth,
    )
}

fn parse_opening_fence(line: &str) -> Option<(u8, usize, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] == b' ' {
        i += 1;
    }
    let ch = *bytes.get(i)?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let mut len = 0;
    while i + len < bytes.len() && bytes[i + len] == ch {
        len += 1;
    }
    (len >= 3).then_some((ch, len, i))
}

fn is_closing_fence(
    mut line: &str,
    fence_char: u8,
    fence_len: usize,
    opening_indent: usize,
    blockquote_depth: usize,
) -> bool {
    for _ in 0..blockquote_depth {
        let trimmed = line.trim_start_matches(' ');
        if let Some(rest) = trimmed.strip_prefix('>') {
            line = rest.strip_prefix(' ').unwrap_or(rest);
        } else {
            break;
        }
    }
    let bytes = line.as_bytes();
    let mut spaces = 0;
    while spaces < bytes.len() && bytes[spaces] == b' ' {
        spaces += 1;
    }
    if spaces > opening_indent + 3 {
        return false;
    }
    let mut count = 0;
    while spaces + count < bytes.len() && bytes[spaces + count] == fence_char {
        count += 1;
    }
    if count < fence_len {
        return false;
    }
    bytes[spaces + count..]
        .iter()
        .all(|&b| b == b' ' || b == b'\t')
}
