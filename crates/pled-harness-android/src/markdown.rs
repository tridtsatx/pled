//! The small markdown subset a phone transcript shows: paragraphs, headings, list items,
//! fenced code blocks, and `code` / **bold** inside a line. Everything else stays text.
//!
//! An unterminated fence (a reply still streaming) is a code block that runs to the end.

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod markdown_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanStyle {
    Plain,
    Bold,
    Code,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Span>),
    Heading(Vec<Span>),
    ListItem { marker: String, spans: Vec<Span> },
    Code { lang: String, text: String },
}

pub fn parse(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        if let Some(fence) = trimmed.strip_prefix("```") {
            flush_paragraph(&mut paragraph, &mut blocks);
            let mut code = Vec::new();
            for next in lines.by_ref() {
                if next.trim_start().starts_with("```") {
                    break;
                }
                code.push(next);
            }
            blocks.push(Block::Code {
                lang: fence.trim().to_string(),
                text: code.join("\n"),
            });
        } else if trimmed.is_empty() {
            flush_paragraph(&mut paragraph, &mut blocks);
        } else if let Some(heading) = heading(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(Block::Heading(inline(heading)));
        } else if let Some((marker, item)) = list_item(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(Block::ListItem {
                marker,
                spans: inline(item),
            });
        } else {
            paragraph.push(line);
        }
    }
    flush_paragraph(&mut paragraph, &mut blocks);
    blocks
}

fn flush_paragraph(paragraph: &mut Vec<&str>, blocks: &mut Vec<Block>) {
    if !paragraph.is_empty() {
        blocks.push(Block::Paragraph(inline(&paragraph.join("\n"))));
        paragraph.clear();
    }
}

/// `## Title` (one to six hashes and a space): the title.
fn heading(line: &str) -> Option<&str> {
    let hashes = line.bytes().take_while(|&byte| byte == b'#').count();
    (1..=6).contains(&hashes).then_some(())?;
    line[hashes..].strip_prefix(' ').map(str::trim)
}

/// `- item`, `* item`, `+ item` and `12. item`: the marker to draw and the item's text.
fn list_item(line: &str) -> Option<(String, &str)> {
    if let Some(item) = ["- ", "* ", "+ "]
        .iter()
        .find_map(|marker| line.strip_prefix(marker))
    {
        return Some(("•".to_string(), item.trim()));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = line[digits..].strip_prefix(". ")?;
    (1..=3)
        .contains(&digits)
        .then(|| (format!("{}.", &line[..digits]), rest.trim()))
}

fn inline(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let flush = |plain: &mut String, spans: &mut Vec<Span>| {
        if !plain.is_empty() {
            spans.push(Span {
                text: std::mem::take(plain),
                style: SpanStyle::Plain,
            });
        }
    };
    while let Some(ch) = rest.chars().next() {
        let marked = if rest.starts_with("**") {
            delimited(rest, "**").map(|(inner, after)| (inner, after, SpanStyle::Bold))
        } else if ch == '`' {
            delimited(rest, "`").map(|(inner, after)| (inner, after, SpanStyle::Code))
        } else {
            None
        };
        if let Some((inner, after, style)) = marked {
            flush(&mut plain, &mut spans);
            spans.push(Span {
                text: inner.to_string(),
                style,
            });
            rest = after;
        } else {
            plain.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    flush(&mut plain, &mut spans);
    spans
}

/// `rest` starts with `mark`: the text up to the closing `mark` on the same line, and what follows.
fn delimited<'a>(rest: &'a str, mark: &str) -> Option<(&'a str, &'a str)> {
    let body = &rest[mark.len()..];
    let end = body.find(mark)?;
    let inner = &body[..end];
    (!inner.is_empty() && !inner.contains('\n')).then(|| (inner, &body[end + mark.len()..]))
}
