use std::io::{Cursor, Read};

use crate::ast::{Block, ChartSeries, Doc, Footnote, PageSetup, Run, RunStyle};
use crate::error::OfficeError;

use super::{Piece, normalize_color, render, split_page_tokens};

fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn text_run(t: &str) -> Run {
    Run {
        text: t.into(),
        style: RunStyle::default(),
        footnote_id: None,
    }
}

#[test]
fn gost_document_with_chart_table_and_footnote_produces_valid_docx_parts() {
    let doc = Doc::Document {
        page: Some(PageSetup::gost()),
        header: None,
        footer: None,
        footnotes: Some(vec![Footnote {
            id: 1,
            runs: vec![text_run("Cell footnote")],
        }]),
        children: vec![
            Block::Heading {
                level: 1,
                runs: vec![text_run("ВВЕДЕНИЕ")],
            },
            Block::Paragraph {
                align: None,
                runs: vec![
                    text_run("Main text"),
                    Run {
                        text: "1".into(),
                        style: RunStyle {
                            sup: Some(true),
                            ..Default::default()
                        },
                        footnote_id: Some(1),
                    },
                ],
            },
            Block::Table {
                rows: vec![
                    vec![vec![text_run("Col A")], vec![text_run("Col B")]],
                    vec![vec![text_run("1")], vec![text_run("2")]],
                ],
            },
            Block::Chart {
                kind: "bar".into(),
                title: Some("Sales".into()),
                labels: vec!["Q1".into(), "Q2".into()],
                series: vec![ChartSeries {
                    name: "2026".into(),
                    values: vec![10.0, 20.0],
                }],
            },
        ],
    };

    let bytes = render(&doc).expect("render docx");
    let body = part(&bytes, "word/document.xml");
    assert!(body.contains("<w:drawing>"));
    assert!(body.contains("<w:tblHeader />"));
    assert!(body.contains("<w:footnoteReference w:id=\"1\" />"));
    assert!(part(&bytes, "word/footnotes.xml").contains("Cell footnote"));
    assert!(part(&bytes, "[Content_Types].xml").contains("/word/footnotes.xml"));
    assert!(part(&bytes, "word/styles.xml").contains("Times New Roman"));
}

#[test]
fn rejects_stage1_unsupported_diagram_and_formula_nodes() {
    let diagram_doc = Doc::Document {
        page: None,
        header: None,
        footer: None,
        footnotes: None,
        children: vec![Block::Diagram {
            diagram_type: "erd".into(),
            spec: "{}".into(),
        }],
    };
    assert!(matches!(
        render(&diagram_doc),
        Err(OfficeError::UnsupportedNode(_))
    ));

    let formula_doc = Doc::Document {
        page: None,
        header: None,
        footer: None,
        footnotes: None,
        children: vec![Block::Formula {
            latex: "E = mc^2".into(),
            number: Some("1".into()),
        }],
    };
    assert!(matches!(
        render(&formula_doc),
        Err(OfficeError::UnsupportedNode(_))
    ));

    assert_eq!(normalize_color("#f00").as_deref(), Some("ff0000"));
    assert_eq!(
        split_page_tokens("p {{page}}/{{pages}}"),
        vec![
            Piece::Text("p "),
            Piece::Page,
            Piece::Text("/"),
            Piece::Pages
        ]
    );
}
