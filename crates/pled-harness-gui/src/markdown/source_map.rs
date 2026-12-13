//! Source-range alignment and bidirectional offset mapping between parsed `markdown_ir`
//! blocks and the original markdown text.

use std::ops::Range;

use gpui::SharedString;
use pled_harness_render::markdown_ir::{Block, InlineRun, ListItem};

use super::model::{
    InlineSpan, LeafKind, PreparedBlock, PreparedLink, SelectableLeaf, SourceMapping,
};
use super::source_scan::{
    OpenSpan, SpanKind, advance_past_newline, align_run_in_window, extend_mappings,
    find_code_line_start, find_paragraph_end, finish_open_span, next_line_end, open_started_spans,
    skip_block_prefix, starts_with_line_break, strip_blockquote_prefixes,
};

/// Prepares `ir_blocks` parsed from `chunk` (located at `base_offset` inside the full
/// document source), returning the prepared blocks and the next free global leaf index.
pub(crate) fn prepare_blocks(
    chunk: &str,
    base_offset: usize,
    first_leaf: usize,
    ir_blocks: Vec<Block>,
) -> (Vec<PreparedBlock>, usize) {
    let mut aligner = Aligner {
        chunk,
        base_offset,
        cursor: 0,
        next_leaf: first_leaf,
    };

    let mut prepared = Vec::with_capacity(ir_blocks.len());
    for block in ir_blocks {
        let block_first_leaf = aligner.next_leaf;
        let block_start = aligner.skip_blank_lines(aligner.cursor);
        let mut leaves = Vec::new();
        aligner.collect_block(&block, 0, None, &mut leaves);
        let block_end = aligner.cursor.max(block_start);
        prepared.push(PreparedBlock {
            ir: block,
            first_leaf: block_first_leaf,
            leaves,
            source_range: (base_offset + block_start)..(base_offset + block_end),
        });
    }

    (prepared, aligner.next_leaf)
}

/// Maps a rendered plain-text byte offset (used as a selection start) to its global
/// markdown source byte offset.
pub fn rendered_to_source_start(
    mappings: &[SourceMapping],
    rendered_index: usize,
    fallback_end: usize,
) -> usize {
    if mappings.is_empty() {
        return fallback_end;
    }

    let ix = mappings.partition_point(|m| m.rendered_end() <= rendered_index);
    if let Some(mapping) = mappings.get(ix) {
        if rendered_index >= mapping.rendered_start {
            let delta = (rendered_index - mapping.rendered_start).min(mapping.len);
            mapping.source_start + delta
        } else {
            mapping.source_start
        }
    } else {
        fallback_end
    }
}

/// Maps an exclusive rendered plain-text byte offset (used as a selection end) to its
/// global markdown source byte offset.
///
/// When `rendered_index` lands exactly on the boundary after stripped syntax (e.g. the
/// closing `**` of `**bold**`), this returns the end of the preceding content run rather
/// than jumping past the closing delimiter.
pub fn rendered_to_source_end(
    mappings: &[SourceMapping],
    rendered_index: usize,
    fallback_end: usize,
) -> usize {
    if mappings.is_empty() {
        return fallback_end;
    }
    if rendered_index == 0 {
        return mappings[0].source_start;
    }

    let ix = mappings.partition_point(|m| m.rendered_start < rendered_index);
    if let Some(prev_ix) = ix.checked_sub(1) {
        let mapping = mappings[prev_ix];
        let delta = (rendered_index - mapping.rendered_start).min(mapping.len);
        mapping.source_start + delta
    } else {
        mappings[0].source_start
    }
}

/// Maps a global markdown source byte offset back to a rendered plain-text byte offset.
pub fn source_to_rendered(
    mappings: &[SourceMapping],
    source_index: usize,
    rendered_len: usize,
) -> usize {
    if mappings.is_empty() {
        return rendered_len;
    }

    let ix = mappings.partition_point(|m| m.source_end() <= source_index);
    if let Some(mapping) = mappings.get(ix) {
        if source_index >= mapping.source_start {
            let delta = (source_index - mapping.source_start).min(mapping.len);
            (mapping.rendered_start + delta).min(rendered_len)
        } else {
            mapping.rendered_start.min(rendered_len)
        }
    } else {
        rendered_len
    }
}

#[derive(Clone, Copy)]
struct ListContext {
    ordered: bool,
    index: u64,
    depth: usize,
}

struct Aligner<'a> {
    chunk: &'a str,
    base_offset: usize,
    cursor: usize,
    next_leaf: usize,
}

