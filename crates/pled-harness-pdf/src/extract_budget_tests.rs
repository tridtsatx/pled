//! The caps one PDF response is held to: image payload budget, character cap, request shape.

use std::path::PathBuf;

use crate::PdfError;
use crate::limits::{MAX_IMAGES_PER_CALL, PdfLimits};
use crate::protocol::{PdfRequest, PdfResponse, WorkerMode};
use crate::test_fixtures::{
    images_with_dedupe_and_caption_pdf, multi_page_text_pdf, scanned_only_pdf,
};

use super::process_request_in_process;

fn write_temp_pdf(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sample.pdf");
    std::fs::write(&path, bytes).expect("write pdf");
    (dir, path)
}

fn request(path: PathBuf, mode: WorkerMode, limits: PdfLimits) -> PdfRequest {
    PdfRequest {
        path,
        mode,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits,
    }
}

#[test]
fn images_over_the_payload_budget_are_omitted_and_reported() {
    let (_dir, path) = write_temp_pdf(&images_with_dedupe_and_caption_pdf());
    let ask = |budget: usize| {
        let mut req = request(
            path.clone(),
            WorkerMode::Images,
            PdfLimits {
                max_image_payload_bytes: budget,
                ..PdfLimits::default()
            },
        );
        req.images = vec!["p1#1".to_string(), "p2#2".to_string()];
        let PdfResponse::Images(res) = process_request_in_process(&req).expect("images") else {
            panic!("expected images");
        };
        res
    };

    let all = ask(PdfLimits::default().max_image_payload_bytes);
    assert_eq!(all.images.len(), 2);
    assert!(all.omitted.is_empty());

    // Room for the first image only: the second is named, not silently dropped.
    let some = ask(all.images[0].data_base64.len());
    assert_eq!(some.images.len(), 1);
    assert_eq!(some.images[0].label, "p1#1");
    assert_eq!(some.omitted, vec!["p2#2".to_string()]);

    let none = ask(0);
    assert!(none.images.is_empty());
    assert_eq!(none.omitted, vec!["p1#1".to_string(), "p2#2".to_string()]);
}

#[test]
fn scanned_pages_over_the_payload_budget_read_as_unrendered() {
    let (_dir, path) = write_temp_pdf(&scanned_only_pdf());
    let limits = PdfLimits {
        max_image_payload_bytes: 0,
        ..PdfLimits::default()
    };
    let req = request(path, WorkerMode::Markdown, limits);
    let PdfResponse::Markdown(res) = process_request_in_process(&req).expect("markdown") else {
        panic!("expected markdown");
    };
    assert!(res.rendered_scanned_pages.is_empty());
    assert_eq!(res.unrendered_scanned_pages, vec![1]);
}

#[test]
fn render_mode_over_the_payload_budget_lists_omitted_pages() {
    let (_dir, path) = write_temp_pdf(&multi_page_text_pdf(3, 2));
    let limits = PdfLimits {
        max_image_payload_bytes: 0,
        ..PdfLimits::default()
    };
    let mut req = request(path, WorkerMode::Render, limits);
    req.pages = Some("1-3".to_string());
    let PdfResponse::Render(res) = process_request_in_process(&req).expect("render") else {
        panic!("expected render");
    };
    assert!(res.pages.is_empty());
    assert_eq!(res.omitted_pages, vec![1, 2, 3]);
}

#[test]
fn a_first_page_over_the_char_cap_is_clipped_and_flagged() {
    let (_dir, path) = write_temp_pdf(&multi_page_text_pdf(3, 40));
    let limits = PdfLimits {
        max_markdown_chars: 120,
        ..PdfLimits::default()
    };
    let req = request(path, WorkerMode::Markdown, limits);
    let PdfResponse::Markdown(res) = process_request_in_process(&req).expect("capped") else {
        panic!("expected markdown");
    };
    assert_eq!(res.shown_pages, vec![1]);
    assert!(res.page_clipped && res.truncated_chars);
    assert!(res.markdown.chars().count() <= 120, "{}", res.markdown);
    assert_eq!(res.next_page, Some(2));
}

#[test]
fn request_shape_is_bounded_before_any_work() {
    let base = || {
        request(
            PathBuf::from("x.pdf"),
            WorkerMode::Images,
            PdfLimits::default(),
        )
    };
    assert!(base().validate().is_ok());

    let mut long_pages = base();
    long_pages.pages = Some("1,".repeat(1000));
    assert!(matches!(
        long_pages.validate(),
        Err(PdfError::InvalidPageSpec(_))
    ));

    let mut many = base();
    many.images = vec!["p1#1".to_string(); MAX_IMAGES_PER_CALL + 1];
    assert!(matches!(
        many.validate(),
        Err(PdfError::TooManyImages { .. })
    ));

    let mut long_id = base();
    long_id.images = vec!["p".repeat(500)];
    assert!(matches!(
        long_id.validate(),
        Err(PdfError::InvalidImageId(_))
    ));
}
