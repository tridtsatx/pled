//! Markdown → styled, wrapped ratatui lines, rendered on top of the
//! frontend-neutral [`crate::markdown_ir`] block/inline model.
//!
//! Supported: paragraphs, headings (bold, accent), emphasis/strong, inline code
//! (cyan), fenced code blocks (dim `│` gutter, syntax highlighted when known),
//! bullet and numbered lists (nested, `•`/`1.`), block quotes (dim bar),
//! horizontal rule, links (text + dim URL), tables (rendered only when
//! complete), soft/hard breaks. Unknown constructs degrade to plain text; never
//! drop content.

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use crate::RenderOptions;
pub use crate::markdown_ir::split_stable_tail;
use crate::markdown_ir::{Block, InlineRun, ListItem, parse};
use crate::syntax::{Lexer, token_style};
use crate::theme::ColorMode;
use crate::wrap::{display_width, truncate_spans, truncate_to_width, wrap_line};

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod markdown_tests;

/// Render `source` into wrapped lines for `opts.width`.
pub fn render_markdown(source: &str, opts: &RenderOptions) -> Vec<Line<'static>> {
    let blocks = parse(source);
    let mut writer = MarkdownWriter {
        opts,
        width: opts.width as usize,
        output: Vec::new(),
        prev_was_list_item: false,
    };

    for block in blocks {
        writer.append_block(block);
    }

    writer.finish()
}

struct MarkdownWriter<'a> {
    opts: &'a RenderOptions,
    width: usize,
    output: Vec<Line<'static>>,
    prev_was_list_item: bool,
}

impl MarkdownWriter<'_> {
    fn finish(mut self) -> Vec<Line<'static>> {
        while self
            .output
            .first()
            .is_some_and(|l| l.spans.is_empty() || l.to_string().trim().is_empty())
        {
            self.output.remove(0);
        }
        while self
            .output
            .last()
            .is_some_and(|l| l.spans.is_empty() || l.to_string().trim().is_empty())
        {
            self.output.pop();
        }
        self.output
    }

    fn append_block(&mut self, block: Block) {
        match block {
            Block::List {
                ordered,
                start,
                items,
            } => self.render_list(ordered, start, items, 0),
            other => {
                let block_lines = render_block(other, self.width, self.opts);
                if block_lines.is_empty() {
                    return;
                }
                if !self.output.is_empty() {
                    self.output.push(Line::default());
                }
                self.output.extend(block_lines);
                self.prev_was_list_item = false;
            }
        }
    }

    fn render_list(&mut self, ordered: bool, start: u64, items: Vec<ListItem>, depth: usize) {
        let indent_str = "  ".repeat(depth);
        let bullet = if self.opts.glyphs.ascii { "- " } else { "• " };

        for (idx, item) in items.into_iter().enumerate() {
            if item.blocks.is_empty() {
                continue;
            }
            let number = start + idx as u64;
            let mut iter = item.blocks.into_iter();
            if let Some(first) = iter.next() {
                match first {
                    Block::Paragraph(runs) => {
                        let marker = if ordered {
                            format!("{indent_str}{number}. ")
                        } else {
                            format!("{indent_str}{bullet}")
                        };
                        let marker_width = display_width(&marker);
                        let mut line_spans = vec![Span::styled(marker, self.opts.theme.dim)];
                        line_spans.extend(runs_to_spans(runs, self.opts));
                        let block_lines =
                            wrap_line(Line::from(line_spans), self.width, marker_width);
                        if !block_lines.is_empty() {
                            if !self.output.is_empty() && !self.prev_was_list_item {
                                self.output.push(Line::default());
                            }
                            self.output.extend(block_lines);
                            self.prev_was_list_item = true;
                        }
                    }
                    other => self.append_list_subblock(other, depth),
                }
            }
            for sub in iter {
                self.append_list_subblock(sub, depth);
            }
        }
    }

    fn append_list_subblock(&mut self, block: Block, depth: usize) {
        match block {
            Block::List {
                ordered,
                start,
                items,
            } => self.render_list(ordered, start, items, depth + 1),
            other => self.append_block(other),
        }
    }
}

fn runs_to_spans(runs: Vec<InlineRun>, opts: &RenderOptions) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut active_link: Option<(String, String)> = None;

    let flush_link = |spans: &mut Vec<Span<'static>>, active: &mut Option<(String, String)>| {
        if let Some((url, text)) = active.take()
            && url != text
            && !url.is_empty()
        {
            spans.push(Span::styled(format!(" ({url})"), opts.theme.dim));
        }
    };

    for run in runs {
        match (&mut active_link, &run.link) {
            (Some((cur_url, cur_text)), Some(url)) if cur_url == url => {
                cur_text.push_str(&run.text);
            }
            (_, Some(url)) => {
                flush_link(&mut spans, &mut active_link);
                active_link = Some((url.clone(), run.text.clone()));
            }
            (Some(_), None) => {
                flush_link(&mut spans, &mut active_link);
            }
            (None, None) => {}
        }

        if run.text.is_empty() {
            continue;
        }

        let mut style = if run.code || run.link.is_some() {
            opts.theme.cyan
        } else {
            opts.theme.fg
        };
        if run.bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        if run.italic {
            style = style.add_modifier(Modifier::ITALIC);
        }
        if run.strikethrough {
            style = style.add_modifier(Modifier::CROSSED_OUT);
        }
        spans.push(Span::styled(run.text, style));
    }

    flush_link(&mut spans, &mut active_link);
    spans
}

