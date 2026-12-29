use super::*;

#[test]
fn doc_range_block_range_splits_cleanly_across_blocks() {
    let range = DocRange::new(DocPosition::new(1, 3), DocPosition::new(3, 5));
    assert_eq!(range.block_range(0, 10), None);
    assert_eq!(range.block_range(1, 10), Some(3..10));
    assert_eq!(range.block_range(2, 8), Some(0..8));
    assert_eq!(range.block_range(3, 10), Some(0..5));
    assert_eq!(range.block_range(4, 10), None);

    // Reversed construction normalizes start <= end.
    let rev = DocRange::new(DocPosition::new(3, 5), DocPosition::new(1, 3));
    assert_eq!(rev, range);
}

#[test]
fn selection_character_word_paragraph_and_clamping_behave_consistently() {
    let doc = MarkdownDocument::new("hello_world foo!\n\nsecond paragraph");
    let mut sel = Selection::default();
    assert!(sel.is_empty());

    // Backward character drag.
    sel.start_char(DocPosition::new(1, 6));
    sel.update_drag(DocPosition::new(0, 12), &doc);
    sel.finish_drag();
    assert_eq!(
        sel.range(),
        Some(DocRange::new(
            DocPosition::new(0, 12),
            DocPosition::new(1, 6)
        ))
    );
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "foo!\n\nsecond"
    );

    // Double-click word selection and drag forward across blocks.
    sel.start_word(DocPosition::new(0, 3), &doc);
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "hello_world"
    );
    sel.update_drag(DocPosition::new(1, 2), &doc);
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "hello_world foo!\n\nsecond"
    );
    sel.finish_drag();

    // Triple-click paragraph selection and drag backward.
    sel.start_paragraph(1, &doc);
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "second paragraph"
    );
    sel.update_drag(DocPosition::new(0, 2), &doc);
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "hello_world foo!\n\nsecond paragraph"
    );
    sel.finish_drag();

    // Clamping survives shrinking to a shorter document.
    let shorter = MarkdownDocument::new("hi");
    sel.clamp_to_document(&shorter);
    assert_eq!(
        sel.range(),
        Some(DocRange::new(
            DocPosition::new(0, 0),
            DocPosition::new(0, 2)
        ))
    );
}

#[test]
fn surrounding_word_range_handles_unicode_punctuation_and_spaces() {
    let text = "let α_1 = foo::bar;  ";
    assert_eq!(&text[surrounding_word_range(text, 5)], "α_1");
    assert_eq!(&text[surrounding_word_range(text, 15)], "::");
    assert_eq!(&text[surrounding_word_range(text, 16)], "bar");
    assert_eq!(&text[surrounding_word_range(text, text.len())], "  ");
}

#[test]
fn extract_plain_text_joins_tables_lists_and_blocks_appropriately() {
    let src = "Intro\n\n- one\n- two\n\n| k | v |\n|---|---|\n| a | 1 |\n| b | 2 |";
    let doc = MarkdownDocument::new(src);
    let mut sel = Selection::default();
    sel.select_all(&doc);

    let plain = extract_plain_text(&doc, sel.range().unwrap());
    assert_eq!(plain, "Intro\n\none\ntwo\n\nk\tv\na\t1\nb\t2");
}

#[test]
fn extract_markdown_balances_inline_bold_italic_strikethrough_and_links() {
    let cases = [
        ("This is **bold** text.", 8, 12, "**bold**"),
        ("This is **bold** text.", 9, 11, "**ol**"),
        ("This is **bold** text.", 2, 10, "is is **bo**"),
        ("This is *italic* text.", 10, 12, "*al*"),
        ("This is ~~gone~~ text.", 9, 11, "~~on~~"),
        (
            "[Visit Rust's website](https://rust.org)",
            15,
            20,
            "[bsite](https://rust.org)",
        ),
        (
            "[Visit Rust's website](https://rust.org)",
            0,
            20,
            "[Visit Rust's website](https://rust.org)",
        ),
    ];

    for (src, start, end, expected) in cases {
        let doc = MarkdownDocument::new(src);
        let range = DocRange::new(DocPosition::new(0, start), DocPosition::new(0, end));
        assert_eq!(extract_markdown(&doc, range), expected, "source: {src:?}");
    }
}

#[test]
fn extract_markdown_handles_inline_code_single_multiple_and_nested_in_bold() {
    // Selecting strictly inside one inline code span yields plain code without backticks.
    let single = "This is `code` all `in one` sentence.";
    let doc = MarkdownDocument::new(single);
    assert_eq!(
        extract_markdown(
            &doc,
            DocRange::new(DocPosition::new(0, 8), DocPosition::new(0, 12))
        ),
        "code"
    );
    assert_eq!(
        extract_markdown(
            &doc,
            DocRange::new(DocPosition::new(0, 9), DocPosition::new(0, 11))
        ),
        "od"
    );

    // Selecting across two inline code spans keeps backticks balanced.
    assert_eq!(
        extract_markdown(
            &doc,
            DocRange::new(DocPosition::new(0, 9), DocPosition::new(0, 21))
        ),
        "`ode` all `in o`"
    );

    // Code nested inside bold rebalances both bold and code delimiters.
    let nested = "**bold with `code` inside**";
    let doc_nested = MarkdownDocument::new(nested);
    assert_eq!(
        extract_markdown(
            &doc_nested,
            DocRange::new(DocPosition::new(0, 11), DocPosition::new(0, 13))
        ),
        "**`od`**"
    );
    assert_eq!(
        extract_markdown(
            &doc_nested,
            DocRange::new(DocPosition::new(0, 10), DocPosition::new(0, 14))
        ),
        "**`code`**"
    );
    assert_eq!(
        extract_markdown(
            &doc_nested,
            DocRange::new(DocPosition::new(0, 2), DocPosition::new(0, 7))
        ),
        "**ld wi**"
    );
}

