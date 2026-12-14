//! `read` on a PDF file: runs extraction/rendering in the isolated `pled pdf-worker`
//! child process and attaches any rendered or extracted images through the existing
//! content-addressed image store (`pled-harness-image`).

use std::fmt::Write as _;
use std::path::PathBuf;

use pled_harness_pdf::limits::WorkerLimits;
use pled_harness_pdf::pages::format_page_list;
use pled_harness_pdf::{PdfError, PreparedImagePayload, WorkerMode, WorkerRequest, WorkerResponse};
use pled_harness_types::ImageRef;

use crate::{ToolCtx, ToolError, ToolOutput};

#[cfg(test)]
#[path = "read_pdf_tests.rs"]
mod read_pdf_tests;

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

    let req = WorkerRequest {
        path: full_path,
        mode,
        pages,
        images,
        render_scanned: vision,
        limits: WorkerLimits::default(),
        fault: None,
    };

    let response = tokio::task::spawn_blocking(move || pled_harness_pdf::worker::run_worker(&req))
        .await
        .map_err(|e| ToolError::failed(format!("pdf task failed: {e}")))?
        .map_err(|err| map_pdf_error(err, shown_path))?;

    match response {
        WorkerResponse::Markdown(res) => format_markdown_output(res, shown_path, vision),
        WorkerResponse::Images(res) => format_images_output(res, shown_path),
        WorkerResponse::Render(res) => format_render_output(res, shown_path),
        WorkerResponse::Error { error } => Err(ToolError::failed(format!(
            "cannot read pdf {shown_path}: {error:?}"
        ))),
    }
}

fn map_pdf_error(err: PdfError, shown_path: &str) -> ToolError {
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
    res: pled_harness_pdf::MarkdownResult,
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
            "\n— scanned page(s) {list} omitted by auto-render cap; read with mode=\"render\", pages=\"{list}\""
        );
    }
    if !vision && !res.scanned_pages.is_empty() {
        let list = format_page_list(&res.scanned_pages);
        let _ = write!(
            text,
            "\n— scanned page(s) {list} have no text layer and were not rendered (current model lacks vision); switch to a vision model or OCR them"
        );
    }
    if (res.truncated_pages || res.truncated_bytes)
        && let Some(next) = res.next_page
    {
        let end = next
            .saturating_add(pled_harness_pdf::limits::DEFAULT_MARKDOWN_PAGES as u32 - 1)
            .min(res.total_pages);
        let range = if next == end {
            next.to_string()
        } else {
            format!("{next}-{end}")
        };
        let reason = if res.truncated_bytes {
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

fn format_images_output(
    res: pled_harness_pdf::ImagesResult,
    shown_path: &str,
) -> Result<ToolOutput, ToolError> {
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
    let preview = format!("pdf {} image(s)", res.images.len());
    Ok(ToolOutput::text(text)
        .with_title(format!("Read {shown_path}"))
        .with_preview(preview)
        .with_images(images))
}

fn format_render_output(
    res: pled_harness_pdf::RenderResult,
    shown_path: &str,
) -> Result<ToolOutput, ToolError> {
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
    if res.truncated_pages
        && let Some(next) = res.next_page
    {
        let end = next
            .saturating_add(pled_harness_pdf::limits::MAX_RENDER_PAGES as u32 - 1)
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
