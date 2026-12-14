//! PDF extraction pipeline executed inside the worker process:
//!
//! - `markdown`: `pdf-inspector` text/structure/table extraction + per-page markers +
//!   inline `[image pN#K W×H, ...]` placeholders with caption detection and cross-page
//!   deduplication + automatic `hayro` raster fallback for scanned pages + byte cap.
//! - `images`: on-demand extraction of requested embedded images by placeholder id.
//! - `render`: on-demand `hayro` page rasterization within page/pixel caps.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use lopdf::Document;
use pdf_inspector::{
    DetectionConfig, MarkdownOptions, OCR_REASON_NO_TEXT, OCR_REASON_SCANNED, PdfOptions, PdfType,
    PositionOptions, ScanStrategy,
};

use crate::budget::ImageBudget;
use crate::images;
use crate::markdown::{
    rewrite_page_markdown, split_by_page_markers, strip_image_markers, truncate_on_line,
};
use crate::pages::{parse_image_id, resolve_pages};
use crate::protocol::{
    ImagesResult, MarkdownResult, PdfRequest, PdfResponse, RenderResult, WorkerMode,
};
use crate::{PdfError, looks_like_pdf};

#[cfg(test)]
#[path = "extract_tests.rs"]
mod extract_tests;

#[cfg(test)]
#[path = "extract_budget_tests.rs"]
mod extract_budget_tests;

/// Execute a [`PdfRequest`] in the current process (called by the document worker and
/// directly by unit tests for extraction logic).
pub fn process_request_in_process(req: &PdfRequest) -> Result<PdfResponse, PdfError> {
    let bytes = read_bounded_pdf(&req.path, req.limits.max_input_bytes)?;
    match req.mode {
        WorkerMode::Markdown => extract_markdown(&bytes, req).map(PdfResponse::Markdown),
        WorkerMode::Images => extract_images(&bytes, req).map(PdfResponse::Images),
        WorkerMode::Render => render_selected(&bytes, req).map(PdfResponse::Render),
    }
}

fn read_bounded_pdf(path: &Path, max_bytes: u64) -> Result<Vec<u8>, PdfError> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(PdfError::InvalidPdf(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    if meta.len() > max_bytes {
        return Err(PdfError::InputTooLarge {
            size: meta.len(),
            limit: max_bytes,
        });
    }
    let mut file = File::open(path)?;
    let mut bytes = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.by_ref()
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(PdfError::InputTooLarge {
            size: bytes.len() as u64,
            limit: max_bytes,
        });
    }
    if !looks_like_pdf(&bytes) {
        return Err(PdfError::InvalidPdf(
            "file does not start with a %PDF- header".to_string(),
        ));
    }
    Ok(bytes)
}

