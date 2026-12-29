//! Incremental streaming markdown document model with a bounded stable-prefix cache.
//!
//! # Cache Bounds and Invalidation
//!
//! [`MarkdownDocument`] splits the raw markdown source with
//! [`pled_harness_render::markdown_ir::split_stable_tail`]. Complete top-level blocks in the
//! stable prefix are parsed once and cached in `stable_blocks`, while only the trailing
//! streaming block (or newly stabilized delta) is parsed on updates.
//!
//! - **Cap:** `stable_blocks` is bounded by [`MAX_CACHED_STABLE_BLOCKS`] (512 top-level
//!   blocks) and [`MAX_CACHED_STABLE_BYTES`] (256 KiB of stable source bytes) by default
//!   (customizable via [`MarkdownDocument::with_cache_limits`]). Once the cap is reached,
//!   the cached prefix stops growing and the remaining suffix is parsed into `tail_blocks`
//!   so document content is never truncated.
//! - **Invalidation:** Any update whose source no longer starts with the cached prefix
//!   (edits earlier in the document, truncation, or replacing with another message)
//!   invalidates `stable_blocks` and rebuilds from the new source.
//! - **Freeing:** Owned by the [`MarkdownDocument`] (and its enclosing `MarkdownView`);
//!   memory is freed on drop or explicitly via [`MarkdownDocument::clear_cache`].

use std::ops::Range;

use gpui::SharedString;
use pled_harness_render::markdown_ir::{self, Block, InlineRun};

use super::source_map;
use super::source_scan::safe_split_offsets;

/// Default maximum number of top-level blocks retained in the stable-prefix cache.
pub const MAX_CACHED_STABLE_BLOCKS: usize = 512;

/// Default maximum source byte length retained in the stable-prefix cache (256 KiB).
pub const MAX_CACHED_STABLE_BYTES: usize = 256 * 1024;

/// Contiguous byte-offset correspondence between a leaf's rendered plain text and the
/// original markdown source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceMapping {
    /// Start byte offset in the leaf's rendered `plain_text`.
    pub rendered_start: usize,
    /// Start byte offset in the document's full markdown `source`.
    pub source_start: usize,
    /// Length of the 1:1 mapped byte segment.
    pub len: usize,
}

impl SourceMapping {
    /// Exclusive end offset in rendered `plain_text`.
    pub fn rendered_end(self) -> usize {
        self.rendered_start + self.len
    }

    /// Exclusive end offset in markdown `source`.
    pub fn source_end(self) -> usize {
        self.source_start + self.len
    }
}

/// Source byte range of an inline markdown formatting span (e.g. `**bold**`, `` `code` ``,
/// `[label](url)`), used to snap boundaries out of delimiters and rebalance them on copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    /// Full byte range in `source`, including opening and closing delimiters.
    pub range: Range<usize>,
    /// Content byte range in `source`, excluding outer delimiters.
    pub content: Range<usize>,
    /// `true` for inline code spans (`` `...` ``), whose content copies plain when selected alone.
    pub is_code: bool,
}

impl InlineSpan {
    /// Opening delimiter slice in `source`.
    pub fn opening<'a>(&self, source: &'a str) -> &'a str {
        source
            .get(self.range.start..self.content.start)
            .unwrap_or("")
    }

    /// Closing delimiter slice in `source`.
    pub fn closing<'a>(&self, source: &'a str) -> &'a str {
        source.get(self.content.end..self.range.end).unwrap_or("")
    }
}

/// Clickable link range in a leaf's rendered plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedLink {
    /// Byte range in the leaf's `plain_text`.
    pub range: Range<usize>,
    /// Destination URL from the markdown IR.
    pub url: SharedString,
}

/// Structural role of a selectable leaf block within the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeafKind {
    Paragraph,
    Heading {
        level: u8,
    },
    ListItem {
        ordered: bool,
        index: u64,
        depth: usize,
    },
    BlockQuote {
        depth: usize,
    },
    Code {
        language: Option<String>,
        closed: bool,
    },
    TableCell {
        row: usize,
        col: usize,
        is_header: bool,
        col_count: usize,
    },
}

