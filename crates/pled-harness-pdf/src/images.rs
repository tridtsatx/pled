//! Embedded Image XObject indexing and cross-page content hashing via `lopdf`.

use std::collections::{BTreeMap, HashMap, HashSet};

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use sha2::{Digest, Sha256};

use crate::PdfError;
use crate::limits::MAX_EMBEDDED_IMAGE_PIXELS;
use crate::protocol::PreparedImagePayload;

#[path = "images_decode.rs"]
mod decode;

#[cfg(test)]
#[path = "images_tests.rs"]
mod images_tests;

const MAX_FORM_DEPTH: usize = 8;
const MAX_IMAGES_PER_PAGE: usize = 256;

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

    pub fn available_ids(&self, max: usize) -> Vec<String> {
        self.by_page
            .values()
            .flatten()
            .take(max)
            .map(|occ| occ.id.clone())
            .collect()
    }
}

/// Walk every page's content stream to catalog embedded raster Image XObjects in draw
/// order and count cross-page repeats by content hash.
pub fn index_document_images(doc: &Document) -> DocumentImages {
    let mut result = DocumentImages::default();
    let mut hash_cache: HashMap<ObjectId, [u8; 32]> = HashMap::new();
    let pages = doc.get_pages();

    for (&page_num, &page_id) in &pages {
        let content_bytes = doc.get_page_content(page_id);
        if content_bytes.is_empty() {
            continue;
        }
        let Ok(content) = Content::decode(&content_bytes) else {
            continue;
        };
        let resources = resolve_page_resources(doc, page_id);
        let mut page_images = Vec::new();
        let mut active_forms = HashSet::new();
        walk_ops(
            doc,
            page_num,
            &content.operations,
            resources.as_ref(),
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            0,
            &mut active_forms,
            &mut hash_cache,
            &mut page_images,
        );
        if !page_images.is_empty() {
            let mut seen_on_page = HashSet::new();
            for img in &page_images {
                if seen_on_page.insert(img.content_hash) {
                    *result.pages_per_hash.entry(img.content_hash).or_insert(0) += 1;
                }
            }
            result.by_page.insert(page_num, page_images);
        }
    }

    result
}