fn extract_markdown(bytes: &[u8], req: &PdfRequest) -> Result<MarkdownResult, PdfError> {
    let doc = Document::load_mem(bytes)
        .map_err(|e| PdfError::InvalidPdf(format!("failed to parse pdf structure: {e}")))?;
    let lopdf_pages = doc.get_pages();
    let total_pages = u32::try_from(lopdf_pages.len())
        .map_err(|_| PdfError::InvalidPdf("page count overflow".to_string()))?;
    let selection = resolve_pages(
        req.pages.as_deref(),
        total_pages,
        req.limits.default_markdown_pages,
        req.limits.max_markdown_pages,
    )?;

    let doc_images = images::index_document_images(&doc);

    let md_options = MarkdownOptions {
        include_images: true,
        include_page_numbers: true,
        ..MarkdownOptions::default()
    };
    let detection = DetectionConfig {
        strategy: ScanStrategy::Pages(selection.pages.clone()),
        // Treat any page with at least one visible text operator as having a text layer
        // (short slides, cover pages, and figure pages often have only 1-2 Tj ops).
        min_text_ops_per_page: 1,
        ..DetectionConfig::default()
    };
    let opts = PdfOptions::new()
        .detection(detection)
        .markdown(md_options)
        .pages(selection.pages.iter().copied());

    let inspected = pdf_inspector::process_pdf_mem_with_options(bytes, opts)
        .map_err(|e| PdfError::Extract(e.to_string()))?;

    let fallback_md = if inspected.markdown.is_none() && inspected.pdf_type == PdfType::ImageBased {
        // `pdf-inspector` classifies short text pages containing images (< 10 text ops)
        // as `ImageBased` and skips extraction. Extract positioned items directly so
        // slides, title pages, and figure-heavy pages still keep their real text layer.
        let page_set: HashSet<u32> = selection.pages.iter().copied().collect();
        let fallback_opts = MarkdownOptions {
            include_images: true,
            include_page_numbers: true,
            ..MarkdownOptions::default()
        };
        pdf_inspector::extract_text_with_positions_mem_with_options(
            bytes,
            Some(&page_set),
            PositionOptions::default(),
        )
        .ok()
        .map(|items| pdf_inspector::to_markdown_from_items(items, fallback_opts))
        .filter(|md| !strip_image_markers(md).trim().is_empty())
    } else {
        None
    };

    let per_page_raw = match inspected.markdown.as_deref().or(fallback_md.as_deref()) {
        Some(md) => split_by_page_markers(md, &selection.pages),
        None => BTreeMap::new(),
    };

    let ocr_reasons: BTreeMap<u32, Vec<String>> = inspected
        .ocr_reasons_by_page
        .into_iter()
        .map(|entry| (entry.page, entry.reasons))
        .collect();
    let recovered_from_image_based = fallback_md.is_some();
    let whole_doc_scanned = inspected.pdf_type == PdfType::Scanned
        || (inspected.pdf_type == PdfType::ImageBased && !recovered_from_image_based);

    let mut emitted_hashes: HashSet<[u8; 32]> = HashSet::new();
    let mut markdown = String::new();
    let mut shown_pages = Vec::new();
    let mut scanned_pages = Vec::new();
    let mut pages_to_render = Vec::new();
    let mut unrendered_scanned_pages = Vec::new();
    let mut listed_images = 0usize;
    let mut markdown_chars = 0usize;
    let mut truncated_chars = false;
    let mut page_clipped = false;
    let mut next_page = selection.next_page;

    for &page_num in &selection.pages {
        let raw_md = per_page_raw
            .get(&page_num)
            .map(String::as_str)
            .unwrap_or("");
        let has_visual = lopdf_pages
            .get(&page_num)
            .is_some_and(|&page_id| images::page_has_visual_content(&doc, page_id));
        let is_scanned = classify_page_scanned(
            page_num,
            raw_md,
            whole_doc_scanned,
            recovered_from_image_based,
            &ocr_reasons,
            has_visual,
        );

        let mut page_listed = 0usize;
        let mut page_hashes = Vec::new();
        let mut would_render = false;
        let mut would_unrendered = false;

        let body = if is_scanned {
            if req.render_scanned
                && pages_to_render.len() < req.limits.max_auto_render_scanned_pages
            {
                would_render = true;
                format!("[scanned page {page_num}: rendered as image below]")
            } else if req.render_scanned {
                would_unrendered = true;
                format!(
                    "[scanned page {page_num}: not rendered (per-call cap reached); read with mode=\"render\", pages=\"{page_num}\"]"
                )
            } else {
                format!(
                    "[scanned page {page_num}: no extractable text layer; current model lacks vision]"
                )
            }
        } else {
            let page_imgs = doc_images
                .by_page
                .get(&page_num)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let rewritten = rewrite_page_markdown(
                raw_md,
                page_imgs,
                &doc_images,
                &emitted_hashes,
                &mut page_hashes,
                &mut page_listed,
            );
            if rewritten.trim().is_empty() {
                "(blank page)".to_string()
            } else {
                rewritten
            }
        };

        let mut section = String::new();
        if !markdown.is_empty() {
            section.push_str("\n\n");
        }
        section.push_str(&format!("<!-- Page {page_num} -->\n\n{body}"));

        let section_chars = section.chars().count();
        if markdown_chars + section_chars > req.limits.max_markdown_chars {
            truncated_chars = true;
            if shown_pages.is_empty() {
                page_clipped = true;
                let clipped = truncate_on_line(&section, req.limits.max_markdown_chars);
                markdown.push_str(clipped);
                shown_pages.push(page_num);
                listed_images += page_listed;
                for h in page_hashes {
                    emitted_hashes.insert(h);
                }
                if is_scanned {
                    scanned_pages.push(page_num);
                    if would_render {
                        pages_to_render.push(page_num);
                    } else if would_unrendered {
                        unrendered_scanned_pages.push(page_num);
                    }
                }
                next_page = (page_num < total_pages).then_some(page_num + 1);
            } else {
                next_page = Some(page_num);
            }
            break;
        }

        markdown.push_str(&section);
        markdown_chars += section_chars;
        shown_pages.push(page_num);
        listed_images += page_listed;
        for h in page_hashes {
            emitted_hashes.insert(h);
        }
        if is_scanned {
            scanned_pages.push(page_num);
            if would_render {
                pages_to_render.push(page_num);
            } else if would_unrendered {
                unrendered_scanned_pages.push(page_num);
            }
        }
    }

    let mut budget = ImageBudget::new(req.limits.max_image_payload_bytes);
    let rendered_scanned_pages = if pages_to_render.is_empty() {
        Vec::new()
    } else {
        let rendered = crate::render::render_pages(bytes, &pages_to_render, &mut budget)?;
        // Pages the image budget turned away read as any other unrendered scan.
        unrendered_scanned_pages.extend(rendered.omitted);
        rendered.pages
    };

    Ok(MarkdownResult {
        total_pages,
        shown_pages,
        truncated_pages: selection.truncated,
        truncated_chars,
        page_clipped,
        next_page,
        markdown,
        scanned_pages,
        rendered_scanned_pages,
        unrendered_scanned_pages,
        listed_images,
    })
}

