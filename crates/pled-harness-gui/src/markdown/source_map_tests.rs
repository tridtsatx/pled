use super::*;
use crate::markdown::model::MarkdownDocument;

#[test]
fn rendered_and_source_offset_mapping_round_trips_inline_styles() {
    let src = "This is **bold** and *italic* and `code` with [Rust](https://rust-lang.org).";
    let doc = MarkdownDocument::new(src);
    assert_eq!(doc.leaf_count(), 1);
    let leaf = doc.leaf(0).unwrap();
    assert!(leaf.aligned);
    assert_eq!(
        leaf.plain_text.as_ref(),
        "This is bold and italic and code with Rust."
    );

    let bold_rendered_start = "This is ".len();
    let bold_rendered_end = "This is bold".len();
    let src_start = rendered_to_source_start(
        &leaf.source_mappings,
        bold_rendered_start,
        leaf.source_range.end,
    );
    let src_end = rendered_to_source_end(
        &leaf.source_mappings,
        bold_rendered_end,
        leaf.source_range.end,
    );
    assert_eq!(&src[src_start..src_end], "bold");
    assert_eq!(
        source_to_rendered(&leaf.source_mappings, src_start, leaf.text_len()),
        bold_rendered_start
    );
    assert_eq!(
        source_to_rendered(&leaf.source_mappings, src_end, leaf.text_len()),
        bold_rendered_end
    );

    let link_rendered_start = "This is bold and italic and code with ".len();
    let link_rendered_end = link_rendered_start + "Rust".len();
    let link_src_start = rendered_to_source_start(
        &leaf.source_mappings,
        link_rendered_start,
        leaf.source_range.end,
    );
    let link_src_end = rendered_to_source_end(
        &leaf.source_mappings,
        link_rendered_end,
        leaf.source_range.end,
    );
    assert_eq!(&src[link_src_start..link_src_end], "Rust");
}

#[test]
fn nested_spans_assign_distinct_opening_and_closing_delimiters() {
    let src = "**bold _italic_** and **`code`** and [**linked**](https://example.com)";
    let doc = MarkdownDocument::new(src);
    let leaf = doc.leaf(0).unwrap();
    assert!(leaf.aligned);

    let delims: Vec<(&str, &str, bool)> = leaf
        .inline_spans
        .iter()
        .map(|s| (s.opening(src), s.closing(src), s.is_code))
        .collect();

    assert!(delims.contains(&("_", "_", false)));
    assert!(delims.contains(&("**", "**", false)));
    assert!(delims.contains(&("`", "`", true)));
    assert!(delims.contains(&("[", "](https://example.com)", false)));
}

#[test]
fn escaped_punctuation_and_soft_breaks_stay_aligned() {
    let src = "a \\* b\ncontinued";
    let doc = MarkdownDocument::new(src);
    let leaf = doc.leaf(0).unwrap();
    assert!(leaf.aligned);
    assert_eq!(leaf.plain_text.as_ref(), "a * b continued");

    let star_pos = rendered_to_source_start(&leaf.source_mappings, 2, leaf.source_range.end);
    assert_eq!(&src[star_pos..star_pos + 1], "*");

    let cont_start = rendered_to_source_start(&leaf.source_mappings, 6, leaf.source_range.end);
    let cont_end = rendered_to_source_end(&leaf.source_mappings, 15, leaf.source_range.end);
    assert_eq!(&src[cont_start..cont_end], "continued");
}

#[test]
fn unicode_multibyte_offsets_stay_on_char_boundaries() {
    let src = "Привет **мир** и `код` 🌍";
    let doc = MarkdownDocument::new(src);
    let leaf = doc.leaf(0).unwrap();
    assert!(leaf.aligned);
    assert_eq!(leaf.plain_text.as_ref(), "Привет мир и код 🌍");

    for m in &leaf.source_mappings {
        assert!(leaf.plain_text.is_char_boundary(m.rendered_start));
        assert!(leaf.plain_text.is_char_boundary(m.rendered_end()));
        assert!(src.is_char_boundary(m.source_start));
        assert!(src.is_char_boundary(m.source_end()));
    }

    let word_start = "Привет ".len();
    let word_end = word_start + "мир".len();
    let s = rendered_to_source_start(&leaf.source_mappings, word_start, leaf.source_range.end);
    let e = rendered_to_source_end(&leaf.source_mappings, word_end, leaf.source_range.end);
    assert_eq!(&src[s..e], "мир");
}

#[test]
fn block_prefixes_code_blocks_and_tables_align_accurately() {
    let src = "## #1 Title\n\n- -dash\n- second\n\n> quoted\n\n```rust\nlet x = 1;\n```\n\n| col | val |\n|---|---|\n| a | b |";
    let doc = MarkdownDocument::new(src);

    // Heading "## #1 Title" must map "#1 Title" past the ATX "## " prefix.
    let heading = doc.leaf(0).unwrap();
    assert!(heading.aligned);
    assert_eq!(heading.plain_text.as_ref(), "#1 Title");
    let h_start = rendered_to_source_start(&heading.source_mappings, 0, heading.source_range.end);
    let h_end = rendered_to_source_end(
        &heading.source_mappings,
        heading.text_len(),
        heading.source_range.end,
    );
    assert_eq!(&src[h_start..h_end], "#1 Title");

    // List item "- -dash" must map "-dash" past the bullet "- ".
    let item1 = doc.leaf(1).unwrap();
    assert!(item1.aligned);
    assert_eq!(item1.plain_text.as_ref(), "-dash");
    let i_start = rendered_to_source_start(&item1.source_mappings, 0, item1.source_range.end);
    let i_end = rendered_to_source_end(
        &item1.source_mappings,
        item1.text_len(),
        item1.source_range.end,
    );
    assert_eq!(&src[i_start..i_end], "-dash");

    // Code block maps its body and records full fenced source_range.
    let code = doc.leaf(4).unwrap();
    assert!(code.aligned);
    assert_eq!(&src[code.source_range.clone()], "```rust\nlet x = 1;\n```");

    // Table leaves preserve row/column metadata and full row endpoints for outer columns.
    let cell_col = doc.leaf(5).unwrap();
    assert_eq!(cell_col.plain_text.as_ref(), "col");
    let cell_b = doc.leaf(8).unwrap();
    assert_eq!(cell_b.plain_text.as_ref(), "b");
    assert_eq!(
        &src[cell_col.source_range.start..cell_b.source_range.end],
        "| col | val |\n|---|---|\n| a | b |"
    );
}

#[test]
fn consecutive_link_runs_merge_into_single_clickable_range() {
    let src = "[visit **bold** link](https://example.com)";
    let doc = MarkdownDocument::new(src);
    let leaf = doc.leaf(0).unwrap();
    assert_eq!(leaf.links.len(), 1);
    assert_eq!(leaf.links[0].range, 0.."visit bold link".len());
    assert_eq!(leaf.links[0].url.as_ref(), "https://example.com");
}