/// Whether `page_id` has any drawing content (images or non-empty content stream ops).
/// Used to distinguish genuinely blank pages from scanned/vector pages.
pub fn page_has_visual_content(doc: &Document, page_id: ObjectId) -> bool {
    let bytes = doc.get_page_content(page_id);
    if bytes.is_empty() {
        return false;
    }
    let Ok(content) = Content::decode(&bytes) else {
        return !bytes.trim_ascii().is_empty();
    };
    content.operations.iter().any(|op| {
        matches!(
            op.operator.as_str(),
            "Do" | "BI"
                | "S"
                | "s"
                | "f"
                | "F"
                | "f*"
                | "B"
                | "B*"
                | "b"
                | "b*"
                | "sh"
                | "Tj"
                | "TJ"
        )
    })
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
    Ok(PreparedImagePayload::from_prepared(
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

fn resolve_page_resources(doc: &Document, page_id: ObjectId) -> Option<Dictionary> {
    let (direct, ref_ids) = doc.get_page_resources(page_id).ok()?;
    if let Some(dict) = direct {
        return Some(dict.clone());
    }
    for id in ref_ids {
        if let Ok(Object::Dictionary(dict)) = doc.get_object(id) {
            return Some(dict.clone());
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn walk_ops(
    doc: &Document,
    page_num: u32,
    ops: &[lopdf::content::Operation],
    resources: Option<&Dictionary>,
    initial_ctm: [f64; 6],
    depth: usize,
    active_forms: &mut HashSet<ObjectId>,
    hash_cache: &mut HashMap<ObjectId, [u8; 32]>,
    out: &mut Vec<ImageOccurrence>,
) {
    let mut ctm = initial_ctm;
    let mut stack: Vec<[f64; 6]> = Vec::new();

    for op in ops {
        if out.len() >= MAX_IMAGES_PER_PAGE {
            break;
        }
        match op.operator.as_str() {
            "q" => stack.push(ctm),
            "Q" => {
                if let Some(prev) = stack.pop() {
                    ctm = prev;
                }
            }
            "cm" if op.operands.len() >= 6 => {
                let m = [
                    obj_f64(&op.operands[0]).unwrap_or(1.0),
                    obj_f64(&op.operands[1]).unwrap_or(0.0),
                    obj_f64(&op.operands[2]).unwrap_or(0.0),
                    obj_f64(&op.operands[3]).unwrap_or(1.0),
                    obj_f64(&op.operands[4]).unwrap_or(0.0),
                    obj_f64(&op.operands[5]).unwrap_or(0.0),
                ];
                ctm = concat_matrix(m, ctm);
            }
            "Do" => {
                let Some(Object::Name(name_bytes)) = op.operands.first() else {
                    continue;
                };
                let xobj_name = String::from_utf8_lossy(name_bytes).into_owned();
                let Some(res) = resources else {
                    continue;
                };
                let Some((obj_id, stream)) = resolve_xobject(doc, res, name_bytes) else {
                    continue;
                };
                let subtype = stream
                    .dict
                    .get(b"Subtype")
                    .ok()
                    .and_then(|o| o.as_name().ok());
                match subtype {
                    Some(b"Image") => {
                        if is_image_mask(&stream.dict) {
                            continue;
                        }
                        let Some((width, height)) = image_dimensions(&stream.dict) else {
                            continue;
                        };
                        let content_hash = *hash_cache
                            .entry(obj_id)
                            .or_insert_with(|| hash_image_stream(doc, stream, width, height));
                        let index_on_page = (out.len() + 1) as u32;
                        out.push(ImageOccurrence {
                            id: format!("p{page_num}#{index_on_page}"),
                            page: page_num,
                            index_on_page,
                            xobj_name,
                            object_id: obj_id,
                            width,
                            height,
                            content_hash,
                            bbox: unit_square_bbox(ctm),
                        });
                    }
                    Some(b"Form") if depth < MAX_FORM_DEPTH && active_forms.insert(obj_id) => {
                        let form_matrix = form_matrix(&stream.dict);
                        let form_ctm = concat_matrix(form_matrix, ctm);
                        let form_res = stream
                            .dict
                            .get(b"Resources")
                            .ok()
                            .and_then(|o| deref_dict(doc, o).cloned());
                        let effective_res = form_res.as_ref().or(resources);
                        let decoded = stream
                            .decompressed_content()
                            .unwrap_or_else(|_| stream.content.clone());
                        if let Ok(form_content) = Content::decode(&decoded) {
                            walk_ops(
                                doc,
                                page_num,
                                &form_content.operations,
                                effective_res,
                                form_ctm,
                                depth + 1,
                                active_forms,
                                hash_cache,
                                out,
                            );
                        }
                        active_forms.remove(&obj_id);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn resolve_xobject<'a>(
    doc: &'a Document,
    resources: &'a Dictionary,
    name: &[u8],
) -> Option<(ObjectId, &'a Stream)> {
    let xobjs = resources.get(b"XObject").ok()?;
    let xobj_dict = deref_dict(doc, xobjs)?;
    let entry = xobj_dict.get(name).ok()?;
    let obj_id = entry.as_reference().ok()?;
    let Object::Stream(stream) = doc.get_object(obj_id).ok()? else {
        return None;
    };
    Some((obj_id, stream))
}

fn deref_dict<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Reference(id) => match doc.get_object(*id).ok()? {
            Object::Dictionary(d) => Some(d),
            _ => None,
        },
        _ => None,
    }
}

fn is_image_mask(dict: &Dictionary) -> bool {
    dict.get(b"ImageMask")
        .ok()
        .and_then(|o| o.as_bool().ok())
        .unwrap_or(false)
}

fn hash_image_stream(doc: &Document, stream: &Stream, width: u32, height: u32) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(width.to_le_bytes());
    hasher.update(height.to_le_bytes());
    let bpc = stream
        .dict
        .get(b"BitsPerComponent")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(8);
    hasher.update(bpc.to_le_bytes());
    if let Ok(cs) = stream.dict.get(b"ColorSpace") {
        hasher.update(format!("{cs:?}").as_bytes());
    }
    if let Ok(filter) = stream.dict.get(b"Filter") {
        hasher.update(format!("{filter:?}").as_bytes());
    }
    if let Ok(Object::Reference(smask_id)) = stream.dict.get(b"SMask")
        && let Ok(Object::Stream(smask)) = doc.get_object(*smask_id)
    {
        hasher.update(b"SMASK");
        hasher.update(&smask.content);
    }
    hasher.update(&stream.content);
    hasher.finalize().into()
}

fn obj_f64(obj: &Object) -> Option<f64> {
    match obj {
        Object::Real(v) => Some(f64::from(*v)),
        Object::Integer(v) => Some(*v as f64),
        _ => None,
    }
}

fn form_matrix(dict: &Dictionary) -> [f64; 6] {
    let Ok(Object::Array(arr)) = dict.get(b"Matrix") else {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    };
    if arr.len() < 6 {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    [
        obj_f64(&arr[0]).unwrap_or(1.0),
        obj_f64(&arr[1]).unwrap_or(0.0),
        obj_f64(&arr[2]).unwrap_or(0.0),
        obj_f64(&arr[3]).unwrap_or(1.0),
        obj_f64(&arr[4]).unwrap_or(0.0),
        obj_f64(&arr[5]).unwrap_or(0.0),
    ]
}

fn concat_matrix(m: [f64; 6], ctm: [f64; 6]) -> [f64; 6] {
    [
        m[0] * ctm[0] + m[1] * ctm[2],
        m[0] * ctm[1] + m[1] * ctm[3],
        m[2] * ctm[0] + m[3] * ctm[2],
        m[2] * ctm[1] + m[3] * ctm[3],
        m[4] * ctm[0] + m[5] * ctm[2] + ctm[4],
        m[4] * ctm[1] + m[5] * ctm[3] + ctm[5],
    ]
}

fn unit_square_bbox(ctm: [f64; 6]) -> Option<[f32; 4]> {
    let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (x, y) in corners {
        let tx = ctm[0] * x + ctm[2] * y + ctm[4];
        let ty = ctm[1] * x + ctm[3] * y + ctm[5];
        if !tx.is_finite() || !ty.is_finite() {
            return None;
        }
        min_x = min_x.min(tx);
        min_y = min_y.min(ty);
        max_x = max_x.max(tx);
        max_y = max_y.max(ty);
    }
    Some([min_x as f32, min_y as f32, max_x as f32, max_y as f32])
}
