use super::*;

#[test]
fn parses_headings_with_level_and_inline_styles() {
    let md = "# Title\n\n### Sub *em* **bold** ~~strike~~ `code`";
    let blocks = parse(md);
    assert_eq!(
        blocks,
        vec![
            Block::Heading {
                level: 1,
                runs: vec![InlineRun::plain("Title")],
            },
            Block::Heading {
                level: 3,
                runs: vec![
                    InlineRun::plain("Sub "),
                    InlineRun {
                        text: "em".to_string(),
                        italic: true,
                        ..Default::default()
                    },
                    InlineRun::plain(" "),
                    InlineRun {
                        text: "bold".to_string(),
                        bold: true,
                        ..Default::default()
                    },
                    InlineRun::plain(" "),
                    InlineRun {
                        text: "strike".to_string(),
                        strikethrough: true,
                        ..Default::default()
                    },
                    InlineRun::plain(" "),
                    InlineRun {
                        text: "code".to_string(),
                        code: true,
                        ..Default::default()
                    },
                ],
            },
        ]
    );
}

#[test]
fn parses_closed_and_unclosed_streaming_fences() {
    let closed = parse("```rust\nfn main() {}\n```");
    assert_eq!(
        closed,
        vec![Block::Code {
            language: Some("rust".to_string()),
            lang: Some(Lang::Rust),
            text: "fn main() {}\n".to_string(),
            closed: true,
        }]
    );

    let open = parse("```rust\nfn main() {\n    let x = 1;\n");
    assert_eq!(
        open,
        vec![Block::Code {
            language: Some("rust".to_string()),
            lang: Some(Lang::Rust),
            text: "fn main() {\n    let x = 1;\n".to_string(),
            closed: false,
        }]
    );

    let header_only = parse("```python");
    assert_eq!(
        header_only,
        vec![Block::Code {
            language: Some("python".to_string()),
            lang: Some(Lang::Python),
            text: String::new(),
            closed: false,
        }]
    );

    let four_backticks_open = parse("````rust\n```\n");
    assert_eq!(
        four_backticks_open,
        vec![Block::Code {
            language: Some("rust".to_string()),
            lang: Some(Lang::Rust),
            text: "```\n".to_string(),
            closed: false,
        }]
    );

    let tilde_closed = parse("~~~\nhi\n~~~");
    assert_eq!(
        tilde_closed,
        vec![Block::Code {
            language: None,
            lang: None,
            text: "hi\n".to_string(),
            closed: true,
        }]
    );
}

#[test]
fn parses_nested_ordered_and_unordered_lists() {
    let md = "\
1. First
   - Nested a
   - Nested b
2. Second";
    let blocks = parse(md);
    assert_eq!(
        blocks,
        vec![Block::List {
            ordered: true,
            start: 1,
            items: vec![
                ListItem {
                    blocks: vec![
                        Block::Paragraph(vec![InlineRun::plain("First")]),
                        Block::List {
                            ordered: false,
                            start: 1,
                            items: vec![
                                ListItem {
                                    blocks: vec![Block::Paragraph(vec![InlineRun::plain(
                                        "Nested a"
                                    )])],
                                },
                                ListItem {
                                    blocks: vec![Block::Paragraph(vec![InlineRun::plain(
                                        "Nested b"
                                    )])],
                                },
                            ],
                        },
                    ],
                },
                ListItem {
                    blocks: vec![Block::Paragraph(vec![InlineRun::plain("Second")])],
                },
            ],
        }]
    );
}

#[test]
fn parses_blockquote_table_and_thematic_break() {
    let md = "\
> Quote one
>
> Quote two

---

| Name | Age | Score |
| :--- | :---: | ---: |
| Alice | 30 | 99 |";
    let blocks = parse(md);
    assert_eq!(
        blocks,
        vec![
            Block::BlockQuote(vec![
                Block::Paragraph(vec![InlineRun::plain("Quote one")]),
                Block::Paragraph(vec![InlineRun::plain("Quote two")]),
            ]),
            Block::ThematicBreak,
            Block::Table {
                alignments: vec![
                    TableAlignment::Left,
                    TableAlignment::Center,
                    TableAlignment::Right,
                ],
                header: vec!["Name".to_string(), "Age".to_string(), "Score".to_string()],
                rows: vec![vec![
                    "Alice".to_string(),
                    "30".to_string(),
                    "99".to_string(),
                ]],
            },
        ]
    );
}

#[test]
fn parses_links_and_preserves_url_across_inline_runs() {
    let md = "[**bold** link](https://example.com) and [](https://empty.test)";
    let blocks = parse(md);
    assert_eq!(
        blocks,
        vec![Block::Paragraph(vec![
            InlineRun {
                text: "bold".to_string(),
                bold: true,
                link: Some("https://example.com".to_string()),
                ..Default::default()
            },
            InlineRun {
                text: " link".to_string(),
                link: Some("https://example.com".to_string()),
                ..Default::default()
            },
            InlineRun::plain(" and "),
            InlineRun {
                text: String::new(),
                link: Some("https://empty.test".to_string()),
                ..Default::default()
            },
        ])]
    );
}