fn classify_page_scanned(
    page_num: u32,
    raw_md: &str,
    whole_doc_scanned: bool,
    recovered_from_image_based: bool,
    ocr_reasons: &BTreeMap<u32, Vec<String>>,
    has_visual: bool,
) -> bool {
    if !has_visual {
        return false;
    }
    if whole_doc_scanned {
        return true;
    }
    let has_text = !strip_image_markers(raw_md).trim().is_empty();
    if !has_text {
        return true;
    }
    // When clean text was extracted, only override to scanned if `pdf-inspector` gave an
    // explicit reason that the text layer is unreliable (garbled, invisible OCR layer,
    // vector outlines, or template scan image).
    ocr_reasons.get(&page_num).is_some_and(|reasons| {
        reasons.iter().any(|r| {
            if recovered_from_image_based {
                r != OCR_REASON_SCANNED && r != OCR_REASON_NO_TEXT
            } else {
                r != OCR_REASON_NO_TEXT
            }
        })
    })
}

fn extract_images(bytes: &[u8], req: &PdfRequest) -> Result<ImagesResult, PdfError> {
    if req.images.is_empty() {
        return Err(PdfError::InvalidImageId(
            "mode=\"images\" requires at least one image id in `images` (e.g. [\"p3#2\"])"
                .to_string(),
        ));
    }
    if req.images.len() > req.limits.max_images_per_call {
        return Err(PdfError::TooManyImages {
            requested: req.images.len(),
            limit: req.limits.max_images_per_call,
        });
    }

    let mut requested = Vec::with_capacity(req.images.len());
    let mut seen = HashSet::new();
    for raw_id in &req.images {
        let parsed = parse_image_id(raw_id)?;
        if seen.insert(parsed) {
            requested.push((raw_id.trim().to_string(), parsed));
        }
    }

    let doc = Document::load_mem(bytes)
        .map_err(|e| PdfError::InvalidPdf(format!("failed to parse pdf structure: {e}")))?;
    let total_pages = u32::try_from(doc.get_pages().len())
        .map_err(|_| PdfError::InvalidPdf("page count overflow".to_string()))?;
    let doc_images = images::index_document_images(&doc);

    let mut budget = ImageBudget::new(req.limits.max_image_payload_bytes);
    let mut extracted = Vec::with_capacity(requested.len());
    let mut omitted = Vec::new();
    for (raw_id, (page, index)) in requested {
        if !omitted.is_empty() {
            // The budget ended: skip the decoding, report the rest.
            omitted.push(raw_id);
            continue;
        }
        let occ = doc_images.find(page, index).ok_or_else(|| {
            let available = doc_images.available_ids(12);
            let hint = if available.is_empty() {
                " (document has no extractable embedded images)".to_string()
            } else {
                format!("; available ids include: {}", available.join(", "))
            };
            PdfError::ImageNotFound {
                id: raw_id.clone(),
                hint,
            }
        })?;
        let prepared = images::extract_and_prepare(&doc, bytes, occ)?;
        if budget.admit(&prepared) {
            extracted.push(prepared);
        } else {
            omitted.push(raw_id);
        }
    }

    Ok(ImagesResult {
        total_pages,
        images: extracted,
        omitted,
    })
}

fn render_selected(bytes: &[u8], req: &PdfRequest) -> Result<RenderResult, PdfError> {
    let pdf = crate::render::open_hayro_pdf(bytes)?;
    let total_pages = u32::try_from(pdf.pages().len())
        .map_err(|_| PdfError::InvalidPdf("page count overflow".to_string()))?;
    let selection = resolve_pages(
        req.pages.as_deref(),
        total_pages,
        req.limits.max_render_pages,
        req.limits.max_render_pages,
    )?;
    let mut budget = ImageBudget::new(req.limits.max_image_payload_bytes);
    let rendered = crate::render::render_pages_from_pdf(&pdf, &selection.pages, &mut budget)?;
    Ok(RenderResult {
        total_pages,
        pages: rendered.pages,
        truncated_pages: selection.truncated,
        next_page: selection.next_page,
        omitted_pages: rendered.omitted,
    })
}
