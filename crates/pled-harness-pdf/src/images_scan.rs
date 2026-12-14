//! Content-stream walk that catalogs the embedded raster Image XObjects of a page,
//! descending into Form XObjects. One [`Scanner`] serves one indexing call and owns the
//! budget that keeps a hostile file bounded:
//!
//! - every visited operation (page and form content alike) is charged against a total
//!   operation budget; past it the scan fails with a clear error instead of spinning;
//! - a Form XObject's decompressed + parsed content is cached by object id, so a form
//!   drawn many times (or from many pages) is decompressed once. The cache is charged
//!   with the parsed operation count, so it is bounded by the same budget and freed
//!   with the scanner.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use sha2::{Digest, Sha256};

use super::{ImageOccurrence, image_dimensions};
use crate::PdfError;

const MAX_FORM_DEPTH: usize = 8;
const MAX_IMAGES_PER_PAGE: usize = 256;

/// Default total operations (parsed + visited) one indexing call may spend.
pub(super) const MAX_SCAN_OPERATIONS: usize = 2_000_000;

pub(super) const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

pub(super) struct Scanner<'a> {
    doc: &'a Document,
    ops_limit: usize,
    ops_left: usize,
    hash_cache: HashMap<ObjectId, [u8; 32]>,
    /// Parsed form content by object id; `None` records a form whose content did not parse.
    form_content: HashMap<ObjectId, Option<Rc<Content>>>,
    active_forms: HashSet<ObjectId>,
}

impl<'a> Scanner<'a> {
    pub(super) fn new(doc: &'a Document, ops_limit: usize) -> Self {
        Self {
            doc,
            ops_limit,
            ops_left: ops_limit,
            hash_cache: HashMap::new(),
            form_content: HashMap::new(),
            active_forms: HashSet::new(),
        }
    }

    /// Number of distinct forms decompressed so far.
    #[cfg(test)]
    pub(super) fn decoded_form_count(&self) -> usize {
        self.form_content.len()
    }

    /// Images drawn on `page_id` in content-stream draw order. Ids depend only on this
    /// page's own content, never on which other pages are scanned.
    pub(super) fn scan_page(
        &mut self,
        page_num: u32,
        page_id: ObjectId,
    ) -> Result<Vec<ImageOccurrence>, PdfError> {
        let content_bytes = self.doc.get_page_content(page_id);
        if content_bytes.is_empty() {
            return Ok(Vec::new());
        }
        let Ok(content) = Content::decode(&content_bytes) else {
            return Ok(Vec::new());
        };
        self.charge(page_num, content.operations.len())?;
        let resources = resolve_page_resources(self.doc, page_id);
        let mut images = Vec::new();
        self.walk(
            page_num,
            &content.operations,
            resources.as_ref(),
            IDENTITY,
            0,
            &mut images,
        )?;
        Ok(images)
    }

    fn charge(&mut self, page_num: u32, ops: usize) -> Result<(), PdfError> {
        match self.ops_left.checked_sub(ops) {
            Some(left) => {
                self.ops_left = left;
                Ok(())
            }
            None => Err(PdfError::Extract(format!(
                "page {page_num}: content scan exceeded the {}-operation budget (deeply nested \
                 or endlessly repeated form XObjects); select fewer pages",
                self.ops_limit
            ))),
        }
    }

    fn form_ops(
        &mut self,
        page_num: u32,
        obj_id: ObjectId,
        stream: &Stream,
    ) -> Result<Option<Rc<Content>>, PdfError> {
        if let Some(cached) = self.form_content.get(&obj_id) {
            return Ok(cached.clone());
        }
        let decoded = stream
            .decompressed_content()
            .unwrap_or_else(|_| stream.content.clone());
        let parsed = Content::decode(&decoded).ok().map(Rc::new);
        if let Some(content) = &parsed {
            self.charge(page_num, content.operations.len())?;
        }
        self.form_content.insert(obj_id, parsed.clone());
        Ok(parsed)
    }

    fn walk(
        &mut self,
        page_num: u32,
        ops: &[Operation],
        resources: Option<&Dictionary>,
        initial_ctm: [f64; 6],
        depth: usize,
        out: &mut Vec<ImageOccurrence>,
    ) -> Result<(), PdfError> {
        let doc = self.doc;
        let mut ctm = initial_ctm;
        let mut stack: Vec<[f64; 6]> = Vec::new();

        for op in ops {
            if out.len() >= MAX_IMAGES_PER_PAGE {
                break;
            }
            self.charge(page_num, 1)?;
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
                "Do" => {
                    let Some(Object::Name(name_bytes)) = op.operands.first() else {
                        continue;
                    };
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
                            let content_hash = *self
                                .hash_cache
                                .entry(obj_id)
                                .or_insert_with(|| hash_image_stream(doc, stream, width, height));
                            let index_on_page = (out.len() + 1) as u32;
                            out.push(ImageOccurrence {
                                id: format!("p{page_num}#{index_on_page}"),
                                page: page_num,
                                index_on_page,
                                xobj_name: String::from_utf8_lossy(name_bytes).into_owned(),
                                object_id: obj_id,
                                width,
                                height,
                                content_hash,
                                bbox: unit_square_bbox(ctm),
                            });
                        }
                        Some(b"Form")
                            if depth < MAX_FORM_DEPTH && self.active_forms.insert(obj_id) =>
                        {
                            let walked = self
                                .walk_form(page_num, obj_id, stream, resources, ctm, depth, out);
                            self.active_forms.remove(&obj_id);
                            walked?;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_form(
        &mut self,
        page_num: u32,
        obj_id: ObjectId,
        stream: &Stream,
        resources: Option<&Dictionary>,
        ctm: [f64; 6],
        depth: usize,
        out: &mut Vec<ImageOccurrence>,
    ) -> Result<(), PdfError> {
        let Some(content) = self.form_ops(page_num, obj_id, stream)? else {
            return Ok(());
        };
        let form_ctm = concat_matrix(form_matrix(&stream.dict), ctm);
        let own_resources = stream
            .dict
            .get(b"Resources")
            .ok()
            .and_then(|o| deref_dict(self.doc, o));
        self.walk(
            page_num,
            &content.operations,
            own_resources.or(resources),
            form_ctm,
            depth + 1,
            out,
        )
    }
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

pub(super) fn deref_dict<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Dictionary> {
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

pub(super) fn obj_f64(obj: &Object) -> Option<f64> {
    match obj {
        Object::Real(v) => Some(f64::from(*v)),
        Object::Integer(v) => Some(*v as f64),
        _ => None,
    }
}

/// Six numeric operands as a matrix; missing or non-numeric entries fall back to identity.
pub(super) fn matrix_from_operands(operands: &[Object]) -> [f64; 6] {
    let mut m = IDENTITY;
    for (slot, obj) in m.iter_mut().zip(operands) {
        if let Some(v) = obj_f64(obj) {
            *slot = v;
        }
    }
    m
}

fn form_matrix(dict: &Dictionary) -> [f64; 6] {
    match dict.get(b"Matrix") {
        Ok(Object::Array(arr)) if arr.len() >= 6 => matrix_from_operands(arr),
        _ => IDENTITY,
    }
}

pub(super) fn concat_matrix(m: [f64; 6], ctm: [f64; 6]) -> [f64; 6] {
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
