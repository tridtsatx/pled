//! `read` on a PDF file: runs extraction/rendering in the isolated `pled doc-worker`
//! child process and attaches any rendered or extracted images through the existing
//! content-addressed image store (`pled-harness-image`).

use std::fmt::Write as _;
use std::path::PathBuf;

use pled_harness_doc_types::pdf::format_page_list;
use pled_harness_doc_types::pdf::limits::{MAX_MARKDOWN_CHARS, PdfLimits};
use pled_harness_doc_types::pdf::{
    ImagesResult, MarkdownResult, PdfRequest, PdfResponse, PreparedImagePayload, RenderResult,
    WorkerMode,
};
use pled_harness_docworker::{DocError, WorkerLimits, run_pdf};
use pled_harness_types::ImageRef;

use crate::registry::MAX_TOOL_OUTPUT_BYTES;
use crate::{ToolCtx, ToolError, ToolOutput};

#[cfg(test)]
#[path = "read_pdf_tests.rs"]
mod read_pdf_tests;

/// What the header line and the footers around the markdown may take of the output cap:
/// the cap the model sees is on the whole result, not on the markdown alone.
const RESULT_FRAME_CHARS: usize = 700;
/// A markdown budget never shrinks below this, however small the cap.
const MIN_MARKDOWN_CHARS: usize = 512;

/// The markdown size that keeps the finished result inside the output cap. The turn loop
/// cuts a result over the cap to its head and tail, which would drop middle pages while the
/// footer still said "continue with pages=21-40"; sizing the markdown here makes the page
/// the footer names the page the model actually got.
pub(super) fn markdown_budget(output_cap_chars: usize, shown_path: &str) -> usize {
    let cap = output_cap_chars.min(MAX_TOOL_OUTPUT_BYTES);
    cap.saturating_sub(RESULT_FRAME_CHARS + shown_path.chars().count())
        .clamp(MIN_MARKDOWN_CHARS, MAX_MARKDOWN_CHARS)
}

pub(super) async fn pdf_output(
    full_path: PathBuf,
    shown_path: &str,
    mode: WorkerMode,
    pages: Option<String>,
    images: Vec<String>,
    ctx: &ToolCtx,
) -> Result<ToolOutput, ToolError> {
    let vision = ctx.host.supports_vision().await;
    if !vision && matches!(mode, WorkerMode::Images | WorkerMode::Render) {
        let mode_name = match mode {
            WorkerMode::Images => "images",
            WorkerMode::Render => "render",
            WorkerMode::Markdown => "markdown",
        };
        return Err(ToolError::failed(format!(
            "cannot read PDF {shown_path} with mode=\"{mode_name}\": the current model does not \
             accept images. Use mode=\"markdown\" for extracted text, or switch to a \
             vision-capable model."
        )));
    }

    let req = PdfRequest {
        path: full_path,
        mode,
        pages,
        images,
        render_scanned: vision,
        limits: PdfLimits {
            max_markdown_chars: markdown_budget(ctx.output_cap_chars, shown_path),
            ..PdfLimits::default()
        },
    };

    // One blocking task for the whole read: waiting for the worker, decoding its base64
    // images and writing them to the store are all blocking work.
    let shown = shown_path.to_string();
    tokio::task::spawn_blocking(move || read_blocking(req, &shown, vision))
        .await
        .map_err(|e| ToolError::failed(format!("pdf task failed: {e}")))?
}

fn read_blocking(req: PdfRequest, shown_path: &str, vision: bool) -> Result<ToolOutput, ToolError> {
    let response =
        run_pdf(req, WorkerLimits::default()).map_err(|err| map_doc_error(err, shown_path))?;
    match response {
        PdfResponse::Markdown(res) => format_markdown_output(res, shown_path, vision),
        PdfResponse::Images(res) => format_images_output(res, shown_path),
        PdfResponse::Render(res) => format_render_output(res, shown_path),
    }
}

fn map_doc_error(err: DocError, shown_path: &str) -> ToolError {
    if err.is_invalid_input() {
        ToolError::invalid(err.to_string())
    } else {
        ToolError::failed(format!("cannot read pdf {shown_path}: {err}"))
    }
}

fn store_payloads(
    payloads: &[PreparedImagePayload],
    shown_path: &str,
) -> Result<Vec<ImageRef>, ToolError> {
    let mut out = Vec::with_capacity(payloads.len());
    for payload in payloads {
        let bytes = payload
            .decode_bytes()
            .map_err(|e| ToolError::failed(format!("cannot decode pdf image {shown_path}: {e}")))?;
        let hash = pled_harness_image::store::put(&bytes, &payload.mime)
            .map_err(|e| ToolError::failed(format!("cannot store pdf image {shown_path}: {e}")))?;
        out.push(ImageRef {
            hash,
            mime: payload.mime.clone(),
            width: Some(payload.width),
            height: Some(payload.height),
            name: Some(format!("{shown_path} ({})", payload.label)),
        });
    }
    Ok(out)
}

