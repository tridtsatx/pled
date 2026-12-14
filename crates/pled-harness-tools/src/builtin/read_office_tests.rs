use std::sync::Arc;

use pled_harness_office::{OutputFormat, build_dsl};
use serde_json::json;

use crate::Tool;
use crate::builtin::read::ReadTool;
use crate::test_support::{StubToolHost, stub_ctx};

fn ctx_in(dir: &std::path::Path) -> (crate::ToolCtx, Arc<StubToolHost>) {
    let host = Arc::new(StubToolHost::default());
    let mut ctx = stub_ctx(host.clone());
    ctx.cwd = dir.to_path_buf();
    (ctx, host)
}

#[tokio::test]
async fn read_dispatches_docx_pptx_xlsx_as_plain_numbered_markdown() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (docx, _) = build_dsl(
        "<document><heading level=\"1\">Spec</heading><paragraph>Alpha <b>Beta</b></paragraph></document>",
        OutputFormat::Docx,
    )
    .expect("docx");
    let (pptx, _) = build_dsl(
        "<presentation><slide layout=\"title\"><title>Deck Title</title><notes>Say hi</notes></slide></presentation>",
        OutputFormat::Pptx,
    )
    .expect("pptx");
    let (xlsx, _) = build_dsl(
        "<workbook><worksheet name=\"Data\"><row><cell>K</cell><cell>V</cell></row><row><cell>one</cell><cell type=\"number\">7</cell></row></worksheet></workbook>",
        OutputFormat::Xlsx,
    )
    .expect("xlsx");

    tokio::fs::write(tmp.path().join("doc.docx"), docx)
        .await
        .unwrap();
    tokio::fs::write(tmp.path().join("deck.pptx"), pptx)
        .await
        .unwrap();
    tokio::fs::write(tmp.path().join("sheet.xlsx"), xlsx)
        .await
        .unwrap();

    let (ctx, host) = ctx_in(tmp.path());

    let out_docx = ReadTool
        .call(json!({"path": "doc.docx"}), &ctx)
        .await
        .expect("read docx");
    assert!(
        out_docx.content.contains("     1\t# Spec"),
        "{}",
        out_docx.content
    );
    assert!(
        out_docx.content.contains("Alpha **Beta**"),
        "{}",
        out_docx.content
    );
    assert!(!out_docx.content.contains('#') || out_docx.content.contains("\t# Spec"));

    let out_pptx = ReadTool
        .call(json!({"path": "deck.pptx"}), &ctx)
        .await
        .expect("read pptx");
    assert!(
        out_pptx.content.contains("## Slide 1"),
        "{}",
        out_pptx.content
    );
    assert!(
        out_pptx.content.contains("Deck Title"),
        "{}",
        out_pptx.content
    );
    assert!(
        out_pptx.content.contains("> Notes: Say hi"),
        "{}",
        out_pptx.content
    );

    let out_xlsx = ReadTool
        .call(json!({"path": "sheet.xlsx", "limit": 2}), &ctx)
        .await
        .expect("read xlsx paged");
    assert!(out_xlsx.content.contains("## Data"), "{}", out_xlsx.content);
    assert!(
        out_xlsx.content.contains("more line"),
        "{}",
        out_xlsx.content
    );

    // Outline selectors are refused cleanly on Office files.
    let err = ReadTool
        .call(json!({"path": "doc.docx", "mode": "outline"}), &ctx)
        .await
        .expect_err("outline unsupported");
    assert!(err.to_string().contains("Office"), "{err}");

    // No ledger reads recorded (Office views are not editable via `edit`).
    assert!(!host.ledger.calls().iter().any(|c| c.starts_with("read ")));
}

