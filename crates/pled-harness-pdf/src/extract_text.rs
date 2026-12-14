//! Per-page text recovery for pages whose text `pdf-inspector`'s whole-document markdown
//! does not carry. `pdf-inspector` classifies a document as a whole and returns no markdown
//! at all for `Scanned` / `ImageBased` ones, which would throw away the real text of
//! slides, cover pages, and OCR'd scans; these helpers read it back page by page.

use std::collections::{BTreeMap, HashSet};

use pdf_inspector::{MarkdownOptions, PositionOptions};

use crate::markdown::{split_by_page_markers, strip_image_markers};

/// Region covering any page; `extract_text_in_regions_mem` clips to the page anyway.
const WHOLE_PAGE: [f32; 4] = [-100_000.0, -100_000.0, 100_000.0, 100_000.0];

/// Whether `md` carries text beyond `![Image: …]` markers.
pub(super) fn has_text(md: &str) -> bool {
    !strip_image_markers(md).trim().is_empty()
}

/// Visible text of `pages` as per-page markdown (with image markers), keeping only the
/// pages that actually have text.
pub(super) fn visible_text_by_page(bytes: &[u8], pages: &[u32]) -> BTreeMap<u32, String> {
    let page_set: HashSet<u32> = pages.iter().copied().collect();
    let options = MarkdownOptions {
        include_images: true,
        include_page_numbers: true,
        ..MarkdownOptions::default()
    };
    // Best effort: a page whose text cannot be read is treated as having none and falls
    // through to the raster path.
    let Ok(items) = pdf_inspector::extract_text_with_positions_mem_with_options(
        bytes,
        Some(&page_set),
        PositionOptions::default(),
    ) else {
        return BTreeMap::new();
    };
    let md = pdf_inspector::to_markdown_from_items(items, options);
    let mut by_page = split_by_page_markers(&md, pages);
    by_page.retain(|_, body| has_text(body));
    by_page
}

/// Invisible OCR layers (text render mode 3 behind a page image) of `pages`, as plain
/// text. `pdf-inspector` adopts such a layer only when it is substantial and not garbage,
/// so a page missing from the result has no usable text layer.
pub(super) fn ocr_layer_by_page(bytes: &[u8], pages: &[u32]) -> BTreeMap<u32, String> {
    let regions: Vec<(u32, Vec<[f32; 4]>)> = pages
        .iter()
        .filter_map(|&page| Some((page.checked_sub(1)?, vec![WHOLE_PAGE])))
        .collect();
    if regions.is_empty() {
        return BTreeMap::new();
    }
    // Best effort, as above.
    let Ok(results) = pdf_inspector::extract_text_in_regions_mem_with_options(
        bytes,
        &regions,
        PositionOptions::default(),
    ) else {
        return BTreeMap::new();
    };
    results
        .into_iter()
        .filter_map(|result| {
            let region = result.regions.into_iter().next()?;
            (!region.needs_ocr && !region.text.trim().is_empty())
                .then(|| (result.page + 1, region.text.trim().to_string()))
        })
        .collect()
}
