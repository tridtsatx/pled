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
