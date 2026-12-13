use super::*;

#[test]
fn empty_document_has_no_blocks_or_leaves() {
    let doc = MarkdownDocument::new("");
    assert_eq!(doc.block_count(), 0);
    assert_eq!(doc.leaf_count(), 0);
    assert_eq!(doc.stable_block_count(), 0);
    assert_eq!(doc.tail_block_count(), 0);
    assert_eq!(doc.cached_prefix_len(), 0);
    assert!(doc.leaf(0).is_none());
    assert!(!doc.ends_with_unclosed_code_block());
}

#[test]
fn plain_prompts_keep_one_text_buffer_through_selection_and_cache_rebuild() {
    use crate::markdown::{DocPosition, DocRange, extract_markdown, extract_plain_text};

    let prompt = "Привет **literal**\n`code` ".repeat(128);
    let mut doc = MarkdownDocument::new_plain(prompt.as_str());
    for _ in 0..2 {
        doc.ensure_parsed();
        let range = DocRange::new(DocPosition::new(0, 0), DocPosition::new(0, prompt.len()));
        assert_eq!(extract_plain_text(&doc, range), prompt);
        assert_eq!(extract_markdown(&doc, range), prompt);

        let leaf = doc.leaf(0).expect("selectable prompt");
        assert_eq!(leaf.plain_text.as_ptr(), doc.source().as_ptr());
        let Block::Paragraph(runs) = &doc.tail_blocks()[0].ir else {
            panic!("expected a plain paragraph");
        };
        let copied_bytes: usize = runs
            .iter()
            .chain(&leaf.runs)
            .map(|run| run.text.len())
            .sum();
        assert_eq!(copied_bytes, 0, "plain prompts need no owned inline text");
        doc.clear_cache();
    }
}

#[test]
fn streaming_tail_updates_never_reparse_stable_prefix() {
    let mut doc = MarkdownDocument::new("First paragraph.\n\nSec");
    assert_eq!(doc.stable_block_count(), 1);
    assert_eq!(doc.tail_block_count(), 1);
    assert_eq!(doc.stable_parse_count(), 1);
    assert_eq!(doc.tail_parse_count(), 1);
    let prefix_len = doc.cached_prefix_len();
    assert_eq!(prefix_len, "First paragraph.\n\n".len());

    assert!(doc.set_source("First paragraph.\n\nSecond"));
    assert_eq!(doc.stable_parse_count(), 1);
    assert_eq!(doc.tail_parse_count(), 2);
    assert_eq!(doc.cached_prefix_len(), prefix_len);

    assert!(doc.set_source("First paragraph.\n\nSecond paragraph."));
    assert_eq!(doc.stable_parse_count(), 1);
    assert_eq!(doc.tail_parse_count(), 3);
    assert_eq!(doc.leaf_count(), 2);
    assert_eq!(doc.leaf(0).unwrap().plain_text.as_ref(), "First paragraph.");
    assert_eq!(
        doc.leaf(1).unwrap().plain_text.as_ref(),
        "Second paragraph."
    );
}

#[test]
fn incremental_growth_parses_only_newly_stabilized_delta() {
    let mut doc = MarkdownDocument::new("Alpha\n\n---\n\nBeta");
    assert_eq!(doc.stable_block_count(), 2); // Paragraph("Alpha") + ThematicBreak
    assert_eq!(doc.tail_block_count(), 1); // Paragraph("Beta")
    assert_eq!(doc.leaf_count(), 2); // ThematicBreak emits 0 leaves
    assert_eq!(doc.leaf(0).unwrap().plain_text.as_ref(), "Alpha");
    assert_eq!(doc.leaf(1).unwrap().plain_text.as_ref(), "Beta");

    let before_stable_parses = doc.stable_parse_count();
    doc.set_source("Alpha\n\n---\n\nBeta\n\nGamma");
    assert_eq!(doc.stable_parse_count(), before_stable_parses + 1);
    assert_eq!(doc.stable_block_count(), 3);
    assert_eq!(doc.tail_block_count(), 1);
    assert_eq!(doc.leaf_count(), 3);
    assert_eq!(doc.leaf(0).unwrap().plain_text.as_ref(), "Alpha");
    assert_eq!(doc.leaf(1).unwrap().plain_text.as_ref(), "Beta");
    assert_eq!(doc.leaf(2).unwrap().plain_text.as_ref(), "Gamma");

    // Global source ranges stay valid for cached blocks and newly appended blocks.
    let src = doc.source().as_ref();
    assert_eq!(&src[doc.leaf(0).unwrap().source_range.clone()], "Alpha");
    assert_eq!(&src[doc.leaf(1).unwrap().source_range.clone()], "Beta");
    assert_eq!(&src[doc.leaf(2).unwrap().source_range.clone()], "Gamma");
}

