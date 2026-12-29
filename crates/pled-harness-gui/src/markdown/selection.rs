//! Cross-block document selection model and plain-text / balanced-markdown extraction.
//!
//! Delimiter snapping and inline rebalancing follow the approach of Zed's
//! `crates/markdown/src/selection.rs`, adapted to `(block, offset)` document coordinates
//! over [`MarkdownDocument`].

use std::fmt::Write as _;
use std::ops::Range;

use pled_harness_render::markdown_ir::InlineRun;

use super::model::{InlineSpan, LeafKind, MarkdownDocument, SelectableLeaf};
use super::source_map::{rendered_to_source_end, rendered_to_source_start};

/// Position within a [`MarkdownDocument`] in leaf-block coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocPosition {
    /// Zero-based index into the document's flattened [`SelectableLeaf`] sequence.
    pub block: usize,
    /// UTF-8 byte offset within the leaf's rendered `plain_text`.
    pub offset: usize,
}

impl DocPosition {
    /// Creates a new document position.
    pub const fn new(block: usize, offset: usize) -> Self {
        Self { block, offset }
    }
}

/// Ordered, half-open range `[start, end)` in document coordinates (`start <= end`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocRange {
    pub start: DocPosition,
    pub end: DocPosition,
}

impl DocRange {
    /// Constructs a normalized range with `start <= end`.
    pub fn new(a: DocPosition, b: DocPosition) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// Returns `true` if the range selects zero bytes.
    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }

    /// Returns the byte slice of `block_ix` (whose text has `block_len` bytes) covered by
    /// this selection, or `None` if this block is not selected.
    pub fn block_range(self, block_ix: usize, block_len: usize) -> Option<Range<usize>> {
        if self.is_empty() || block_ix < self.start.block || block_ix > self.end.block {
            return None;
        }
        let start = if block_ix == self.start.block {
            self.start.offset.min(block_len)
        } else {
            0
        };
        let end = if block_ix == self.end.block {
            self.end.offset.min(block_len)
        } else {
            block_len
        };
        (start < end).then_some(start..end)
    }
}

/// Granularity active during a pointer drag gesture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    #[default]
    Character,
    Word(DocRange),
    Paragraph(DocRange),
}

/// Interactive cross-block selection state for a markdown view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    anchor: DocPosition,
    head: DocPosition,
    dragging: bool,
    mode: SelectionMode,
}

impl Selection {
    /// Returns `true` when there is no non-empty selection.
    pub fn is_empty(&self) -> bool {
        self.range().is_none()
    }

    /// Returns `true` while the user is actively dragging a pointer selection.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// The fixed origin of the current selection.
    pub fn anchor(&self) -> DocPosition {
        self.anchor
    }

    /// The movable active endpoint of the current selection.
    pub fn head(&self) -> DocPosition {
        self.head
    }

    /// Normalized non-empty selection range, or `None` if empty.
    pub fn range(&self) -> Option<DocRange> {
        let range = DocRange::new(self.anchor, self.head);
        (!range.is_empty()).then_some(range)
    }

    /// Byte range within `block_ix` covered by the current selection.
    pub fn block_range(&self, block_ix: usize, block_len: usize) -> Option<Range<usize>> {
        self.range()?.block_range(block_ix, block_len)
    }

    /// Begins a character-level drag selection at `pos`.
    pub fn start_char(&mut self, pos: DocPosition) {
        self.anchor = pos;
        self.head = pos;
        self.dragging = true;
        self.mode = SelectionMode::Character;
    }

    /// Extends the current selection via Shift+Click while preserving `anchor`.
    pub fn extend_shift(&mut self, pos: DocPosition) {
        self.head = pos;
        self.dragging = true;
        self.mode = SelectionMode::Character;
    }

    /// Begins a word-level drag selection (double-click) around `pos`.
    pub fn start_word(&mut self, pos: DocPosition, doc: &MarkdownDocument) {
        let word = word_doc_range(doc, pos);
        self.anchor = word.start;
        self.head = word.end;
        self.dragging = true;
        self.mode = SelectionMode::Word(word);
    }