impl<'a> Aligner<'a> {
    fn collect_block(
        &mut self,
        block: &Block,
        blockquote_depth: usize,
        list_ctx: Option<ListContext>,
        leaves: &mut Vec<SelectableLeaf>,
    ) {
        match block {
            Block::Paragraph(runs) => {
                let kind = if let Some(ctx) = list_ctx {
                    LeafKind::ListItem {
                        ordered: ctx.ordered,
                        index: ctx.index,
                        depth: ctx.depth,
                    }
                } else if blockquote_depth > 0 {
                    LeafKind::BlockQuote {
                        depth: blockquote_depth,
                    }
                } else {
                    LeafKind::Paragraph
                };
                leaves.push(self.prepare_inline_leaf(runs, kind));
            }
            Block::Heading { level, runs } => {
                leaves.push(self.prepare_inline_leaf(runs, LeafKind::Heading { level: *level }));
            }
            Block::Code {
                language,
                lang: _,
                text,
                closed,
            } => {
                leaves.push(self.prepare_code_leaf(
                    language.clone(),
                    text,
                    *closed,
                    blockquote_depth,
                ));
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                let depth = list_ctx.map_or(0, |ctx| ctx.depth + 1);
                for (offset, item) in items.iter().enumerate() {
                    let item_ctx = ListContext {
                        ordered: *ordered,
                        index: start.saturating_add(offset as u64),
                        depth,
                    };
                    self.collect_list_item(item, blockquote_depth, item_ctx, leaves);
                }
            }
            Block::BlockQuote(inner) => {
                for child in inner {
                    self.collect_block(child, blockquote_depth + 1, list_ctx, leaves);
                }
            }
            Block::ThematicBreak => {
                let pos = self.skip_blank_lines(self.cursor);
                let end = next_line_end(self.chunk, pos);
                self.cursor = advance_past_newline(self.chunk, end);
            }
            Block::Table {
                alignments: _,
                header,
                rows,
            } => {
                self.prepare_table_leaves(header, rows, leaves);
            }
        }
    }

    fn collect_list_item(
        &mut self,
        item: &ListItem,
        blockquote_depth: usize,
        item_ctx: ListContext,
        leaves: &mut Vec<SelectableLeaf>,
    ) {
        for (ix, child) in item.blocks.iter().enumerate() {
            let ctx = if ix == 0 || matches!(child, Block::List { .. }) {
                Some(item_ctx)
            } else {
                None
            };
            self.collect_block(child, blockquote_depth, ctx, leaves);
        }
    }

    fn prepare_inline_leaf(&mut self, runs: &[InlineRun], kind: LeafKind) -> SelectableLeaf {
        let leaf_index = self.next_leaf;
        self.next_leaf += 1;

        let leaf_start = self.skip_blank_lines(self.cursor);
        self.cursor = skip_block_prefix(self.chunk, leaf_start, &kind);

        let mut plain_text = String::new();
        let mut links: Vec<PreparedLink> = Vec::new();
        let mut code_ranges: Vec<Range<usize>> = Vec::new();
        let mut source_mappings: Vec<SourceMapping> = Vec::new();
        let mut inline_spans: Vec<InlineSpan> = Vec::new();
        let mut open_spans: Vec<OpenSpan> = Vec::new();
        let mut aligned = true;

        for (run_ix, run) in runs.iter().enumerate() {
            let rendered_start = plain_text.len();
            plain_text.push_str(&run.text);
            let rendered_end = plain_text.len();

            if run.code && rendered_start < rendered_end {
                code_ranges.push(rendered_start..rendered_end);
            }

            if let Some(url) = &run.link
                && rendered_start < rendered_end
            {
                if let Some(prev) = links.last_mut()
                    && prev.url.as_ref() == url.as_str()
                    && prev.range.end == rendered_start
                {
                    prev.range.end = rendered_end;
                } else {
                    links.push(PreparedLink {
                        range: rendered_start..rendered_end,
                        url: SharedString::from(url),
                    });
                }
            }

            let is_soft_break_space = run.text == " "
                && !run.bold
                && !run.italic
                && !run.strikethrough
                && !run.code
                && starts_with_line_break(&self.chunk[self.cursor..]);

            if !is_soft_break_space {
                self.close_ended_spans(run, &mut open_spans, &mut inline_spans, &mut aligned);
            } else if let Some(next) = runs.get(run_ix + 1) {
                self.close_ended_spans(next, &mut open_spans, &mut inline_spans, &mut aligned);
            }

            if run.text.is_empty() {
                continue;
            }

            let gap_start = self.cursor;
            let search_limit = find_paragraph_end(self.chunk, gap_start);
            let require_backtick = run.code && !open_spans.iter().any(|s| s.kind == SpanKind::Code);
            if let Some((match_start, match_end, run_mappings)) = align_run_in_window(
                self.chunk,
                gap_start,
                search_limit,
                &run.text,
                rendered_start,
                self.base_offset,
                require_backtick,
            ) {
                if !is_soft_break_space {
                    open_started_spans(self.chunk, run, gap_start, match_start, &mut open_spans);
                }
                for span in &mut open_spans {
                    span.content_end = span.content_end.max(match_end);
                }
                extend_mappings(&mut source_mappings, run_mappings);
                self.cursor = match_end;
            } else {
                aligned = false;
            }
        }

        while let Some(open) = open_spans.pop() {
            finish_open_span(
                self.chunk,
                self.base_offset,
                &mut self.cursor,
                open,
                &mut open_spans,
                &mut inline_spans,
                &mut aligned,
            );
        }

        if matches!(kind, LeafKind::Heading { .. }) {
            self.advance_past_heading_closing_hashes();
            self.advance_past_setext_underline();
        }

        let leaf_end = self.cursor.max(leaf_start);
        SelectableLeaf {
            index: leaf_index,
            kind,
            plain_text: SharedString::from(plain_text),
            runs: runs.to_vec(),
            links,
            code_ranges,
            source_range: (self.base_offset + leaf_start)..(self.base_offset + leaf_end),
            source_mappings,
            inline_spans,
            aligned,
        }
    }