#[test]
fn extract_markdown_handles_fenced_code_single_and_cross_block() {
    let src = "Before\n\n```rust\nlet x = 1;\nlet y = 2;\n```\n\nAfter";
    let doc = MarkdownDocument::new(src);

    // Inside a single fenced code block -> raw code, no fences.
    let inside_code = DocRange::new(DocPosition::new(1, 0), DocPosition::new(1, 10));
    assert_eq!(extract_markdown(&doc, inside_code), "let x = 1;");

    // Spanning paragraph into full code block -> keeps full fenced block.
    let code_len = doc.leaf(1).unwrap().text_len();
    let para_and_code = DocRange::new(DocPosition::new(0, 0), DocPosition::new(1, code_len));
    assert_eq!(
        extract_markdown(&doc, para_and_code),
        "Before\n\n```rust\nlet x = 1;\nlet y = 2;\n```"
    );

    // Spanning paragraph partway into code block -> closes open fence cleanly.
    let partial_code = DocRange::new(DocPosition::new(0, 0), DocPosition::new(1, 10));
    assert_eq!(
        extract_markdown(&doc, partial_code),
        "Before\n\n```rust\nlet x = 1;\n```"
    );
}

#[test]
fn extract_markdown_cross_block_preserves_original_markdown_syntax() {
    let src = "## Title\n\nFirst **bold** line.\n\n- item one\n- *item two*";
    let doc = MarkdownDocument::new(src);

    // Full document selection preserves exact source syntax.
    let mut sel = Selection::default();
    sel.select_all(&doc);
    assert_eq!(extract_markdown(&doc, sel.range().unwrap()), src);

    // Partial selection from middle of bold to middle of italic rebalances outer boundaries.
    let partial = DocRange::new(DocPosition::new(1, 8), DocPosition::new(3, 4));
    assert_eq!(
        extract_markdown(&doc, partial),
        "**ld** line.\n\n- item one\n- *item*"
    );
}

#[test]
fn extract_markdown_falls_back_to_ir_for_reference_links() {
    let src = "[r]: https://rust-lang.org\nSee [Rust site][r] now.";
    let doc = MarkdownDocument::new(src);
    let leaf = doc.leaf(0).unwrap();
    assert!(!leaf.aligned);

    let range = DocRange::new(DocPosition::new(0, 4), DocPosition::new(0, 8));
    assert_eq!(
        extract_markdown(&doc, range),
        "[Rust](https://rust-lang.org)"
    );
}

#[test]
fn rebalanced_markdown_snaps_utf8_and_delimiters_safely() {
    // Multi-byte UTF-8 character `√` occupies bytes 1..4.
    let utf8_src = "a√b";
    assert_eq!(
        rebalanced_markdown_for_source(utf8_src, &[], 0..2, true),
        "a√"
    );
    assert_eq!(
        rebalanced_markdown_for_source(utf8_src, &[], 2..5, true),
        "√b"
    );
    assert_eq!(
        rebalanced_markdown_for_source(utf8_src, &[], std::ops::Range { start: 3, end: 1 }, true),
        ""
    );

    // Selection covering only delimiters collapses to empty.
    let bold_src = "**bold** rest";
    let span = InlineSpan {
        range: 0..8,
        content: 2..6,
        is_code: false,
    };
    assert_eq!(
        rebalanced_markdown_for_source(bold_src, std::slice::from_ref(&span), 0..2, true),
        ""
    );
    assert_eq!(
        rebalanced_markdown_for_source(bold_src, &[span], 1..7, true),
        "**bold**"
    );
}

#[test]
fn code_document_triple_click_selects_single_line_and_drags_across_lines() {
    let src = "fn one() {}\r\nfn two() {}\nfn three() {}\n";
    let doc = MarkdownDocument::new_code(src, Some("main.rs".into()), true, 1);
    assert!(doc.is_code());
    assert!(!doc.is_plain_text());

    let mut sel = Selection::default();
    sel.start_line_or_paragraph(DocPosition::new(0, 16), &doc);
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "fn two() {}"
    );

    // Drag down onto line 3 extends line-wise.
    sel.update_drag(DocPosition::new(0, 28), &doc);
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "fn two() {}\nfn three() {}"
    );
    // Drag up onto line 1 extends backward line-wise.
    sel.update_drag(DocPosition::new(0, 2), &doc);
    assert_eq!(
        extract_plain_text(&doc, sel.range().unwrap()),
        "fn one() {}\r\nfn two() {}"
    );
    sel.finish_drag();

    // Quad-click / select_all covers the whole file.
    sel.select_all(&doc);
    assert_eq!(extract_plain_text(&doc, sel.range().unwrap()), src);
}