#[tokio::test]
async fn corrupt_office_file_returns_tool_error() {
    let tmp = tempfile::tempdir().expect("tempdir");
    tokio::fs::write(tmp.path().join("bad.docx"), b"not a zip")
        .await
        .unwrap();
    let (ctx, _) = ctx_in(tmp.path());
    let err = ReadTool
        .call(json!({"path": "bad.docx"}), &ctx)
        .await
        .expect_err("corrupt docx should fail");
    assert!(err.to_string().contains("bad.docx"), "{err}");
}

/// Row numbers (`{n:>6}\t…`) of a plain-numbered listing.
fn row_numbers(content: &str) -> Vec<usize> {
    content
        .lines()
        .filter_map(|l| l.split_once('\t')?.0.trim().parse().ok())
        .collect()
}

fn xlsx_with_rows(rows: &[String]) -> Vec<u8> {
    let body: String = rows.iter().map(|row| format!("<row>{row}</row>")).collect();
    let dsl = format!("<workbook><worksheet name=\"Data\">{body}</worksheet></workbook>");
    build_dsl(&dsl, OutputFormat::Xlsx).expect("xlsx").0
}

#[test]
fn wrapped_lines_keep_blank_rows_and_split_long_ones_on_char_boundaries() {
    use super::wrapped_lines;
    let rows: Vec<&str> = wrapped_lines("ab\n\nабвгде\nz", 4).collect();
    assert_eq!(rows, vec!["ab", "", "абвг", "де", "z"]);
}

#[tokio::test]
async fn office_paging_hint_matches_what_the_model_gets_under_a_small_cap() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let rows: Vec<String> = (0..300)
        .map(|i| format!("<cell>row number {i} with some text</cell>"))
        .collect();
    tokio::fs::write(tmp.path().join("big.xlsx"), xlsx_with_rows(&rows))
        .await
        .unwrap();
    let (mut ctx, _) = ctx_in(tmp.path());
    ctx.output_cap_chars = 2_000;

    let first = ReadTool
        .call(json!({"path": "big.xlsx"}), &ctx)
        .await
        .expect("first page");
    assert!(first.content.chars().count() <= 2_000, "{}", first.content);
    let numbers = row_numbers(&first.content);
    let last = *numbers.last().expect("rows");
    assert_eq!(numbers, (1..=last).collect::<Vec<_>>(), "no row skipped");
    assert!(
        first
            .content
            .contains(&format!("read with offset={}", last + 1)),
        "the footer names the row after the last delivered one:\n{}",
        first.content
    );

    let second = ReadTool
        .call(json!({"path": "big.xlsx", "offset": last + 1}), &ctx)
        .await
        .expect("second page");
    assert_eq!(row_numbers(&second.content).first(), Some(&(last + 1)));
}

#[tokio::test]
async fn a_row_wider_than_the_cap_is_still_readable_in_pieces() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let wide: String = (0..200)
        .map(|i| format!("<cell>cell-{i}-text</cell>"))
        .collect();
    tokio::fs::write(tmp.path().join("wide.xlsx"), xlsx_with_rows(&[wide]))
        .await
        .unwrap();
    let (mut ctx, _) = ctx_in(tmp.path());
    ctx.output_cap_chars = 1_500;

    let mut offset = 1usize;
    let mut text = String::new();
    for _ in 0..200 {
        let page = ReadTool
            .call(json!({"path": "wide.xlsx", "offset": offset}), &ctx)
            .await
            .expect("page of a wide row");
        assert!(page.content.chars().count() <= 1_500, "{}", page.content);
        assert!(!page.content.contains("grep"), "{}", page.content);
        for line in page.content.lines() {
            if let Some((_, body)) = line.split_once('\t') {
                text.push_str(body);
            }
        }
        match page.content.rsplit_once("read with offset=") {
            Some((_, next)) => {
                let number = next.lines().next().unwrap_or_default();
                offset = number.trim().parse().expect("offset in footer");
            }
            None => break,
        }
    }
    assert!(
        text.contains("cell-0-text") && text.contains("cell-199-text"),
        "wide row lost cells"
    );
}
