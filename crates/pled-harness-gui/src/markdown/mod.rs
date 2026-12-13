//! Streaming GPUI markdown renderer with bounded stable-prefix caching and cross-block
//! selection.
//!
//! - [`MarkdownView`] is the interactive GPUI entity for rendering markdown messages with
//!   paragraphs, inline styles (`StyledText` highlights + monospace inline code via
//!   `with_font_family_overrides`), clickable links (`InteractiveText`, reported as `LinkClicked` for the
//!   host to open), headings, nested lists, block quotes, aligned pipe tables, thematic
//!   breaks, and `widgets::CodeBlock` (with streaming open-fence handling).
//! - [`MarkdownDocument`] maintains a bounded incremental stable-prefix cache
//!   ([`MAX_CACHED_STABLE_BLOCKS`], [`MAX_CACHED_STABLE_BYTES`]) backed by
//!   `pled_harness_render::markdown_ir::split_stable_tail`.
//! - [`Selection`], [`DocPosition`], [`DocRange`], [`extract_plain_text`], and
//!   [`extract_markdown`] implement cross-block document-coordinate selection and
//!   balanced markdown extraction.

mod layout;
pub mod model;
pub mod path_links;
pub mod render;
pub mod selection;
pub mod source_map;
mod source_scan;
pub mod view;

pub use model::{
    InlineSpan, LeafKind, MAX_CACHED_STABLE_BLOCKS, MAX_CACHED_STABLE_BYTES, MarkdownDocument,
    PreparedBlock, PreparedLink, SelectableLeaf, SourceMapping,
};
pub use path_links::PathLinks;
pub use render::{InlineStyleData, build_inline_styles};
pub use selection::{
    DocPosition, DocRange, Selection, SelectionMode, extract_markdown, extract_plain_text,
    rebalanced_markdown_for_source, surrounding_word_range,
};
pub use source_map::{rendered_to_source_end, rendered_to_source_start, source_to_rendered};
pub use view::{MarkdownView, MarkdownViewEvent, SelectionContextMenuEvent};
