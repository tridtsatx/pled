use std::io::{Cursor, Write};

use super::{Caps, collapse_newlines, render, to_markdown, to_markdown_with_limits};
use crate::error::OfficeError;
use crate::ooxml;

fn docx(body: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    );
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn p(style: Option<&str>, list: bool, runs: &str) -> String {
    let mut ppr = String::new();
    if let Some(s) = style {
        ppr.push_str(&format!(r#"<w:pStyle w:val="{s}"/>"#));
    }
    if list {
        ppr.push_str(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#);
    }
    format!("<w:p><w:pPr>{ppr}</w:pPr>{runs}</w:p>")
}

fn r(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn bold(text: &str) -> String {
    format!(r#"<w:r><w:rPr><w:b/></w:rPr><w:t>{text}</w:t></w:r>"#)
}

fn cell(text: &str) -> String {
    format!("<w:tc><w:p>{}</w:p></w:tc>", r(text))
}

#[test]
fn extracts_headings_lists_bold_and_tables() {
    let body = [
        p(Some("Heading1"), false, &r("Правила оформления")),
        p(
            None,
            false,
            &format!("{}{}", r("Оформление по "), bold("ГОСТ 7.32-2017")),
        ),
        p(None, true, &r("поля: 30 мм")),
        p(Some("Заголовок2"), false, &r("Листинги")),
        format!(
            "<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
            cell("Параметр"),
            cell("Значение"),
            cell("Шрифт"),
            cell("Courier | 12 pt"),
        ),
    ]
    .concat();

    assert_eq!(
        to_markdown(&docx(&body)).unwrap(),
        "# Правила оформления\n\n\
         Оформление по **ГОСТ 7.32-2017**\n\n\
         - поля: 30 мм\n\
         ## Листинги\n\n\
         | Параметр | Значение |\n\
         | --- | --- |\n\
         | Шрифт | Courier \\| 12 pt |\n"
    );
}

#[test]
fn xml_entities_stay_inside_formatted_run() {
    let body = p(None, false, &bold("R &amp; D &#x2014; &#49;"));
    assert_eq!(to_markdown(&docx(&body)).unwrap(), "**R & D — 1**\n");
}

#[test]
fn rejects_xml_budget_and_zip_entry_limits() {
    let bytes = docx(&p(None, false, &r(&"a".repeat(512))));
    let err =
        to_markdown_with_limits(&bytes, ooxml::MAX_ZIP_ENTRIES, 128, Caps::default()).unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");

    let err = to_markdown_with_limits(&bytes, 0, ooxml::MAX_TOTAL_XML_BYTES, Caps::default())
        .unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");
    assert_eq!(collapse_newlines("a\n\n\n\nb"), "a\n\nb");
}

fn body_markdown(body: &str) -> String {
    to_markdown(&docx(body)).unwrap()
}

#[test]
fn nested_table_keeps_outer_rows_and_cells() {
    let inner = format!("<w:tbl><w:tr>{}{}</w:tr></w:tbl>", cell("in1"), cell("in2"));
    let outer = format!(
        "<w:tbl><w:tr>{}<w:tc><w:p>{}</w:p>{inner}</w:tc></w:tr><w:tr>{}{}</w:tr></w:tbl>",
        cell("A"),
        r("B"),
        cell("C"),
        cell("D"),
    );
    assert_eq!(
        body_markdown(&outer),
        "| A | B in1 in2 |\n| --- | --- |\n| C | D |\n"
    );
}

#[test]
fn deleted_text_field_codes_and_fallbacks_are_not_read() {
    let body = p(
        None,
        false,
        concat!(
            r#"<w:r><w:t>kept </w:t></w:r>"#,
            r#"<w:del w:id="1"><w:r><w:delText>gone</w:delText></w:r><w:r><w:t>also gone</w:t></w:r></w:del>"#,
            r#"<w:r><w:instrText xml:space="preserve"> HYPERLINK "http://x" </w:instrText></w:r>"#,
            r#"<mc:AlternateContent xmlns:mc="mc"><mc:Choice Requires="wps"><w:r><w:t>shape</w:t></w:r></mc:Choice>"#,
            r#"<mc:Fallback><w:r><w:t>shape</w:t></w:r></mc:Fallback></mc:AlternateContent>"#,
            r#"<w:r><w:t> end</w:t></w:r>"#,
        ),
    );
    assert_eq!(body_markdown(&body), "kept shape end\n");
}

#[test]
fn table_cell_and_markdown_caps_fail_with_limit() {
    let row = format!("<w:tr>{}</w:tr>", cell("x").repeat(4));
    let xml = |rows: usize| format!("<w:body><w:tbl>{}</w:tbl></w:body>", row.repeat(rows));
    let caps = Caps {
        table_cells: 12,
        markdown_bytes: ooxml::MAX_MARKDOWN_BYTES,
    };
    assert!(render(&xml(3), caps).is_ok());
    let err = render(&xml(4), caps).unwrap_err();
    assert!(matches!(err, OfficeError::Limit(m) if m.contains("table")));

    let caps = Caps {
        table_cells: ooxml::MAX_TABLE_CELLS,
        markdown_bytes: 64,
    };
    let big = format!("<w:body>{}</w:body>", p(None, false, &r(&"y".repeat(200))));
    assert!(matches!(render(&big, caps), Err(OfficeError::Limit(_))));
}