#[test]
fn unclosed_code_fence_stays_in_tail_until_closed() {
    let mut doc = MarkdownDocument::new("Intro\n\n```rust\nlet x = 1;");
    assert!(doc.ends_with_unclosed_code_block());
    assert_eq!(doc.stable_block_count(), 1);
    assert_eq!(doc.tail_block_count(), 1);
    assert!(matches!(
        &doc.tail_blocks()[0].ir,
        Block::Code { closed: false, .. }
    ));

    let parses_before = doc.stable_parse_count();
    doc.set_source("Intro\n\n```rust\nlet x = 1;\n\nlet y = 2;");
    assert!(doc.ends_with_unclosed_code_block());
    assert_eq!(doc.stable_parse_count(), parses_before);
    assert_eq!(doc.stable_block_count(), 1);

    doc.set_source("Intro\n\n```rust\nlet x = 1;\n\nlet y = 2;\n```\n\nAfter");
    assert!(!doc.ends_with_unclosed_code_block());
    assert_eq!(doc.stable_block_count(), 2);
    assert_eq!(doc.tail_block_count(), 1);
    assert!(matches!(
        &doc.stable_blocks()[1].ir,
        Block::Code { closed: true, .. }
    ));
}

#[test]
fn identical_source_and_earlier_edit_invalidation() {
    let mut doc = MarkdownDocument::new("One\n\nTwo");
    let stable_parses = doc.stable_parse_count();
    let tail_parses = doc.tail_parse_count();

    assert!(!doc.set_source("One\n\nTwo"));
    assert_eq!(doc.stable_parse_count(), stable_parses);
    assert_eq!(doc.tail_parse_count(), tail_parses);

    // Editing the prefix invalidates and rebuilds the stable cache.
    assert!(doc.set_source("Changed\n\nTwo"));
    assert_eq!(doc.stable_parse_count(), stable_parses + 1);
    assert_eq!(doc.leaf(0).unwrap().plain_text.as_ref(), "Changed");
    assert_eq!(doc.leaf(1).unwrap().plain_text.as_ref(), "Two");
}

#[test]
fn cache_respects_max_blocks_cap_without_dropping_content() {
    let text = "P1\n\nP2\n\nP3\n\nP4\n\nP5";
    let mut doc = MarkdownDocument::with_cache_limits(text, 2, 1024);
    assert!(doc.stable_block_count() <= 2);
    assert_eq!(doc.block_count(), 5);
    assert_eq!(doc.leaf_count(), 5);
    assert_eq!(doc.leaf(4).unwrap().plain_text.as_ref(), "P5");

    // Further streaming appends must keep stable_block_count capped at <= 2.
    doc.set_source("P1\n\nP2\n\nP3\n\nP4\n\nP5\n\nP6");
    assert!(doc.stable_block_count() <= 2);
    assert_eq!(doc.block_count(), 6);
    assert_eq!(doc.leaf(5).unwrap().plain_text.as_ref(), "P6");
}

#[test]
fn cache_respects_max_bytes_cap_without_dropping_content() {
    let mut doc = MarkdownDocument::with_cache_limits("", 64, 18);
    doc.set_source("First block\n\nSecond block\n\nThird block");
    assert!(doc.cached_prefix_len() <= 18);
    assert_eq!(doc.block_count(), 3);
    assert_eq!(doc.leaf(0).unwrap().plain_text.as_ref(), "First block");
    assert_eq!(doc.leaf(2).unwrap().plain_text.as_ref(), "Third block");

    // Incremental append past max_bytes keeps prefix len <= 18.
    doc.set_source("First block\n\nSecond block\n\nThird block\n\nFourth");
    assert!(doc.cached_prefix_len() <= 18);
    assert_eq!(doc.block_count(), 4);
    assert_eq!(doc.leaf(3).unwrap().plain_text.as_ref(), "Fourth");
}

#[test]
fn clear_cache_frees_blocks_and_ensure_parsed_rebuilds() {
    let mut doc = MarkdownDocument::new("Alpha\n\nBeta");
    assert_eq!(doc.block_count(), 2);

    doc.clear_cache();
    assert_eq!(doc.stable_block_count(), 0);
    assert_eq!(doc.tail_block_count(), 0);
    assert_eq!(doc.cached_prefix_len(), 0);

    doc.ensure_parsed();
    assert_eq!(doc.block_count(), 2);
    assert_eq!(doc.leaf(0).unwrap().plain_text.as_ref(), "Alpha");
    assert_eq!(doc.leaf(1).unwrap().plain_text.as_ref(), "Beta");
}
