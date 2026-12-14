use pled_harness_types::ids::CallId;
use pled_harness_types::transcript::ToolStatus;
use pled_harness_types::{AgentId, ImageRef, ToolCallDetails, TranscriptKind};
use serde_json::json;

use super::*;
use crate::transcript::tools::{ToolCallRow, ToolRowStatus};

fn image(n: usize) -> ImageRef {
    ImageRef {
        hash: format!("{n:064x}"),
        mime: "image/png".to_owned(),
        width: Some(100),
        height: Some(140),
        name: Some(format!("report.pdf (p{n})")),
    }
}

fn read_row(path: &str, preview: &str) -> ToolCallRow {
    ToolCallRow::from_transcript(&TranscriptKind::ToolCall {
        call_id: CallId::new("c1"),
        name: "read".to_owned(),
        title: format!("Read {path}"),
        intent: None,
        status: ToolStatus::Ok,
        preview: preview.to_owned(),
        diff: None,
        duration_ms: None,
        task: None,
    })
    .expect("maps")
}

fn details(arguments: serde_json::Value, result: &str, images: Vec<ImageRef>) -> ToolCallDetails {
    ToolCallDetails {
        agent: AgentId::main(),
        call_id: CallId::new("c1"),
        name: "read".to_owned(),
        arguments,
        arguments_truncated: false,
        result: Some(result.to_owned()),
        is_error: false,
        result_truncated: false,
        images,
        patches: Vec::new(),
        truncated: false,
    }
}

#[test]
fn documents_are_told_by_extension() {
    for path in [
        "a.pdf",
        "dir/B.PDF",
        "x.docx",
        "x.pptx",
        "x.xlsx",
        "x.xls",
        "x.ods",
    ] {
        assert!(is_document_path(path), "{path}");
    }
    for path in ["a.rs", "pdf", "notes.pdf.txt", "dir.pdf/readme", ""] {
        assert!(!is_document_path(path), "{path}");
    }
}

#[test]
fn render_mode_shows_the_result_images_and_a_short_note() {
    let result =
        "PDF report.pdf: rendered pages 1 of 1, attached below:\n- page 1 (100×140, image/png)";
    let row = read_row("report.pdf", "pdf render 1/1").with_details(&details(
        json!({"path": "report.pdf", "mode": "render", "pages": "1"}),
        result,
        vec![image(1)],
    ));
    assert_eq!(row.output, result);
    assert_eq!(row.images, vec![image(1)]);
    assert_eq!(row.images_more, 0);
    assert_eq!(row.note.as_deref(), Some("render p1"));
    assert_eq!(row.status, ToolRowStatus::Ok);
}

#[test]
fn markdown_mode_keeps_the_text_without_images_or_mode_note() {
    let result = "PDF report.pdf (pages 1-2 of 2)\n\n## Page 1\n\nHello";
    let plain = read_row("report.pdf", "pdf pages 1-2/2").with_details(&details(
        json!({"path": "report.pdf"}),
        result,
        Vec::new(),
    ));
    assert_eq!(plain.output, result);
    assert!(plain.images.is_empty());
    assert_eq!(plain.note, None);

    let paged = read_row("report.pdf", "").with_details(&details(
        json!({"path": "report.pdf", "mode": "markdown", "pages": "2-3"}),
        result,
        Vec::new(),
    ));
    assert_eq!(paged.note.as_deref(), Some("p2-3"));
}

#[test]
fn images_beyond_the_cap_are_counted_not_kept() {
    let all: Vec<_> = (0..MAX_RESULT_IMAGES + 5).map(image).collect();
    let row = read_row("scan.pdf", "").with_details(&details(
        json!({"path": "scan.pdf", "mode": "images"}),
        "extracted",
        all.clone(),
    ));
    assert_eq!(row.images, all[..MAX_RESULT_IMAGES]);
    assert_eq!(row.images_more, 5);
    assert_eq!(row.note.as_deref(), Some("images"));
}

#[test]
fn office_reads_have_no_pdf_note() {
    let row = read_row("deck.pptx", "").with_details(&details(
        json!({"path": "deck.pptx", "mode": "outline"}),
        "# Slide 1",
        Vec::new(),
    ));
    assert_eq!(row.note, None);
    assert_eq!(row.output, "# Slide 1");
}

#[test]
fn only_reads_take_images() {
    let mut details = details(json!({"command": "pdftoppm x"}), "done", vec![image(1)]);
    details.name = "bash".to_owned();
    let row = ToolCallRow::new("c1", "bash", ToolRowStatus::Ok).with_details(&details);
    assert!(row.images.is_empty());
}
