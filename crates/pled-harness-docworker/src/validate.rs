//! Re-validation of a worker's response against the limits of the request it answers.
//!
//! The worker is the one component that parses hostile files, so the parent does not take
//! its word: counts, sizes, dimensions and MIME types are checked here before anything is
//! stored or shown (the MIME type becomes a file extension in the image store).

use pled_harness_doc_types::pdf::limits::{
    MAX_IMAGE_ID_CHARS, MAX_PREPARED_IMAGE_BYTES, MAX_RENDER_LONG_SIDE, PdfLimits,
};
use pled_harness_doc_types::pdf::{
    ImagesResult, MarkdownResult, PdfResponse, PreparedImagePayload, RenderResult, WorkerMode,
};

use crate::error::DocError;
use crate::protocol::{DocJob, DocRequest, DocResponse, OfficeResult};

/// MIME types `pled-harness-image` prepares images into.
const MIME_ALLOWLIST: &[&str] = &["image/png", "image/jpeg"];
/// Longest image label (`"p3#2"`, `"page 3"`).
const MAX_LABEL_CHARS: usize = 64;
/// Largest serialized failure the parent will relay.
const MAX_FAILURE_BYTES: usize = 8 * 1024;

#[cfg(test)]
#[path = "validate_tests.rs"]
mod validate_tests;

fn reject(what: impl std::fmt::Display) -> DocError {
    DocError::Protocol(format!("worker response rejected: {what}"))
}

pub(crate) fn check(req: &DocRequest, response: &DocResponse) -> Result<(), DocError> {
    match &req.job {
        DocJob::Pdf(pdf) => match response {
            DocResponse::Pdf(res) => match pdf.mode {
                WorkerMode::Markdown => match res {
                    PdfResponse::Markdown(r) => markdown(&pdf.limits, r),
                    PdfResponse::Images(_) | PdfResponse::Render(_) => {
                        Err(reject("answer does not match the requested pdf mode"))
                    }
                },
                WorkerMode::Images => match res {
                    PdfResponse::Images(r) => images(&pdf.limits, pdf.images.len(), r),
                    PdfResponse::Markdown(_) | PdfResponse::Render(_) => {
                        Err(reject("answer does not match the requested pdf mode"))
                    }
                },
                WorkerMode::Render => match res {
                    PdfResponse::Render(r) => render(&pdf.limits, r),
                    PdfResponse::Markdown(_) | PdfResponse::Images(_) => {
                        Err(reject("answer does not match the requested pdf mode"))
                    }
                },
            },
            DocResponse::PdfFailed(wire) => failure_size(wire),
            DocResponse::Office(_)
            | DocResponse::OfficeBuild(_)
            | DocResponse::OfficeCheck(_)
            | DocResponse::OfficeFailed { .. } => {
                Err(reject("answer is for a different kind of document"))
            }
        },
        DocJob::Office(office) => match response {
            DocResponse::Office(res) => office_result(office.max_markdown_chars, res),
            DocResponse::OfficeFailed { message } => failure_size(message),
            DocResponse::Pdf(_)
            | DocResponse::PdfFailed(_)
            | DocResponse::OfficeBuild(_)
            | DocResponse::OfficeCheck(_) => {
                Err(reject("answer is for a different kind of document"))
            }
        },
        DocJob::OfficeBuild(_) => match response {
            DocResponse::OfficeBuild(_) => Ok(()),
            DocResponse::OfficeFailed { message } => failure_size(message),
            DocResponse::Pdf(_)
            | DocResponse::PdfFailed(_)
            | DocResponse::Office(_)
            | DocResponse::OfficeCheck(_) => {
                Err(reject("answer is for a different kind of document"))
            }
        },
        DocJob::OfficeCheck(_) => match response {
            DocResponse::OfficeCheck(_) => Ok(()),
            DocResponse::OfficeFailed { message } => failure_size(message),
            DocResponse::Pdf(_)
            | DocResponse::PdfFailed(_)
            | DocResponse::Office(_)
            | DocResponse::OfficeBuild(_) => {
                Err(reject("answer is for a different kind of document"))
            }
        },
    }
}

