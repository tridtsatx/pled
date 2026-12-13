use super::*;
use pled_harness_render::markdown_ir::InlineRun;

#[test]
fn plain_prompt_styles_share_the_literal_source_without_markdown_highlights() {
    let doc = MarkdownDocument::new_plain("**not bold** and `not code` in a long user prompt");
    let leaf = doc.leaf(0).expect("plain paragraph");
    let styled = styles_for_leaf(leaf, &Theme::dark());
    assert_eq!(
        styled.text,
        "**not bold** and `not code` in a long user prompt"
    );
    assert_eq!(styled.text.as_ptr(), doc.source().as_ptr());
    assert!(styled.highlights.is_empty());
    assert!(styled.code_ranges.is_empty());
}

#[test]
fn resolved_files_keep_each_occurrences_line() {
    let theme = Theme::dark();
    let runs = [InlineRun::plain(r"C:\dir\a.rs:12:3 C:\dir\a.rs#L21")];
    let paths = PathLinks::from([(r"C:\dir\a.rs".into(), "file:///C:/dir/a.rs".into())]);
    let data = add_text_links(build_inline_styles(&runs, &theme), &paths, &theme);
    let urls: Vec<_> = data.links.iter().map(|link| link.url.as_ref()).collect();
    assert_eq!(urls, ["file:///C:/dir/a.rs#L12", "file:///C:/dir/a.rs#L21"]);
}

#[test]
fn build_inline_styles_aligns_highlights_and_mono_overrides_for_code() {
    let theme = Theme::dark();
    let runs = vec![
        InlineRun::plain("Run "),
        InlineRun {
            text: "cargo test".to_string(),
            code: true,
            ..InlineRun::default()
        },
        InlineRun::plain(" with "),
        InlineRun {
            text: "bold".to_string(),
            bold: true,
            ..InlineRun::default()
        },
        InlineRun::plain(", "),
        InlineRun {
            text: "italic".to_string(),
            italic: true,
            ..InlineRun::default()
        },
        InlineRun::plain(", "),
        InlineRun {
            text: "old".to_string(),
            strikethrough: true,
            ..InlineRun::default()
        },
        InlineRun::plain(", and "),
        InlineRun {
            text: "docs".to_string(),
            link: Some("https://example.com".to_string()),
            ..InlineRun::default()
        },
        InlineRun {
            text: " ref".to_string(),
            bold: true,
            link: Some("https://example.com".to_string()),
            ..InlineRun::default()
        },
    ];

    let styled = build_inline_styles(&runs, &theme);
    assert_eq!(
        styled.text.as_ref(),
        "Run cargo test with bold, italic, old, and docs ref"
    );

    // Highlights must be strictly sorted, non-overlapping, and on char boundaries.
    let mut prev_end = 0usize;
    for (range, style) in &styled.highlights {
        assert!(range.start >= prev_end);
        assert!(range.start < range.end);
        assert!(styled.text.is_char_boundary(range.start));
        assert!(styled.text.is_char_boundary(range.end));
        assert!(style.background_color.is_none());
        prev_end = range.end;
    }

    // Inline code must appear in BOTH `font_family_overrides` (MONO) and `highlights`
    // with identical range boundaries so GPUI's `apply_font_family_overrides` applies MONO.
    assert_eq!(styled.code_ranges, vec![4..14]);
    assert_eq!(
        styled.font_family_overrides,
        vec![(4..14, theme.fonts.mono.clone())]
    );
    let code_hl = styled
        .highlights
        .iter()
        .find(|(r, _)| *r == (4..14))
        .expect("inline code must emit a highlight run");
    assert_eq!(code_hl.1.color, Some(theme.fg_strong));

    // Bold, italic, strikethrough, and link highlights match theme tokens.
    let bold_hl = styled
        .highlights
        .iter()
        .find(|(r, _)| &styled.text[r.clone()] == "bold")
        .unwrap();
    assert_eq!(bold_hl.1.font_weight, Some(FontWeight::SEMIBOLD));
    assert_eq!(bold_hl.1.color, Some(theme.fg_strong));

    let italic_hl = styled
        .highlights
        .iter()
        .find(|(r, _)| &styled.text[r.clone()] == "italic")
        .unwrap();
    assert_eq!(italic_hl.1.font_style, Some(FontStyle::Italic));

    let strike_hl = styled
        .highlights
        .iter()
        .find(|(r, _)| &styled.text[r.clone()] == "old")
        .unwrap();
    assert!(strike_hl.1.strikethrough.is_some());

    // Adjacent runs with identical URL merge into one clickable InteractiveText link range.
    assert_eq!(styled.links.len(), 1);
    assert_eq!(&styled.text[styled.links[0].range.clone()], "docs ref");
    assert_eq!(styled.links[0].url.as_ref(), "https://example.com");
}