fn render_quote_inner(
    blocks: Vec<Block>,
    width: usize,
    opts: &RenderOptions,
) -> Vec<Line<'static>> {
    let mut result = Vec::new();
    for b in blocks {
        match b {
            Block::BlockQuote(inner) => {
                result.extend(render_quote_inner(inner, width, opts));
            }
            other => {
                result.extend(render_block(other, width, opts));
            }
        }
    }
    result
}

fn render_block(block: Block, width: usize, opts: &RenderOptions) -> Vec<Line<'static>> {
    match block {
        Block::Paragraph(runs) => wrap_line(Line::from(runs_to_spans(runs, opts)), width, 0),
        Block::Heading { level: _, runs } => {
            let heading_style = opts.theme.accent.add_modifier(Modifier::BOLD);
            let mut spans = runs_to_spans(runs, opts);
            for s in &mut spans {
                s.style = heading_style;
            }
            wrap_line(Line::from(spans), width, 0)
        }
        Block::Code {
            language: _,
            lang,
            text,
            closed: _,
        } => {
            let vline = opts.glyphs.vline;
            let gutter = format!("{vline} ");
            let gutter_width = display_width(&gutter);
            let available_width = width.saturating_sub(gutter_width);
            let mut lexer = if opts.color == ColorMode::Mono {
                None
            } else {
                lang.map(Lexer::for_lang)
            };
            let trimmed = text.strip_suffix('\n').unwrap_or(&text);
            trimmed
                .split('\n')
                .map(|code_line| {
                    let mut spans = vec![Span::styled(gutter.clone(), opts.theme.dim)];
                    let code: Vec<Span<'static>> = match lexer.as_mut() {
                        Some(lx) => lx
                            .lex_line(code_line)
                            .into_iter()
                            .map(|t| {
                                let style = t
                                    .kind
                                    .map(|k| token_style(&opts.theme, k))
                                    .unwrap_or(opts.theme.fg);
                                Span::styled(code_line[t.range].to_string(), style)
                            })
                            .collect(),
                        None => vec![Span::styled(code_line.to_string(), opts.theme.fg)],
                    };
                    spans.extend(truncate_spans(&code, available_width, opts.glyphs.ellipsis));
                    Line::from(spans)
                })
                .collect()
        }
        Block::List {
            ordered,
            start,
            items,
        } => {
            let mut writer = MarkdownWriter {
                opts,
                width,
                output: Vec::new(),
                prev_was_list_item: false,
            };
            writer.render_list(ordered, start, items, 0);
            writer.output
        }
        Block::BlockQuote(blocks) => {
            let prefix = if opts.glyphs.ascii { "> " } else { "▎ " };
            let prefix_width = display_width(prefix);
            let available_width = width.saturating_sub(prefix_width);
            render_quote_inner(blocks, available_width, opts)
                .into_iter()
                .map(|mut wl| {
                    wl.spans
                        .insert(0, Span::styled(prefix.to_string(), opts.theme.dim));
                    wl
                })
                .collect()
        }
        Block::ThematicBreak => {
            vec![Line::from(Span::styled(
                opts.glyphs.hline.repeat(width),
                opts.theme.dim,
            ))]
        }
        Block::Table {
            alignments: _,
            header,
            rows,
        } => {
            let mut all_rows = Vec::with_capacity(usize::from(!header.is_empty()) + rows.len());
            if !header.is_empty() {
                all_rows.push(header);
            }
            all_rows.extend(rows);
            render_table(&all_rows, width, opts)
        }
    }
}

fn render_table(rows: &[Vec<String>], width: usize, opts: &RenderOptions) -> Vec<Line<'static>> {
    if rows.is_empty() {
        return Vec::new();
    }
    let num_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if num_cols == 0 {
        return Vec::new();
    }

    let mut col_widths: Vec<usize> = vec![1; num_cols];
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < num_cols {
                col_widths[i] = col_widths[i].max(display_width(cell));
            }
        }
    }

    let sep_len = if num_cols > 1 { (num_cols - 1) * 3 } else { 0 };
    let available_cells_width = width.saturating_sub(sep_len);

    while col_widths.iter().sum::<usize>() > available_cells_width {
        if let Some((max_idx, _)) = col_widths
            .iter()
            .enumerate()
            .filter(|(_, w)| **w > 1)
            .max_by_key(|(_, w)| **w)
        {
            col_widths[max_idx] -= 1;
        } else {
            break;
        }
    }

    let mut lines = Vec::new();
    let cross = if opts.glyphs.ascii { "+" } else { "┼" };
    let hline = opts.glyphs.hline;
    let vline = opts.glyphs.vline;
    let sep_row = format!("{hline}{cross}{hline}");
    let sep_cell = format!(" {vline} ");

    for (row_idx, row) in rows.iter().enumerate() {
        let mut spans = Vec::new();
        for (col_idx, &col_w) in col_widths.iter().enumerate() {
            if col_idx > 0 {
                spans.push(Span::styled(sep_cell.clone(), opts.theme.dim));
            }
            let cell = row.get(col_idx).map(String::as_str).unwrap_or("");
            let dw = display_width(cell);
            let padded = if dw > col_w {
                truncate_to_width(cell, col_w, true)
            } else {
                let pad = " ".repeat(col_w - dw);
                format!("{cell}{pad}")
            };
            let style = if row_idx == 0 {
                opts.theme.bold
            } else {
                opts.theme.fg
            };
            spans.push(Span::styled(padded, style));
        }
        lines.push(Line::from(spans));

        if row_idx == 0 {
            let separator: String = col_widths
                .iter()
                .map(|&w| opts.glyphs.hline.repeat(w))
                .collect::<Vec<_>>()
                .join(&sep_row);
            lines.push(Line::from(Span::styled(separator, opts.theme.dim)));
        }
    }

    lines
}