    /// Begins a paragraph/block-level drag selection (triple-click) covering `block_ix`.
    pub fn start_paragraph(&mut self, block_ix: usize, doc: &MarkdownDocument) {
        let para = paragraph_doc_range(doc, block_ix);
        self.anchor = para.start;
        self.head = para.end;
        self.dragging = true;
        self.mode = SelectionMode::Paragraph(para);
    }

    /// Begins a triple-click selection: a single line inside code blocks, or the whole
    /// leaf/paragraph for prose blocks.
    pub fn start_line_or_paragraph(&mut self, pos: DocPosition, doc: &MarkdownDocument) {
        let unit = line_or_paragraph_doc_range(doc, pos);
        self.anchor = unit.start;
        self.head = unit.end;
        self.dragging = true;
        self.mode = SelectionMode::Paragraph(unit);
    }

    /// Selects the entire document from the start of block 0 to the end of the last block.
    pub fn select_all(&mut self, doc: &MarkdownDocument) {
        let count = doc.leaf_count();
        if count == 0 {
            self.clear();
            return;
        }
        let last_ix = count - 1;
        let last_len = doc.leaf(last_ix).map_or(0, SelectableLeaf::text_len);
        self.anchor = DocPosition::new(0, 0);
        self.head = DocPosition::new(last_ix, last_len);
        self.dragging = false;
        self.mode = SelectionMode::Character;
    }

    /// Updates the drag endpoint according to the active [`SelectionMode`].
    pub fn update_drag(&mut self, pos: DocPosition, doc: &MarkdownDocument) {
        if !self.dragging {
            return;
        }
        match self.mode {
            SelectionMode::Character => {
                self.head = pos;
            }
            SelectionMode::Word(orig) => {
                let target = word_doc_range(doc, pos);
                if pos < orig.start {
                    self.anchor = orig.end;
                    self.head = target.start;
                } else if pos >= orig.end {
                    self.anchor = orig.start;
                    self.head = target.end;
                } else {
                    self.anchor = orig.start;
                    self.head = orig.end;
                }
            }
            SelectionMode::Paragraph(orig) => {
                let target = line_or_paragraph_doc_range(doc, pos);
                if pos < orig.start {
                    self.anchor = orig.end;
                    self.head = target.start;
                } else if pos >= orig.end {
                    self.anchor = orig.start;
                    self.head = target.end;
                } else {
                    self.anchor = orig.start;
                    self.head = orig.end;
                }
            }
        }
    }

    /// Ends the active drag gesture while keeping the resulting selection.
    pub fn finish_drag(&mut self) {
        self.dragging = false;
    }

    /// Clears the selection completely.
    pub fn clear(&mut self) {
        self.anchor = DocPosition::default();
        self.head = DocPosition::default();
        self.dragging = false;
        self.mode = SelectionMode::Character;
    }

    /// Clamps selection endpoints to remain valid after streaming updates or content changes.
    pub fn clamp_to_document(&mut self, doc: &MarkdownDocument) {
        let count = doc.leaf_count();
        if count == 0 {
            self.clear();
            return;
        }
        self.anchor = clamp_position(self.anchor, doc);
        self.head = clamp_position(self.head, doc);
        match &mut self.mode {
            SelectionMode::Character => {}
            SelectionMode::Word(orig) | SelectionMode::Paragraph(orig) => {
                orig.start = clamp_position(orig.start, doc);
                orig.end = clamp_position(orig.end, doc);
                if orig.start > orig.end {
                    std::mem::swap(&mut orig.start, &mut orig.end);
                }
            }
        }
    }
}

fn clamp_position(pos: DocPosition, doc: &MarkdownDocument) -> DocPosition {
    let count = doc.leaf_count();
    if count == 0 {
        return DocPosition::default();
    }
    let block = pos.block.min(count - 1);
    let offset = doc.leaf(block).map_or(0, |leaf| {
        let text = leaf.plain_text.as_ref();
        text.floor_char_boundary(pos.offset.min(text.len()))
    });
    DocPosition::new(block, offset)
}