/// One flat selectable text unit in document reading order.
///
/// Document selection coordinates `(block, offset)` index directly into the flattened
/// sequence of [`SelectableLeaf`] entries across all blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectableLeaf {
    /// Global zero-based leaf index in the document.
    pub index: usize,
    /// Structural role used for copy formatting and rendering.
    pub kind: LeafKind,
    /// Flattened rendered plain text of this leaf.
    pub plain_text: SharedString,
    /// Inline runs for rich text and fallback markdown serialization; empty for plain text.
    pub runs: Vec<InlineRun>,
    /// Non-overlapping clickable link ranges in `plain_text`.
    pub links: Vec<PreparedLink>,
    /// Non-overlapping inline code ranges in `plain_text`.
    pub code_ranges: Vec<Range<usize>>,
    /// Global byte range of this leaf in the markdown `source` (including block prefix/fence).
    pub source_range: Range<usize>,
    /// Sorted rendered-to-source mappings in global `source` byte coordinates.
    pub source_mappings: Vec<SourceMapping>,
    /// Inline formatting spans in global `source` byte coordinates.
    pub inline_spans: Vec<InlineSpan>,
    /// Whether `source_mappings` cleanly aligned every run against `source`.
    pub aligned: bool,
}

impl SelectableLeaf {
    /// Byte length of the rendered plain text.
    pub fn text_len(&self) -> usize {
        self.plain_text.len()
    }
}

/// A parsed top-level markdown block paired with its flattened selectable leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedBlock {
    /// Parsed IR, or a structural paragraph without runs for a plain-text document.
    pub ir: Block,
    /// Global leaf index of the first selectable leaf inside this block.
    pub first_leaf: usize,
    /// Selectable leaf units contained in this block in reading order.
    pub leaves: Vec<SelectableLeaf>,
    /// Global byte range in the markdown `source`.
    pub source_range: Range<usize>,
}