fn failure_size(failure: &impl serde::Serialize) -> Result<(), DocError> {
    let size = serde_json::to_vec(failure).map_or(usize::MAX, |bytes| bytes.len());
    if size > MAX_FAILURE_BYTES {
        return Err(reject("error report is too long"));
    }
    Ok(())
}

fn office_result(max_chars: usize, res: &OfficeResult) -> Result<(), DocError> {
    if res.markdown.chars().count() > max_chars {
        return Err(reject(format!("markdown is over {max_chars} chars")));
    }
    Ok(())
}

fn markdown(limits: &PdfLimits, res: &MarkdownResult) -> Result<(), DocError> {
    if res.markdown.chars().count() > limits.max_markdown_chars {
        return Err(reject(format!(
            "markdown is over {} chars",
            limits.max_markdown_chars
        )));
    }
    if res.shown_pages.len() > limits.max_markdown_pages {
        return Err(reject("too many pages shown"));
    }
    if res
        .shown_pages
        .iter()
        .chain(&res.scanned_pages)
        .chain(&res.unrendered_scanned_pages)
        .chain(res.next_page.as_ref())
        .any(|&page| page == 0 || page > res.total_pages)
    {
        return Err(reject("page number out of range"));
    }
    if res.scanned_pages.len() > res.shown_pages.len()
        || res.unrendered_scanned_pages.len() > res.shown_pages.len()
    {
        return Err(reject("more scanned pages than shown pages"));
    }
    if res.rendered_scanned_pages.len() > limits.max_auto_render_scanned_pages {
        return Err(reject("too many rendered scanned pages"));
    }
    if res.listed_images > res.markdown.len() {
        return Err(reject("image count does not fit the markdown"));
    }
    image_payloads(limits, &res.rendered_scanned_pages, res.total_pages)
}

fn images(limits: &PdfLimits, requested: usize, res: &ImagesResult) -> Result<(), DocError> {
    let capped = requested.min(limits.max_images_per_call);
    if res.images.len() + res.omitted.len() > capped {
        return Err(reject("more images than were requested"));
    }
    if res
        .omitted
        .iter()
        .any(|id| id.chars().count() > MAX_IMAGE_ID_CHARS)
    {
        return Err(reject("image id is too long"));
    }
    image_payloads(limits, &res.images, res.total_pages)
}

fn render(limits: &PdfLimits, res: &RenderResult) -> Result<(), DocError> {
    if res.pages.len() + res.omitted_pages.len() > limits.max_render_pages {
        return Err(reject("more rendered pages than allowed"));
    }
    if res
        .omitted_pages
        .iter()
        .chain(res.next_page.as_ref())
        .any(|&page| page == 0 || page > res.total_pages)
    {
        return Err(reject("page number out of range"));
    }
    image_payloads(limits, &res.pages, res.total_pages)
}

fn image_payloads(
    limits: &PdfLimits,
    payloads: &[PreparedImagePayload],
    total_pages: u32,
) -> Result<(), DocError> {
    let max_base64 = MAX_PREPARED_IMAGE_BYTES / 3 * 4 + 8;
    let mut total = 0usize;
    for image in payloads {
        if !MIME_ALLOWLIST.contains(&image.mime.as_str()) {
            return Err(reject("unexpected image type"));
        }
        let side_ok = |side: u32| (1..=MAX_RENDER_LONG_SIDE).contains(&side);
        if !side_ok(image.width) || !side_ok(image.height) {
            return Err(reject("image dimensions out of range"));
        }
        if image.label.chars().count() > MAX_LABEL_CHARS {
            return Err(reject("image label is too long"));
        }
        if image.page == 0 || image.page > total_pages {
            return Err(reject("image page out of range"));
        }
        if image.data_base64.len() > max_base64 {
            return Err(reject("image is over the size cap"));
        }
        total = total.saturating_add(image.data_base64.len());
    }
    if total > limits.max_image_payload_bytes {
        return Err(reject("images are over the payload budget"));
    }
    Ok(())
}
