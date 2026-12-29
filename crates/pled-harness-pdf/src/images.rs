//! Embedded Image XObject indexing and cross-page content hashing via `lopdf`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::PdfError;
use crate::limits::MAX_EMBEDDED_IMAGE_PIXELS;
use crate::protocol::PreparedImagePayload;

#[path = "images_decode.rs"]
mod decode;
#[path = "images_scan.rs"]
mod scan;
#[path = "images_visual.rs"]
mod visual;

pub use visual::page_has_visual_content;

#[cfg(test)]
#[path = "images_tests.rs"]
mod images_tests;

/// One drawn occurrence of an embedded raster image on a PDF page.
#[derive(Clone, Debug)]
pub struct ImageOccurrence {
    /// Stable placeholder id, e.g. `"p3#2"`.
    pub id: String,
    /// 1-based page number.
    pub page: u32,
    /// 1-based index on `page` in content-stream draw order.
    pub index_on_page: u32,
    /// Resource name passed to the PDF `Do` operator (e.g. `"Im0"`).
    pub xobj_name: String,
    pub object_id: ObjectId,
    pub width: u32,
    pub height: u32,
    /// Content hash of the Image XObject stream + dimensions/colorspace/filter.
    pub content_hash: [u8; 32],
    /// Axis-aligned bounding box `[x0, y0, x1, y1]` in page user space (y-up, PDF points).
    pub bbox: Option<[f32; 4]>,
}

/// All embedded images indexed across a PDF document.
#[derive(Debug, Default)]
pub struct DocumentImages {
    pub by_page: BTreeMap<u32, Vec<ImageOccurrence>>,
    /// Distinct pages on which each image content hash appears across the document.
    pub pages_per_hash: HashMap<[u8; 32], usize>,
}

impl DocumentImages {
    pub fn find(&self, page: u32, index: u32) -> Option<&ImageOccurrence> {
        self.by_page
            .get(&page)?
            .iter()
            .find(|occ| occ.index_on_page == index)
    }

    pub fn repeat_count(&self, hash: &[u8; 32]) -> usize {
        self.pages_per_hash.get(hash).copied().unwrap_or(1)
    }

    /// Up to `max` ids of the images indexed on `page`.
    pub fn page_ids(&self, page: u32, max: usize) -> Vec<String> {
        self.by_page
            .get(&page)
            .map(|imgs| imgs.iter().take(max).map(|occ| occ.id.clone()).collect())
            .unwrap_or_default()
    }
}

/// Catalog the embedded raster Image XObjects of the `selected` pages in draw order and
/// count cross-page repeats by content hash.
///
/// Only the selected pages are read, so a request for page 1 never pays for (or times out
/// on) an expensive page 900. Placeholder ids (`p3#2`) come from the page's own content
/// alone and are therefore identical whichever pages are selected. Repeat counts are
/// defined over the selected pages: an image drawn on every page of the document but
/// selected on two of them reports `repeats on 2 pages`.
///
/// Fails once the scan visits more than `MAX_SCAN_OPERATIONS` (2M) content operations.
pub fn index_document_images(
    doc: &Document,
    pages: &BTreeMap<u32, ObjectId>,
    selected: &[u32],
) -> Result<DocumentImages, PdfError> {
    index_with_budget(doc, pages, selected, scan::MAX_SCAN_OPERATIONS)
}

fn index_with_budget(
    doc: &Document,
    pages: &BTreeMap<u32, ObjectId>,
    selected: &[u32],
    max_operations: usize,
) -> Result<DocumentImages, PdfError> {
    let mut result = DocumentImages::default();
    let mut scanner = scan::Scanner::new(doc, max_operations);

    for page_num in selected.iter().copied().collect::<BTreeSet<u32>>() {
        let Some(&page_id) = pages.get(&page_num) else {
            continue;
        };
        let page_images = scanner.scan_page(page_num, page_id)?;
        if page_images.is_empty() {
            continue;
        }
        let mut seen_on_page = HashSet::new();
        for img in &page_images {
            if seen_on_page.insert(img.content_hash) {
                *result.pages_per_hash.entry(img.content_hash).or_insert(0) += 1;
            }
        }
        result.by_page.insert(page_num, page_images);
    }

    Ok(result)
}

/// Decode and prepare one embedded image through `pled-harness-image` (resized to
/// `<= 1568px` long side and capped to `MAX_PREPARED_BYTES`). Falls back to rendering
/// and cropping the page with `hayro` for filters `lopdf` does not decode directly
/// (JPXDecode, JBIG2Decode, CCITTFaxDecode) or exotic color spaces.
pub fn extract_and_prepare(
    doc: &Document,
    pdf_bytes: &[u8],
    occ: &ImageOccurrence,
) -> Result<PreparedImagePayload, PdfError> {
    if u64::from(occ.width) * u64::from(occ.height) > MAX_EMBEDDED_IMAGE_PIXELS {
        return Err(PdfError::Extract(format!(
            "embedded image {} ({}x{}) exceeds pixel limit",
            occ.id, occ.width, occ.height
        )));
    }
    let direct = match doc.get_object(occ.object_id) {
        Ok(Object::Stream(stream)) => decode::decode_xobject_to_image_bytes(doc, stream, occ),
        _ => Err(PdfError::Extract(format!(
            "image object {:?} missing for {}",
            occ.object_id, occ.id
        ))),
    };

    let raw_image_bytes = match direct {
        Ok(bytes) => bytes,
        Err(direct_err) => {
            if let Some(bbox) = occ.bbox {
                crate::render::render_page_crop_png(pdf_bytes, occ.page, bbox)
                    .map_err(|_| direct_err)?
            } else {
                return Err(direct_err);
            }
        }
    };

    let prepared = pled_harness_image::prepare(&raw_image_bytes)
        .map_err(|e| PdfError::Extract(format!("cannot prepare image {}: {e}", occ.id)))?;
    Ok(crate::protocol::payload_from_prepared(
        occ.id.clone(),
        occ.page,
        &prepared,
    ))
}

pub(super) fn image_dimensions(dict: &Dictionary) -> Option<(u32, u32)> {
    let w = dict.get(b"Width").ok()?.as_i64().ok()?;
    let h = dict.get(b"Height").ok()?.as_i64().ok()?;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?))
}