    fn close_ended_spans(
        &mut self,
        run: &InlineRun,
        open_spans: &mut Vec<OpenSpan>,
        inline_spans: &mut Vec<InlineSpan>,
        aligned: &mut bool,
    ) {
        let mut idx = open_spans.len();
        while idx > 0 {
            idx -= 1;
            let still_active = match open_spans[idx].kind {
                SpanKind::Bold => run.bold,
                SpanKind::Italic => run.italic,
                SpanKind::Strikethrough => run.strikethrough,
                SpanKind::Code => run.code,
                SpanKind::Link => open_spans[idx].link_url == run.link,
            };
            if !still_active {
                let open = open_spans.remove(idx);
                finish_open_span(
                    self.chunk,
                    self.base_offset,
                    &mut self.cursor,
                    open,
                    open_spans,
                    inline_spans,
                    aligned,
                );
            }
        }
    }

    fn prepare_code_leaf(
        &mut self,
        language: Option<String>,
        text: &str,
        closed: bool,
        blockquote_depth: usize,
    ) -> SelectableLeaf {
        let leaf_index = self.next_leaf;
        self.next_leaf += 1;

        let block_start = self.skip_blank_lines(self.cursor);
        let mut pos = block_start;
        let mut source_mappings = Vec::new();
        let mut aligned = true;

        let line_end = next_line_end(self.chunk, pos);
        let first_line = &self.chunk[pos..line_end];
        let trimmed_first = strip_blockquote_prefixes(first_line, blockquote_depth).trim_start();
        let is_fenced = trimmed_first.starts_with("```") || trimmed_first.starts_with("~~~");

        if is_fenced {
            pos = advance_past_newline(self.chunk, line_end);
        }

        let mut rendered_offset = 0usize;
        if !text.is_empty() {
            for piece in text.split_inclusive('\n') {
                let piece_no_nl = piece.strip_suffix('\n').unwrap_or(piece);
                let piece_no_cr = piece_no_nl.strip_suffix('\r').unwrap_or(piece_no_nl);
                let line_finish = next_line_end(self.chunk, pos);
                let raw_line = &self.chunk[pos..line_finish];

                if let Some(rel) =
                    find_code_line_start(raw_line, piece_no_cr, blockquote_depth, is_fenced)
                {
                    let src_start = pos + rel;
                    if !piece_no_cr.is_empty() {
                        source_mappings.push(SourceMapping {
                            rendered_start: rendered_offset,
                            source_start: self.base_offset + src_start,
                            len: piece_no_cr.len(),
                        });
                    }
                    let next_pos = advance_past_newline(self.chunk, line_finish);
                    if piece.ends_with('\n') && line_finish < self.chunk.len() {
                        source_mappings.push(SourceMapping {
                            rendered_start: rendered_offset + piece_no_cr.len(),
                            source_start: self.base_offset + line_finish,
                            len: 1,
                        });
                    }
                    pos = next_pos;
                } else {
                    aligned = false;
                }
                rendered_offset += piece.len();
            }
        }

        if is_fenced {
            if closed {
                let close_end = next_line_end(self.chunk, pos);
                let close_line =
                    strip_blockquote_prefixes(&self.chunk[pos..close_end], blockquote_depth)
                        .trim_start();
                if close_line.starts_with("```") || close_line.starts_with("~~~") {
                    pos = close_end;
                }
            } else {
                pos = self.chunk.len();
            }
        }

        self.cursor = pos.max(block_start);
        SelectableLeaf {
            index: leaf_index,
            kind: LeafKind::Code { language, closed },
            plain_text: SharedString::from(text),
            runs: Vec::new(),
            links: Vec::new(),
            code_ranges: Vec::new(),
            source_range: (self.base_offset + block_start)..(self.base_offset + self.cursor),
            source_mappings,
            inline_spans: Vec::new(),
            aligned,
        }
    }

