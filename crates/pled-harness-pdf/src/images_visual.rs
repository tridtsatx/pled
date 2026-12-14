//! Whether a page draws anything a reader would see, as opposed to being blank.
//!
//! A full-page background fill (`0.95 g 0 0 612 792 re f`) is not content: it must neither
//! make an empty page look scanned nor claim an auto-render slot.

use lopdf::content::Content;
use lopdf::{Document, Object, ObjectId};

use super::scan::{IDENTITY, concat_matrix, matrix_from_operands, obj_f64};

/// US Letter, used when a page has no readable `MediaBox`.
const DEFAULT_PAGE_BOX: [f64; 4] = [0.0, 0.0, 612.0, 792.0];
/// A filled rectangle covering at least this share of both page sides is a background.
const BACKGROUND_COVERAGE: f64 = 0.95;
const MAX_PARENT_HOPS: usize = 32;

/// Whether `page_id` has any visible drawing content (images, text, strokes, fills that
/// are not a full-page background). Used to tell blank pages from scanned/vector pages.
pub fn page_has_visual_content(doc: &Document, page_id: ObjectId) -> bool {
    let bytes = doc.get_page_content(page_id);
    if bytes.is_empty() {
        return false;
    }
    let Ok(content) = Content::decode(&bytes) else {
        return !bytes.trim_ascii().is_empty();
    };

    let page_box = media_box(doc, page_id);
    let mut ctm = IDENTITY;
    let mut stack: Vec<[f64; 6]> = Vec::new();
    // The path under construction: rectangles only, or `other` once anything else joins.
    let mut rects: Vec<[f64; 4]> = Vec::new();
    let mut other_segments = false;

    for op in &content.operations {
        match op.operator.as_str() {
            "q" => stack.push(ctm),
            "Q" => {
                if let Some(prev) = stack.pop() {
                    ctm = prev;
                }
            }
            "cm" if op.operands.len() >= 6 => {
                ctm = concat_matrix(matrix_from_operands(&op.operands), ctm);
            }
            "re" if op.operands.len() >= 4 => {
                let v = matrix_from_operands(&op.operands);
                rects.push(transformed_rect(ctm, v[0], v[1], v[2], v[3]));
            }
            "m" | "l" | "c" | "v" | "y" => other_segments = true,
            // End of the path without painting (clipping): nothing was drawn.
            "n" => {
                rects.clear();
                other_segments = false;
            }
            "f" | "F" | "f*" => {
                let background =
                    !other_segments && rects.iter().all(|rect| covers_page(rect, &page_box));
                if !background {
                    return true;
                }
                rects.clear();
            }
            "S" | "s" | "B" | "B*" | "b" | "b*" | "sh" | "Do" | "BI" | "Tj" | "TJ" | "'" | "\"" => {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn covers_page(rect: &[f64; 4], page: &[f64; 4]) -> bool {
    let (pw, ph) = (page[2] - page[0], page[3] - page[1]);
    (rect[2] - rect[0]) >= pw * BACKGROUND_COVERAGE
        && (rect[3] - rect[1]) >= ph * BACKGROUND_COVERAGE
}

/// Bounding box `[x0, y0, x1, y1]` of the rectangle `x y w h` under `ctm`.
fn transformed_rect(ctm: [f64; 6], x: f64, y: f64, w: f64, h: f64) -> [f64; 4] {
    let corners = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let mut bbox = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (cx, cy) in corners {
        let tx = ctm[0] * cx + ctm[2] * cy + ctm[4];
        let ty = ctm[1] * cx + ctm[3] * cy + ctm[5];
        bbox = [
            bbox[0].min(tx),
            bbox[1].min(ty),
            bbox[2].max(tx),
            bbox[3].max(ty),
        ];
    }
    bbox
}

/// The page's `MediaBox`, following `Parent` links for the inherited case.
fn media_box(doc: &Document, page_id: ObjectId) -> [f64; 4] {
    inherited_box(doc, page_id).unwrap_or(DEFAULT_PAGE_BOX)
}

fn inherited_box(doc: &Document, page_id: ObjectId) -> Option<[f64; 4]> {
    let mut id = page_id;
    for _ in 0..MAX_PARENT_HOPS {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(obj) = dict.get(b"MediaBox") {
            return parse_box(doc, obj);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn parse_box(doc: &Document, obj: &Object) -> Option<[f64; 4]> {
    let (_, obj) = doc.dereference(obj).ok()?;
    let arr = obj.as_array().ok()?;
    if arr.len() < 4 {
        return None;
    }
    let mut vals = [0.0; 4];
    for (slot, item) in vals.iter_mut().zip(arr) {
        let (_, item) = doc.dereference(item).ok()?;
        *slot = obj_f64(item)?;
    }
    let normalized = [
        vals[0].min(vals[2]),
        vals[1].min(vals[3]),
        vals[0].max(vals[2]),
        vals[1].max(vals[3]),
    ];
    (normalized[2] > normalized[0] && normalized[3] > normalized[1]).then_some(normalized)
}
