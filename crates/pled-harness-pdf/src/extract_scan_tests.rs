//! Per-page scan classification and page-scoped image indexing.

use crate::limits::WorkerLimits;
use crate::protocol::{MarkdownResult, WorkerMode, WorkerRequest, WorkerResponse};
use crate::test_fixtures::scan::{PageKind, nested_forms_pdf, pages_pdf};

use super::process_request_in_process;

const OCR_TEXT: &str = "Invoice number 4711 was issued to the customer on the first of March";

fn read_markdown(
    pdf: &[u8],
    pages: Option<&str>,
    render_scanned: bool,
) -> Result<MarkdownResult, crate::PdfError> {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sample.pdf");
    std::fs::write(&path, pdf).expect("write pdf");
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: pages.map(str::to_string),
        images: Vec::new(),
        render_scanned,
        limits: WorkerLimits::default(),
        fault: None,
    };
    match process_request_in_process(&req)? {
        WorkerResponse::Markdown(res) => Ok(res),
        other => panic!("expected markdown response, got {other:?}"),
    }
}

#[test]
fn ocr_scan_keeps_its_text_layer_for_models_without_vision() {
    let pdf = pages_pdf(&[PageKind::OcrScan(OCR_TEXT)]);
    let res = read_markdown(&pdf, None, false).expect("markdown");
    assert!(res.scanned_pages.is_empty(), "{:?}", res.scanned_pages);
    assert!(res.markdown.contains(OCR_TEXT), "{}", res.markdown);
    assert!(!res.markdown.contains("lacks vision"), "{}", res.markdown);
    assert!(res.rendered_scanned_pages.is_empty());
}

#[test]
fn ocr_scan_is_rendered_for_vision_models_since_its_layer_is_flagged_unreliable() {
    let pdf = pages_pdf(&[PageKind::OcrScan(OCR_TEXT)]);
    let res = read_markdown(&pdf, None, true).expect("markdown");
    assert_eq!(res.scanned_pages, vec![1]);
    assert_eq!(res.rendered_scanned_pages.len(), 1);
}

#[test]
fn ocr_scan_falls_back_to_its_text_when_no_render_slot_is_left() {
    let kinds = [PageKind::OcrScan(OCR_TEXT); 6];
    let res = read_markdown(&pages_pdf(&kinds), None, true).expect("markdown");
    // Four slots are spent on the first pages; the rest keep their text.
    assert_eq!(res.scanned_pages, vec![1, 2, 3, 4]);
    assert_eq!(res.rendered_scanned_pages.len(), 4);
    assert!(res.markdown.contains(OCR_TEXT), "{}", res.markdown);
    assert!(res.unrendered_scanned_pages.is_empty());
}

#[test]
fn scanned_majority_does_not_swallow_the_real_text_page() {
    let pdf = pages_pdf(&[
        PageKind::Scan,
        PageKind::Scan,
        PageKind::Text("Quarterly revenue grew by twelve percent"),
        PageKind::Scan,
    ]);
    for render in [true, false] {
        let res = read_markdown(&pdf, None, render).expect("markdown");
        assert_eq!(res.scanned_pages, vec![1, 2, 4], "render={render}");
        assert!(
            res.markdown
                .contains("Quarterly revenue grew by twelve percent"),
            "render={render}:\n{}",
            res.markdown
        );
        let rendered: Vec<u32> = res.rendered_scanned_pages.iter().map(|p| p.page).collect();
        assert_eq!(rendered, if render { vec![1, 2, 4] } else { Vec::new() });
    }
}

#[test]
fn full_page_background_fills_neither_count_as_scans_nor_take_render_slots() {
    let mut kinds = vec![PageKind::BackgroundOnly; 5];
    kinds.push(PageKind::Scan);
    kinds.push(PageKind::BackgroundText("Text over a grey background"));
    let res = read_markdown(&pages_pdf(&kinds), None, true).expect("markdown");
    assert_eq!(res.scanned_pages, vec![6], "{}", res.markdown);
    assert_eq!(res.rendered_scanned_pages.len(), 1);
    assert!(res.unrendered_scanned_pages.is_empty());
    assert!(
        res.markdown.contains("Text over a grey background"),
        "{}",
        res.markdown
    );
    assert!(res.markdown.contains("(blank page)"), "{}", res.markdown);
}

#[test]
fn selecting_page_one_never_reads_expensive_later_pages() {
    // Page 2 draws ~10^7 form operations: far past the scan budget.
    let pdf = nested_forms_pdf(7, 10, false);

    let first = read_markdown(&pdf, Some("1"), true).expect("page 1 alone");
    assert_eq!(first.shown_pages, vec![1]);
    assert!(
        first.markdown.contains("Plain first page"),
        "{}",
        first.markdown
    );

    for pages in [None, Some("2"), Some("1-2")] {
        let err = read_markdown(&pdf, pages, true).expect_err("budget error");
        assert!(
            err.to_string().contains("operation budget"),
            "pages={pages:?}: {err}"
        );
    }
}

#[test]
fn images_mode_reads_only_the_page_named_by_the_id() {
    let pdf = nested_forms_pdf(7, 10, false);
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sample.pdf");
    std::fs::write(&path, &pdf).expect("write pdf");
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Images,
        pages: None,
        images: vec!["p1#1".to_string()],
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let err = process_request_in_process(&req).expect_err("page 1 has no images");
    let message = err.to_string();
    assert!(message.contains("page 1 has no extractable"), "{message}");
}