fn format_markdown_output(
    res: MarkdownResult,
    shown_path: &str,
    vision: bool,
) -> Result<ToolOutput, ToolError> {
    // When every selected page is a scan (no text layer) and the model lacks vision,
    // return an actionable error instead of empty/unusable placeholders.
    if !vision && !res.scanned_pages.is_empty() && res.scanned_pages.len() == res.shown_pages.len()
    {
        let pages_str = format_page_list(&res.scanned_pages);
        return Err(ToolError::failed(format!(
            "PDF {shown_path} (pages {pages_str} of {}) has no extractable text layer \
             (scanned/image-only) and the current model does not accept images. Switch to a \
             vision-capable model to render scanned pages, or OCR the PDF first.",
            res.total_pages
        )));
    }

    let images = store_payloads(&res.rendered_scanned_pages, shown_path)?;
    let shown_str = format_page_list(&res.shown_pages);
    let mut text = format!(
        "PDF {shown_path} (pages {shown_str} of {})\n\n{}",
        res.total_pages, res.markdown
    );

    if res.listed_images > 0 {
        let noun = if res.listed_images == 1 {
            "embedded image"
        } else {
            "embedded images"
        };
        let _ = write!(
            text,
            "\n\n— {} {noun} referenced above; read with mode=\"images\" and images=[\"pN#K\"] to inspect",
            res.listed_images
        );
    }
    if !res.rendered_scanned_pages.is_empty() {
        let rendered_list: Vec<u32> = res.rendered_scanned_pages.iter().map(|p| p.page).collect();
        let _ = write!(
            text,
            "\n— scanned page(s) {} rendered as attached image(s) below",
            format_page_list(&rendered_list)
        );
    }
    if !res.unrendered_scanned_pages.is_empty() {
        let list = format_page_list(&res.unrendered_scanned_pages);
        let _ = write!(
            text,
            "\n— scanned page(s) {list} omitted by the auto-render caps; read with mode=\"render\", pages=\"{list}\""
        );
    }
    if !vision && !res.scanned_pages.is_empty() {
        let list = format_page_list(&res.scanned_pages);
        let _ = write!(
            text,
            "\n— scanned page(s) {list} have no text layer and were not rendered (current model lacks vision); switch to a vision model or OCR them"
        );
    }
    if (res.truncated_pages || res.truncated_chars)
        && let Some(next) = res.next_page
    {
        let end = next
            .saturating_add(pled_harness_doc_types::pdf::limits::DEFAULT_MARKDOWN_PAGES as u32 - 1)
            .min(res.total_pages);
        let range = if next == end {
            next.to_string()
        } else {
            format!("{next}-{end}")
        };
        let reason = if res.page_clipped {
            "the first page alone was over the output cap and was cut; the rest of it is not available here"
        } else if res.truncated_chars {
            "output cap reached"
        } else {
            "page cap reached"
        };
        let _ = write!(text, "\n— {reason}; continue with pages=\"{range}\"");
    }

    let preview = format!("pdf pages {shown_str}/{}", res.total_pages);
    Ok(ToolOutput::text(text)
        .with_title(format!("Read {shown_path}"))
        .with_preview(preview)
        .with_images(images))
}

fn format_images_output(res: ImagesResult, shown_path: &str) -> Result<ToolOutput, ToolError> {
    let images = store_payloads(&res.images, shown_path)?;
    let mut text = format!(
        "PDF {shown_path} ({} pages): extracted {} embedded image(s), attached below:",
        res.total_pages,
        res.images.len()
    );
    for img in &res.images {
        let _ = write!(
            text,
            "\n- {} (page {}, {}×{}, {})",
            img.label, img.page, img.width, img.height, img.mime
        );
    }
    if !res.omitted.is_empty() {
        let _ = write!(
            text,
            "\n— {} omitted by the response size budget ({}); request them in a separate call",
            res.omitted.len(),
            res.omitted.join(", ")
        );
    }
    let preview = format!("pdf {} image(s)", res.images.len());
    Ok(ToolOutput::text(text)
        .with_title(format!("Read {shown_path}"))
        .with_preview(preview)
        .with_images(images))
}

fn format_render_output(res: RenderResult, shown_path: &str) -> Result<ToolOutput, ToolError> {
    let images = store_payloads(&res.pages, shown_path)?;
    let rendered_nums: Vec<u32> = res.pages.iter().map(|p| p.page).collect();
    let list = format_page_list(&rendered_nums);
    let mut text = format!(
        "PDF {shown_path}: rendered pages {list} of {}, attached below:",
        res.total_pages
    );
    for page in &res.pages {
        let _ = write!(
            text,
            "\n- page {} ({}×{}, {})",
            page.page, page.width, page.height, page.mime
        );
    }
    if !res.omitted_pages.is_empty() {
        let omitted = format_page_list(&res.omitted_pages);
        let _ = write!(
            text,
            "\n— page(s) {omitted} not rendered: the response size budget ran out; read them with mode=\"render\", pages=\"{omitted}\""
        );
    }
    if res.truncated_pages
        && let Some(next) = res.next_page
    {
        let end = next
            .saturating_add(pled_harness_doc_types::pdf::limits::MAX_RENDER_PAGES as u32 - 1)
            .min(res.total_pages);
        let range = if next == end {
            next.to_string()
        } else {
            format!("{next}-{end}")
        };
        let _ = write!(
            text,
            "\n— render page cap reached; continue with mode=\"render\", pages=\"{range}\""
        );
    }
    let preview = format!("pdf render {list}/{}", res.total_pages);
    Ok(ToolOutput::text(text)
        .with_title(format!("Read {shown_path}"))
        .with_preview(preview)
        .with_images(images))
}
