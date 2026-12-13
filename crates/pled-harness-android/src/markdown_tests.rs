use super::*;

fn plain(text: &str) -> Span {
    Span {
        text: text.to_string(),
        style: SpanStyle::Plain,
    }
}

fn span(text: &str, style: SpanStyle) -> Span {
    Span {
        text: text.to_string(),
        style,
    }
}

#[test]
fn paragraphs_split_on_blank_lines_and_keep_line_breaks() {
    assert_eq!(
        parse("one\ntwo\n\nthree"),
        vec![
            Block::Paragraph(vec![plain("one\ntwo")]),
            Block::Paragraph(vec![plain("three")]),
        ]
    );
}

#[test]
fn fenced_code_keeps_its_text_and_language() {
    let blocks = parse("before\n```rust\nfn main() {}\n\n  x\n```\nafter");
    assert_eq!(
        blocks,
        vec![
            Block::Paragraph(vec![plain("before")]),
            Block::Code {
                lang: "rust".into(),
                text: "fn main() {}\n\n  x".into()
            },
            Block::Paragraph(vec![plain("after")]),
        ]
    );
}

#[test]
fn an_open_fence_runs_to_the_end_while_streaming() {
    assert_eq!(
        parse("```\nlet a = 1;"),
        vec![Block::Code {
            lang: String::new(),
            text: "let a = 1;".into()
        }]
    );
}

#[test]
fn inline_code_and_bold() {
    assert_eq!(
        parse("run `cargo test` for **all** crates"),
        vec![Block::Paragraph(vec![
            plain("run "),
            span("cargo test", SpanStyle::Code),
            plain(" for "),
            span("all", SpanStyle::Bold),
            plain(" crates"),
        ])]
    );
}

#[test]
fn unmatched_markers_stay_text() {
    assert_eq!(
        parse("a ` b ** c"),
        vec![Block::Paragraph(vec![plain("a ` b ** c")])]
    );
    // Not across lines.
    assert_eq!(
        parse("`a\nb`"),
        vec![Block::Paragraph(vec![plain("`a\nb`")])]
    );
}

#[test]
fn headings_and_lists() {
    assert_eq!(
        parse("## Plan\n- one\n* two\n3. three\n#nospace"),
        vec![
            Block::Heading(vec![plain("Plan")]),
            Block::ListItem {
                marker: "•".into(),
                spans: vec![plain("one")]
            },
            Block::ListItem {
                marker: "•".into(),
                spans: vec![plain("two")]
            },
            Block::ListItem {
                marker: "3.".into(),
                spans: vec![plain("three")]
            },
            Block::Paragraph(vec![plain("#nospace")]),
        ]
    );
}

#[test]
fn non_ascii_text_survives() {
    assert_eq!(
        parse("привет `код` мир"),
        vec![Block::Paragraph(vec![
            plain("привет "),
            span("код", SpanStyle::Code),
            plain(" мир"),
        ])]
    );
}

#[test]
fn empty_input_has_no_blocks() {
    assert!(parse("").is_empty());
    assert!(parse("\n\n").is_empty());
}
