//! Re-exports of PDF wire types from `pled-harness-doc-types`, plus the
//! `pled-harness-image` conversion helper used only inside the PDF engine.

pub use pled_harness_doc_types::pdf::{
    ImagesResult, MarkdownResult, PdfRequest, PdfResponse, PreparedImagePayload, RenderResult,
    RenderedPage, WorkerMode,
};

pub(crate) fn payload_from_prepared(
    label: String,
    page: u32,
    prepared: &pled_harness_image::Prepared,
) -> PreparedImagePayload {
    PreparedImagePayload::from_raw(
        label,
        page,
        prepared.mime,
        prepared.width,
        prepared.height,
        &prepared.bytes,
    )
}