    fn prepare_table_leaves(
        &mut self,
        header: &[String],
        rows: &[Vec<String>],
        leaves: &mut Vec<SelectableLeaf>,
    ) {
        let col_count = header
            .len()
            .max(rows.iter().map(Vec::len).max().unwrap_or(0));

        self.cursor = self.skip_blank_lines(self.cursor);
        if !header.is_empty() {
            let line_start = self.cursor;
            let line_end = next_line_end(self.chunk, self.cursor);
            for (col, cell) in header.iter().enumerate() {
                leaves.push(self.prepare_table_cell(
                    cell,
                    0,
                    col,
                    true,
                    col_count,
                    line_start..line_end,
                ));
            }
            self.cursor = advance_past_newline(self.chunk, line_end);
            let delim_end = next_line_end(self.chunk, self.cursor);
            self.cursor = advance_past_newline(self.chunk, delim_end);
        }

        for (row_ix, row) in rows.iter().enumerate() {
            let line_start = self.cursor;
            let line_end = next_line_end(self.chunk, self.cursor);
            for (col, cell) in row.iter().enumerate() {
                leaves.push(self.prepare_table_cell(
                    cell,
                    row_ix + 1,
                    col,
                    false,
                    col_count,
                    line_start..line_end,
                ));
            }
            self.cursor = advance_past_newline(self.chunk, line_end);
        }
    }

    fn prepare_table_cell(
        &mut self,
        cell: &str,
        row: usize,
        col: usize,
        is_header: bool,
        col_count: usize,
        line_range: Range<usize>,
    ) -> SelectableLeaf {
        let leaf_index = self.next_leaf;
        self.next_leaf += 1;

        let line_end = line_range.end;
        let search_start = self.cursor.min(line_end);
        let mut source_mappings = Vec::new();
        let mut aligned = true;
        let (src_start, src_end) = if cell.is_empty() {
            (search_start, search_start)
        } else if let Some((ms, me, maps)) = align_run_in_window(
            self.chunk,
            search_start,
            line_end,
            cell,
            0,
            self.base_offset,
            false,
        ) {
            source_mappings = maps;
            self.cursor = me;
            (ms, me)
        } else {
            aligned = false;
            (search_start, search_start)
        };

        let range_start = if col == 0 {
            line_range.start
        } else {
            src_start
        };
        let range_end = if col + 1 == col_count {
            line_end
        } else {
            src_end
        };

        SelectableLeaf {
            index: leaf_index,
            kind: LeafKind::TableCell {
                row,
                col,
                is_header,
                col_count,
            },
            plain_text: SharedString::from(cell),
            runs: Vec::new(),
            links: Vec::new(),
            code_ranges: Vec::new(),
            source_range: (self.base_offset + range_start)..(self.base_offset + range_end),
            source_mappings,
            inline_spans: Vec::new(),
            aligned,
        }
    }

    fn advance_past_heading_closing_hashes(&mut self) {
        let line_end = next_line_end(self.chunk, self.cursor);
        let rest = &self.chunk[self.cursor..line_end];
        if rest
            .bytes()
            .all(|b| b == b' ' || b == b'\t' || b == b'#' || b == b'\r')
        {
            self.cursor = line_end;
        }
    }

    fn advance_past_setext_underline(&mut self) {
        let next_line_start =
            advance_past_newline(self.chunk, next_line_end(self.chunk, self.cursor));
        if next_line_start >= self.chunk.len() {
            return;
        }
        let underline_end = next_line_end(self.chunk, next_line_start);
        let trimmed = self.chunk[next_line_start..underline_end].trim();
        let is_setext = !trimmed.is_empty()
            && (trimmed.bytes().all(|b| b == b'=') || trimmed.bytes().all(|b| b == b'-'));
        if is_setext {
            self.cursor = underline_end;
        }
    }

    fn skip_blank_lines(&self, mut pos: usize) -> usize {
        let bytes = self.chunk.as_bytes();
        while pos < bytes.len() {
            let line_end = next_line_end(self.chunk, pos);
            if self.chunk[pos..line_end].trim().is_empty() {
                pos = advance_past_newline(self.chunk, line_end);
            } else {
                break;
            }
        }
        pos
    }
}

#[cfg(test)]
#[path = "source_map_tests.rs"]
mod source_map_tests;