fn word_doc_range(doc: &MarkdownDocument, pos: DocPosition) -> DocRange {
    let clamped = clamp_position(pos, doc);
    let Some(leaf) = doc.leaf(clamped.block) else {
        return DocRange::new(clamped, clamped);
    };
    let word = surrounding_word_range(leaf.plain_text.as_ref(), clamped.offset);
    DocRange::new(
        DocPosition::new(clamped.block, word.start),
        DocPosition::new(clamped.block, word.end),
    )
}

fn paragraph_doc_range(doc: &MarkdownDocument, block_ix: usize) -> DocRange {
    let count = doc.leaf_count();
    if count == 0 {
        return DocRange::default();
    }
    let block = block_ix.min(count - 1);
    let len = doc.leaf(block).map_or(0, SelectableLeaf::text_len);
    DocRange::new(DocPosition::new(block, 0), DocPosition::new(block, len))
}

fn line_or_paragraph_doc_range(doc: &MarkdownDocument, pos: DocPosition) -> DocRange {
    let count = doc.leaf_count();
    if count == 0 {
        return DocRange::default();
    }
    let block = pos.block.min(count - 1);
    let Some(leaf) = doc.leaf(block) else {
        return DocRange::default();
    };
    if matches!(leaf.kind, LeafKind::Code { .. }) {
        let text = leaf.plain_text.as_ref();
        let offset = text.floor_char_boundary(pos.offset.min(text.len()));
        let spans = super::layout::code_line_spans(text);
        let range = spans
            .iter()
            .enumerate()
            .find(|(ix, _)| {
                let next_start = spans.get(ix + 1).map_or(text.len() + 1, |next| next.start);
                offset < next_start
            })
            .map_or(0..text.len(), |(_, span)| span.clone());
        DocRange::new(
            DocPosition::new(block, range.start),
            DocPosition::new(block, range.end),
        )
    } else {
        paragraph_doc_range(doc, block)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CharKind {
    Whitespace,
    Punctuation,
    Word,
}

fn classify_char(ch: char) -> CharKind {
    if ch.is_whitespace() {
        CharKind::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharKind::Word
    } else {
        CharKind::Punctuation
    }
}

/// Computes the UTF-8 byte range of the word (or punctuation/whitespace run) surrounding
/// `byte_offset` in `text`.
pub fn surrounding_word_range(text: &str, byte_offset: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let pivot = text.floor_char_boundary(byte_offset.min(text.len()));
    let prev_kind = text[..pivot].chars().next_back().map(classify_char);
    let next_kind = text[pivot..].chars().next().map(classify_char);
    let Some(target_kind) = prev_kind.max(next_kind) else {
        return pivot..pivot;
    };

    let mut start = pivot;
    for ch in text[..pivot].chars().rev() {
        if classify_char(ch) == target_kind {
            start -= ch.len_utf8();
        } else {
            break;
        }
    }

    let mut end = pivot;
    for ch in text[pivot..].chars() {
        if classify_char(ch) == target_kind {
            end += ch.len_utf8();
        } else {
            break;
        }
    }

    start..end
}

/// Extracts `range` from `doc` as plain text, joining cells on the same table row with
/// `\t`, adjacent table rows / list items with `\n`, and separate blocks with `\n\n`.
pub fn extract_plain_text(doc: &MarkdownDocument, range: DocRange) -> String {
    if range.is_empty() || doc.leaf_count() == 0 {
        return String::new();
    }

    let last_block = range.end.block.min(doc.leaf_count() - 1);
    let mut out = String::new();
    let mut prev_kind: Option<&LeafKind> = None;

    for block_ix in range.start.block..=last_block {
        let Some(leaf) = doc.leaf(block_ix) else {
            continue;
        };
        let text = leaf.plain_text.as_ref();
        let Some(slice_range) = range.block_range(block_ix, text.len()) else {
            continue;
        };
        let start = text.floor_char_boundary(slice_range.start);
        let end = text.ceil_char_boundary(slice_range.end);
        if start >= end {
            continue;
        }

        if let Some(prev) = prev_kind {
            out.push_str(plain_separator(prev, &leaf.kind));
        }
        out.push_str(&text[start..end]);
        prev_kind = Some(&leaf.kind);
    }

    out
}

fn plain_separator(prev: &LeafKind, next: &LeafKind) -> &'static str {
    match prev {
        LeafKind::TableCell { row: r1, .. } => match next {
            LeafKind::TableCell { row: r2, .. } => {
                if r1 == r2 {
                    "\t"
                } else {
                    "\n"
                }
            }
            LeafKind::Paragraph
            | LeafKind::Heading { .. }
            | LeafKind::ListItem { .. }
            | LeafKind::BlockQuote { .. }
            | LeafKind::Code { .. } => "\n\n",
        },
        LeafKind::ListItem { .. } => match next {
            LeafKind::ListItem { .. } => "\n",
            LeafKind::Paragraph
            | LeafKind::Heading { .. }
            | LeafKind::BlockQuote { .. }
            | LeafKind::Code { .. }
            | LeafKind::TableCell { .. } => "\n\n",
        },
        LeafKind::Paragraph
        | LeafKind::Heading { .. }
        | LeafKind::BlockQuote { .. }
        | LeafKind::Code { .. } => "\n\n",
    }
}

/// Extracts `range` from `doc` as balanced markdown.
///
/// Uses tracked source byte ranges and Zed-style delimiter snapping/rebalancing when
/// boundaries are source-aligned, and falls back to IR serialization otherwise.
/// Selections strictly inside a single inline code span or fenced code block return plain
/// code without wrapping delimiters.
pub fn extract_markdown(doc: &MarkdownDocument, range: DocRange) -> String {
    if range.is_empty() || doc.leaf_count() == 0 {
        return String::new();
    }

    let last_block = range.end.block.min(doc.leaf_count() - 1);
    let (Some(start_leaf), Some(end_leaf)) = (doc.leaf(range.start.block), doc.leaf(last_block))
    else {
        return String::new();
    };

    // Single code block or single table cell copies raw text without surrounding fence/pipes.
    if start_leaf.index == end_leaf.index
        && matches!(
            start_leaf.kind,
            LeafKind::Code { .. } | LeafKind::TableCell { .. }
        )
    {
        return extract_plain_text(doc, range);
    }

    if start_leaf.aligned && end_leaf.aligned {
        let multi_block = start_leaf.index < end_leaf.index;
        let source_start = if multi_block && range.start.offset == 0 {
            start_leaf.source_range.start
        } else {
            rendered_to_source_start(
                &start_leaf.source_mappings,
                range.start.offset,
                start_leaf.source_range.end,
            )
        };

        let ends_at_full_block = multi_block
            && range.end.offset >= end_leaf.text_len()
            && matches!(
                end_leaf.kind,
                LeafKind::Code { .. } | LeafKind::TableCell { .. }
            );
        let source_end = if ends_at_full_block {
            end_leaf.source_range.end
        } else {
            rendered_to_source_end(
                &end_leaf.source_mappings,
                range.end.offset,
                end_leaf.source_range.end,
            )
        };

        if source_start <= source_end && source_end <= doc.source().len() {
            let mut spans = start_leaf.inline_spans.clone();
            if end_leaf.index != start_leaf.index {
                spans.extend(end_leaf.inline_spans.iter().cloned());
            }
            let mut result = rebalanced_markdown_for_source(
                doc.source().as_ref(),
                &spans,
                source_start..source_end,
                !multi_block,
            );

            // If a multi-block selection stops partway inside a fenced code block, close the fence.
            if multi_block
                && matches!(end_leaf.kind, LeafKind::Code { closed: true, .. })
                && range.end.offset < end_leaf.text_len()
            {
                let fence = detect_fence_marker(doc.source().as_ref(), end_leaf.source_range.start);
                if !result.ends_with('\n') {
                    result.push('\n');
                }
                result.push_str(fence);
            }

            return result;
        }
    }

    serialize_selection_from_ir(doc, range)
}

/// Snaps `selection` to char boundaries and outside inline delimiters, then rebalances any
/// formatting delimiters cut off at the boundaries (adapted from Zed's `selection.rs`).
pub fn rebalanced_markdown_for_source(
    source: &str,
    spans: &[InlineSpan],
    selection: Range<usize>,
    allow_plain_single_code: bool,
) -> String {
    let Some(selection) = snap_to_char_boundaries(source, selection) else {
        return String::new();
    };
    let Some(selection) = snap_out_of_delimiters(spans, selection) else {
        return String::new();
    };
    if allow_plain_single_code && selection_is_only_inside_code_spans(spans, &selection) {
        return source[selection].to_string();
    }
    rebalance_delimiters(source, spans, &selection)
}

fn snap_to_char_boundaries(source: &str, selection: Range<usize>) -> Option<Range<usize>> {
    let start = selection.start.min(source.len());
    let end = selection.end.min(source.len());
    if start >= end {
        return None;
    }
    let snapped_start = source.floor_char_boundary(start);
    let snapped_end = source.ceil_char_boundary(end);
    (snapped_start < snapped_end).then_some(snapped_start..snapped_end)
}

/// Shrinks boundaries falling inside delimiter syntax (`**`, `` ` ``, etc.) until stable.
fn snap_out_of_delimiters(spans: &[InlineSpan], selection: Range<usize>) -> Option<Range<usize>> {
    let mut start = selection.start;
    let mut end = selection.end;
    loop {
        let mut changed = false;
        for span in spans {
            if end > span.range.start && end <= span.content.start {
                end = span.range.start;
                changed = true;
            } else if end > span.content.end && end <= span.range.end {
                end = span.content.end;
                changed = true;
            }
            if start >= span.range.start && start < span.content.start {
                start = span.content.start;
                changed = true;
            } else if start >= span.content.end && start < span.range.end {
                start = span.range.end;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    (start < end).then_some(start..end)
}

fn selection_is_only_inside_code_spans(spans: &[InlineSpan], selection: &Range<usize>) -> bool {
    let contains = |span: &InlineSpan| {
        span.content.start <= selection.start && selection.end <= span.content.end
    };
    spans.iter().any(|span| span.is_code && contains(span))
        && !spans.iter().any(|span| !span.is_code && contains(span))
}

fn rebalance_delimiters(source: &str, spans: &[InlineSpan], selection: &Range<usize>) -> String {
    let nesting_order = |a: &&InlineSpan, b: &&InlineSpan| {
        a.range
            .start
            .cmp(&b.range.start)
            .then(b.range.end.cmp(&a.range.end))
    };

    let mut open_at_start: Vec<&InlineSpan> = spans
        .iter()
        .filter(|span| span.content.start <= selection.start && selection.start < span.content.end)
        .collect();
    open_at_start.sort_by(nesting_order);

    let mut open_at_end: Vec<&InlineSpan> = spans
        .iter()
        .filter(|span| span.content.start < selection.end && selection.end <= span.content.end)
        .collect();
    open_at_end.sort_by(nesting_order);

    let mut result = String::new();
    for span in &open_at_start {
        result.push_str(span.opening(source));
    }
    result.push_str(&source[selection.clone()]);
    for span in open_at_end.iter().rev() {
        result.push_str(span.closing(source));
    }
    result
}

fn detect_fence_marker(source: &str, code_start: usize) -> &'static str {
    let rest = source.get(code_start..).unwrap_or("").trim_start();
    if rest.starts_with("~~~") {
        "~~~"
    } else {
        "```"
    }
}

/// Fallback IR-to-markdown serializer used when a boundary leaf could not be mapped
/// verbatim to `source` (for example, reference links or HTML entities).
fn serialize_selection_from_ir(doc: &MarkdownDocument, range: DocRange) -> String {
    let last_block = range.end.block.min(doc.leaf_count().saturating_sub(1));
    let multi_block = range.start.block < last_block;
    let mut out = String::new();
    let mut prev_kind: Option<&LeafKind> = None;

    for block_ix in range.start.block..=last_block {
        let Some(leaf) = doc.leaf(block_ix) else {
            continue;
        };
        let Some(slice_range) = range.block_range(block_ix, leaf.text_len()) else {
            continue;
        };

        if let Some(prev) = prev_kind {
            out.push_str(plain_separator(prev, &leaf.kind));
        }

        let include_block_chrome = multi_block && slice_range.start == 0;
        match &leaf.kind {
            LeafKind::Heading { level } => {
                if include_block_chrome {
                    for _ in 0..(*level).clamp(1, 6) {
                        out.push('#');
                    }
                    out.push(' ');
                }
                serialize_runs_slice(&leaf.runs, slice_range, !multi_block, &mut out);
            }
            LeafKind::ListItem {
                ordered,
                index,
                depth,
            } => {
                if include_block_chrome {
                    for _ in 0..*depth {
                        out.push_str("  ");
                    }
                    if *ordered {
                        let _ = write!(out, "{index}. ");
                    } else {
                        out.push_str("- ");
                    }
                }
                serialize_runs_slice(&leaf.runs, slice_range, !multi_block, &mut out);
            }
            LeafKind::BlockQuote { depth } => {
                if include_block_chrome {
                    for _ in 0..*depth {
                        out.push_str("> ");
                    }
                }
                serialize_runs_slice(&leaf.runs, slice_range, !multi_block, &mut out);
            }
            LeafKind::Paragraph => {
                serialize_runs_slice(&leaf.runs, slice_range, !multi_block, &mut out);
            }
            LeafKind::Code { language, closed } => {
                let text = leaf.plain_text.as_ref();
                let start = text.floor_char_boundary(slice_range.start);
                let end = text.ceil_char_boundary(slice_range.end);
                if multi_block {
                    let info = language.as_deref().unwrap_or("");
                    let _ = writeln!(out, "```{info}");
                    out.push_str(&text[start..end]);
                    if *closed {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("```");
                    }
                } else {
                    out.push_str(&text[start..end]);
                }
            }
            LeafKind::TableCell { .. } => {
                let text = leaf.plain_text.as_ref();
                let start = text.floor_char_boundary(slice_range.start);
                let end = text.ceil_char_boundary(slice_range.end);
                out.push_str(&text[start..end]);
            }
        }

        prev_kind = Some(&leaf.kind);
    }

    out
}

fn serialize_runs_slice(
    runs: &[InlineRun],
    range: Range<usize>,
    allow_plain_single_code: bool,
    out: &mut String,
) {
    let mut selected: Vec<(&InlineRun, &str)> = Vec::new();
    let mut offset = 0usize;
    for run in runs {
        let run_end = offset + run.text.len();
        if run_end > range.start && offset < range.end {
            let local_start = run
                .text
                .floor_char_boundary(range.start.saturating_sub(offset));
            let local_end = run
                .text
                .ceil_char_boundary((range.end - offset).min(run.text.len()));
            if local_start < local_end {
                selected.push((run, &run.text[local_start..local_end]));
            }
        }
        offset = run_end;
    }

    if allow_plain_single_code
        && selected.len() == 1
        && selected[0].0.code
        && !selected[0].0.bold
        && !selected[0].0.italic
        && !selected[0].0.strikethrough
        && selected[0].0.link.is_none()
    {
        out.push_str(selected[0].1);
        return;
    }

    for (run, slice) in selected {
        let mut piece = String::new();
        if run.code {
            let ticks = if slice.contains('`') { "``" } else { "`" };
            piece.push_str(ticks);
            piece.push_str(slice);
            piece.push_str(ticks);
        } else {
            piece.push_str(slice);
        }
        if run.strikethrough {
            piece = format!("~~{piece}~~");
        }
        if run.italic {
            piece = format!("*{piece}*");
        }
        if run.bold {
            piece = format!("**{piece}**");
        }
        if let Some(url) = &run.link {
            piece = format!("[{piece}]({url})");
        }
        out.push_str(&piece);
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod selection_tests;