impl PreparedBlock {
    /// Number of selectable leaves owned by this top-level block.
    pub fn leaf_count(&self) -> usize {
        self.leaves.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeDocumentOptions {
    pub(crate) lang_hint: Option<SharedString>,
    pub(crate) show_line_numbers: bool,
    pub(crate) start_line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DocumentMode {
    Markdown,
    PlainText,
    Code(CodeDocumentOptions),
}

/// Streaming-friendly markdown document keeping the stable prefix parsed and cached.
#[derive(Clone, Debug)]
pub struct MarkdownDocument {
    source: SharedString,
    mode: DocumentMode,
    stable_len: usize,
    stable_blocks: Vec<PreparedBlock>,
    stable_leaf_count: usize,
    tail_blocks: Vec<PreparedBlock>,
    tail_leaf_count: usize,
    max_cached_blocks: usize,
    max_cached_bytes: usize,
    dirty: bool,
    stable_parse_count: usize,
    tail_parse_count: usize,
}

impl Default for MarkdownDocument {
    fn default() -> Self {
        Self::new("")
    }
}

impl MarkdownDocument {
    /// Parses `source` using the default cache limits ([`MAX_CACHED_STABLE_BLOCKS`],
    /// [`MAX_CACHED_STABLE_BYTES`]).
    pub fn new(source: impl Into<SharedString>) -> Self {
        Self::with_cache_limits(source, MAX_CACHED_STABLE_BLOCKS, MAX_CACHED_STABLE_BYTES)
    }

    /// Creates a plain-text document (no markdown formatting parsed; full selection/copy preserved).
    pub fn new_plain(source: impl Into<SharedString>) -> Self {
        let mut doc = Self {
            source: SharedString::default(),
            mode: DocumentMode::PlainText,
            stable_len: 0,
            stable_blocks: Vec::new(),
            stable_leaf_count: 0,
            tail_blocks: Vec::new(),
            tail_leaf_count: 0,
            max_cached_blocks: 0,
            max_cached_bytes: 0,
            dirty: true,
            stable_parse_count: 0,
            tail_parse_count: 0,
        };
        let initial = source.into();
        if initial.is_empty() {
            doc.dirty = false;
        } else {
            doc.set_source(initial);
        }
        doc
    }

    /// Creates a single-block source code document with syntax highlighting, optional line
    /// numbers, and full selection/copy support without markdown parsing.
    pub fn new_code(
        source: impl Into<SharedString>,
        lang_hint: Option<SharedString>,
        show_line_numbers: bool,
        start_line: usize,
    ) -> Self {
        let mut doc = Self {
            source: SharedString::default(),
            mode: DocumentMode::Code(CodeDocumentOptions {
                lang_hint,
                show_line_numbers,
                start_line: start_line.max(1),
            }),
            stable_len: 0,
            stable_blocks: Vec::new(),
            stable_leaf_count: 0,
            tail_blocks: Vec::new(),
            tail_leaf_count: 0,
            max_cached_blocks: 0,
            max_cached_bytes: 0,
            dirty: true,
            stable_parse_count: 0,
            tail_parse_count: 0,
        };
        let initial = source.into();
        if initial.is_empty() {
            doc.dirty = false;
        } else {
            doc.set_source(initial);
        }
        doc
    }

    /// Returns `true` when this document stores literal plain text rather than parsed markdown.
    pub fn is_plain_text(&self) -> bool {
        matches!(self.mode, DocumentMode::PlainText)
    }

    /// Returns `true` when this document stores a single raw source-code block.
    pub fn is_code(&self) -> bool {
        matches!(self.mode, DocumentMode::Code(_))
    }

    pub(crate) fn code_options(&self) -> Option<&CodeDocumentOptions> {
        match &self.mode {
            DocumentMode::Code(opts) => Some(opts),
            DocumentMode::Markdown | DocumentMode::PlainText => None,
        }
    }

    /// Parses `source` with explicit stable-prefix cache bounds.
    pub fn with_cache_limits(
        source: impl Into<SharedString>,
        max_cached_blocks: usize,
        max_cached_bytes: usize,
    ) -> Self {
        let mut doc = Self {
            source: SharedString::default(),
            mode: DocumentMode::Markdown,
            stable_len: 0,
            stable_blocks: Vec::new(),
            stable_leaf_count: 0,
            tail_blocks: Vec::new(),
            tail_leaf_count: 0,
            max_cached_blocks,
            max_cached_bytes,
            dirty: true,
            stable_parse_count: 0,
            tail_parse_count: 0,
        };
        let initial = source.into();
        if initial.is_empty() {
            doc.dirty = false;
        } else {
            doc.set_source(initial);
        }
        doc
    }

    /// Updates the markdown source text, preserving the cached stable prefix whenever
    /// possible and re-parsing only the newly stabilized delta and/or mutable tail.
    ///
    /// Returns `true` if the document content changed or needed a parse.
    pub fn set_source(&mut self, source: impl Into<SharedString>) -> bool {
        let next = source.into();
        if !self.dirty && next == self.source {
            return false;
        }

        let prev_source = std::mem::replace(&mut self.source, next);
        self.dirty = false;

        if self.source.is_empty() {
            self.stable_len = 0;
            self.stable_blocks.clear();
            self.stable_leaf_count = 0;
            self.tail_blocks.clear();
            self.tail_leaf_count = 0;
            return true;
        }

        match &self.mode {
            DocumentMode::PlainText => {
                self.stable_len = 0;
                self.stable_blocks.clear();
                self.stable_leaf_count = 0;
                let len = self.source.len();
                // Plain text maps 1:1 to the source; neither rendering nor copy needs a second buffer.
                let leaf = SelectableLeaf {
                    index: 0,
                    kind: LeafKind::Paragraph,
                    plain_text: self.source.clone(),
                    runs: Vec::new(),
                    links: Vec::new(),
                    code_ranges: Vec::new(),
                    source_range: 0..len,
                    source_mappings: vec![SourceMapping {
                        rendered_start: 0,
                        source_start: 0,
                        len,
                    }],
                    inline_spans: Vec::new(),
                    aligned: true,
                };
                self.tail_blocks = vec![PreparedBlock {
                    ir: Block::Paragraph(Vec::new()),
                    first_leaf: 0,
                    leaves: vec![leaf],
                    source_range: 0..len,
                }];
                self.tail_leaf_count = 1;
                self.tail_parse_count += 1;
                return true;
            }
            DocumentMode::Code(opts) => {
                self.stable_len = 0;
                self.stable_blocks.clear();
                self.stable_leaf_count = 0;
                let len = self.source.len();
                let language = opts.lang_hint.as_ref().map(|h| h.to_string());
                let lang = opts
                    .lang_hint
                    .as_deref()
                    .and_then(pled_harness_render::syntax::detect_lang);
                let leaf = SelectableLeaf {
                    index: 0,
                    kind: LeafKind::Code {
                        language: language.clone(),
                        closed: true,
                    },
                    plain_text: self.source.clone(),
                    runs: Vec::new(),
                    links: Vec::new(),
                    code_ranges: Vec::new(),
                    source_range: 0..len,
                    source_mappings: vec![SourceMapping {
                        rendered_start: 0,
                        source_start: 0,
                        len,
                    }],
                    inline_spans: Vec::new(),
                    aligned: true,
                };
                self.tail_blocks = vec![PreparedBlock {
                    ir: Block::Code {
                        language,
                        lang,
                        text: String::new(),
                        closed: true,
                    },
                    first_leaf: 0,
                    leaves: vec![leaf],
                    source_range: 0..len,
                }];
                self.tail_leaf_count = 1;
                self.tail_parse_count += 1;
                return true;
            }
            DocumentMode::Markdown => {}
        }

        let source = self.source.clone();
        let (stable, _tail) = markdown_ir::split_stable_tail(source.as_ref());
        let prefix_still_valid = self.stable_len > 0
            && self.stable_len <= stable.len()
            && prev_source.len() >= self.stable_len
            && self.source.as_bytes()[..self.stable_len]
                == prev_source.as_bytes()[..self.stable_len];

        if prefix_still_valid {
            if stable.len() > self.stable_len {
                self.try_extend_stable_prefix(stable);
            }
            self.reparse_tail();
            return true;
        }

        // Prefix changed or cache was empty: rebuild stable prefix within bounds, then tail.
        self.stable_len = 0;
        self.stable_blocks.clear();
        self.stable_leaf_count = 0;

        if !stable.is_empty() && self.max_cached_blocks > 0 && self.max_cached_bytes > 0 {
            self.build_bounded_stable_prefix(stable);
        }

        self.reparse_tail();
        true
    }

    /// Drops cached parsed blocks and frees their memory. The next [`Self::ensure_parsed`]
    /// or [`Self::set_source`] call rebuilds them from [`Self::source`].
    pub fn clear_cache(&mut self) {
        self.stable_len = 0;
        self.stable_blocks.clear();
        self.stable_blocks.shrink_to_fit();
        self.stable_leaf_count = 0;
        self.tail_blocks.clear();
        self.tail_blocks.shrink_to_fit();
        self.tail_leaf_count = 0;
        self.dirty = !self.source.is_empty();
    }

    /// Re-parses from [`Self::source`] if [`Self::clear_cache`] invalidated the cache.
    pub fn ensure_parsed(&mut self) {
        if self.dirty {
            let source = self.source.clone();
            self.set_source(source);
        }
    }

    /// Raw markdown source string.
    pub fn source(&self) -> &SharedString {
        &self.source
    }

    /// Top-level cached stable blocks.
    pub fn stable_blocks(&self) -> &[PreparedBlock] {
        &self.stable_blocks
    }

    /// Top-level blocks parsed from the mutable streaming tail.
    pub fn tail_blocks(&self) -> &[PreparedBlock] {
        &self.tail_blocks
    }

    /// Iterates over all prepared top-level blocks in document order (stable prefix then tail).
    pub fn blocks(&self) -> impl Iterator<Item = &PreparedBlock> {
        self.stable_blocks.iter().chain(self.tail_blocks.iter())
    }

    /// Total number of top-level blocks.
    pub fn block_count(&self) -> usize {
        self.stable_blocks.len() + self.tail_blocks.len()
    }

    /// Number of top-level blocks currently held in the stable-prefix cache.
    pub fn stable_block_count(&self) -> usize {
        self.stable_blocks.len()
    }

    /// Number of top-level blocks in the mutable tail.
    pub fn tail_block_count(&self) -> usize {
        self.tail_blocks.len()
    }

    /// Source byte length currently covered by the stable-prefix cache.
    pub fn cached_prefix_len(&self) -> usize {
        self.stable_len
    }

    /// Configured maximum cached stable blocks.
    pub fn max_cached_blocks(&self) -> usize {
        self.max_cached_blocks
    }

    /// Configured maximum cached stable bytes.
    pub fn max_cached_bytes(&self) -> usize {
        self.max_cached_bytes
    }

    /// Number of times a stable prefix or delta chunk was parsed.
    pub fn stable_parse_count(&self) -> usize {
        self.stable_parse_count
    }

    /// Number of times the mutable tail was parsed.
    pub fn tail_parse_count(&self) -> usize {
        self.tail_parse_count
    }

    /// Total number of selectable leaf blocks across the whole document.
    pub fn leaf_count(&self) -> usize {
        self.stable_leaf_count + self.tail_leaf_count
    }

    /// Looks up a selectable leaf block by its global document coordinate block index in O(log B).
    pub fn leaf(&self, block_ix: usize) -> Option<&SelectableLeaf> {
        if block_ix < self.stable_leaf_count {
            find_leaf_in_slice(&self.stable_blocks, block_ix)
        } else if block_ix < self.stable_leaf_count + self.tail_leaf_count {
            find_leaf_in_slice(&self.tail_blocks, block_ix)
        } else {
            None
        }
    }

    /// Iterates over all selectable leaves in document reading order.
    pub fn leaves(&self) -> impl Iterator<Item = &SelectableLeaf> {
        self.blocks().flat_map(|block| block.leaves.iter())
    }

    /// Returns `true` when the final block is an unclosed fenced code block (still streaming).
    pub fn ends_with_unclosed_code_block(&self) -> bool {
        matches!(
            self.tail_blocks
                .last()
                .or_else(|| self.stable_blocks.last())
                .map(|b| &b.ir),
            Some(Block::Code { closed: false, .. })
        )
    }

    fn try_extend_stable_prefix(&mut self, stable: &str) {
        if stable.len() > self.max_cached_bytes
            || self.stable_blocks.len() >= self.max_cached_blocks
        {
            return;
        }
        let delta = &stable[self.stable_len..];
        if delta.is_empty() {
            return;
        }

        let ir_blocks = markdown_ir::parse(delta);
        self.stable_parse_count += 1;

        if self.stable_blocks.len() + ir_blocks.len() > self.max_cached_blocks {
            // Adding the whole delta would breach the block cap; leave it in the tail.
            return;
        }

        let (prepared, next_leaf) =
            source_map::prepare_blocks(delta, self.stable_len, self.stable_leaf_count, ir_blocks);
        self.stable_blocks.extend(prepared);
        self.stable_leaf_count = next_leaf;
        self.stable_len = stable.len();
    }

    fn build_bounded_stable_prefix(&mut self, stable: &str) {
        let bounded = if stable.len() <= self.max_cached_bytes {
            stable
        } else {
            let cap_end = stable.floor_char_boundary(self.max_cached_bytes);
            let (prefix, _) = markdown_ir::split_stable_tail(&stable[..cap_end]);
            prefix
        };

        if bounded.is_empty() {
            return;
        }

        let ir_blocks = markdown_ir::parse(bounded);
        self.stable_parse_count += 1;

        if ir_blocks.len() <= self.max_cached_blocks {
            let (prepared, next_leaf) = source_map::prepare_blocks(bounded, 0, 0, ir_blocks);
            self.stable_blocks = prepared;
            self.stable_leaf_count = next_leaf;
            self.stable_len = bounded.len();
            return;
        }

        // Prefix exceeded `max_cached_blocks`; binary-search safe `\n\n` boundaries so
        // large initial pastes still cache the largest prefix within `max_cached_blocks`.
        let splits = safe_split_offsets(bounded);
        if splits.is_empty() {
            return;
        }

        let mut lo = 0usize;
        let mut hi = splits.len();
        let mut best: Option<(usize, Vec<Block>)> = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let end = splits[mid];
            let candidate = markdown_ir::parse(&bounded[..end]);
            self.stable_parse_count += 1;
            if candidate.len() <= self.max_cached_blocks {
                best = Some((end, candidate));
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        if let Some((end, ir_blocks)) = best {
            let (prepared, next_leaf) =
                source_map::prepare_blocks(&bounded[..end], 0, 0, ir_blocks);
            self.stable_blocks = prepared;
            self.stable_leaf_count = next_leaf;
            self.stable_len = end;
        }
    }

    fn reparse_tail(&mut self) {
        let tail = &self.source[self.stable_len..];
        if tail.is_empty() {
            self.tail_blocks.clear();
            self.tail_leaf_count = 0;
            return;
        }

        let ir_blocks = markdown_ir::parse(tail);
        self.tail_parse_count += 1;
        let (prepared, next_leaf) =
            source_map::prepare_blocks(tail, self.stable_len, self.stable_leaf_count, ir_blocks);
        self.tail_blocks = prepared;
        self.tail_leaf_count = next_leaf - self.stable_leaf_count;
    }
}

fn find_leaf_in_slice(blocks: &[PreparedBlock], block_ix: usize) -> Option<&SelectableLeaf> {
    if blocks.is_empty() {
        return None;
    }
    let pos = blocks.partition_point(|b| b.first_leaf <= block_ix);
    let mut candidate_ix = pos.checked_sub(1)?;
    // Walk backward past zero-leaf blocks (e.g. thematic breaks) that share `first_leaf`.
    loop {
        let block = &blocks[candidate_ix];
        if block_ix >= block.first_leaf && block_ix < block.first_leaf + block.leaves.len() {
            return block.leaves.get(block_ix - block.first_leaf);
        }
        candidate_ix = candidate_ix.checked_sub(1)?;
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;
