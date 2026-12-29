use std::path::PathBuf;

use pled_harness_doc_types::pdf::limits::PdfLimits;
use pled_harness_doc_types::pdf::{
    ImagesResult, MarkdownResult, PdfRequest, PdfResponse, PreparedImagePayload, RenderResult,
    WorkerMode,
};

use super::check;
use crate::error::DocError;
use crate::protocol::{DocRequest, DocResponse, OfficeRequest, OfficeResult};

fn pdf_request(mode: WorkerMode) -> DocRequest {
    DocRequest::pdf(PdfRequest {
        path: PathBuf::from("a.pdf"),
        mode,
        pages: None,
        images: vec!["p1#1".to_string(), "p1#2".to_string()],
        render_scanned: true,
        limits: PdfLimits::default(),
    })
}

fn image(mime: &str, side: u32) -> PreparedImagePayload {
    PreparedImagePayload {
        label: "p1#1".to_string(),
        page: 1,
        mime: mime.to_string(),
        width: side,
        height: side,
        data_base64: "QUJD".to_string(),
    }
}

fn markdown_result(markdown: &str) -> MarkdownResult {
    MarkdownResult {
        total_pages: 3,
        shown_pages: vec![1, 2],
        truncated_pages: true,
        truncated_chars: false,
        page_clipped: false,
        next_page: Some(3),
        markdown: markdown.to_string(),
        scanned_pages: Vec::new(),
        rendered_scanned_pages: Vec::new(),
        unrendered_scanned_pages: Vec::new(),
        listed_images: 0,
    }
}

fn rejected(req: &DocRequest, response: DocResponse) -> String {
    match check(req, &response) {
        Err(DocError::Protocol(message)) => message,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

#[test]
fn an_honest_markdown_response_passes() {
    let req = pdf_request(WorkerMode::Markdown);
    let res = DocResponse::Pdf(PdfResponse::Markdown(markdown_result("# hi")));
    assert!(check(&req, &res).is_ok());
}

#[test]
fn markdown_over_the_requested_char_cap_is_rejected() {
    let mut req = pdf_request(WorkerMode::Markdown);
    if let crate::protocol::DocJob::Pdf(pdf) = &mut req.job {
        pdf.limits.max_markdown_chars = 10;
    }
    let res = DocResponse::Pdf(PdfResponse::Markdown(markdown_result(&"x".repeat(11))));
    assert!(rejected(&req, res).contains("chars"));
}

#[test]
fn an_image_type_that_would_become_a_file_extension_is_allowlisted() {
    let req = pdf_request(WorkerMode::Images);
    let with = |mime: &str, side: u32| {
        DocResponse::Pdf(PdfResponse::Images(ImagesResult {
            total_pages: 1,
            images: vec![image(mime, side)],
            omitted: Vec::new(),
        }))
    };
    assert!(check(&req, &with("image/png", 10)).is_ok());
    assert!(check(&req, &with("image/jpeg", 1568)).is_ok());
    assert!(rejected(&req, with("../../etc/x", 10)).contains("type"));
    assert!(rejected(&req, with("image/svg+xml", 10)).contains("type"));
    assert!(rejected(&req, with("image/png", 1569)).contains("dimensions"));
    assert!(rejected(&req, with("image/png", 0)).contains("dimensions"));
}

#[test]
fn more_images_than_requested_are_rejected() {
    let req = pdf_request(WorkerMode::Images);
    let res = DocResponse::Pdf(PdfResponse::Images(ImagesResult {
        total_pages: 1,
        images: vec![image("image/png", 10); 3],
        omitted: Vec::new(),
    }));
    assert!(rejected(&req, res).contains("requested"));
}

#[test]
fn rendered_pages_are_bounded_by_count_and_budget() {
    let mut req = pdf_request(WorkerMode::Render);
    let many = DocResponse::Pdf(PdfResponse::Render(RenderResult {
        total_pages: 50,
        pages: vec![image("image/png", 10); PdfLimits::default().max_render_pages + 1],
        truncated_pages: false,
        next_page: None,
        omitted_pages: Vec::new(),
    }));
    assert!(rejected(&req, many).contains("rendered pages"));

    if let crate::protocol::DocJob::Pdf(pdf) = &mut req.job {
        pdf.limits.max_image_payload_bytes = 4;
    }
    let two = DocResponse::Pdf(PdfResponse::Render(RenderResult {
        total_pages: 2,
        pages: vec![image("image/png", 10); 2],
        truncated_pages: false,
        next_page: None,
        omitted_pages: Vec::new(),
    }));
    assert!(rejected(&req, two).contains("budget"));
}

#[test]
fn an_answer_for_the_wrong_kind_of_document_is_rejected() {
    let req = pdf_request(WorkerMode::Markdown);
    let office = DocResponse::Office(OfficeResult {
        markdown: String::new(),
        truncated: false,
    });
    assert!(rejected(&req, office).contains("different kind"));

    let images = DocResponse::Pdf(PdfResponse::Images(ImagesResult {
        total_pages: 1,
        images: Vec::new(),
        omitted: Vec::new(),
    }));
    assert!(rejected(&req, images).contains("mode"));
}

#[test]
fn office_markdown_over_its_cap_and_oversized_failures_are_rejected() {
    let mut office = OfficeRequest::new(PathBuf::from("a.xlsx"), "xlsx");
    office.max_markdown_chars = 5;
    let req = DocRequest::office(office);
    let long = DocResponse::Office(OfficeResult {
        markdown: "123456".to_string(),
        truncated: false,
    });
    assert!(rejected(&req, long).contains("chars"));
    let failed = DocResponse::OfficeFailed {
        message: "e".repeat(20_000),
    };
    assert!(rejected(&req, failed).contains("too long"));
}
