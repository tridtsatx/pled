//! Low-level PDF page canvas, color parsing, image embedding, and file assembly.

use std::io::Write;

use base64::Engine;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};

use crate::error::OfficeError;

use super::font::{FontSet, StyledSpan};

const MAX_IMAGE_PIXELS: u64 = 16_777_216;
const MAX_IMAGE_B64_LEN: usize = 34_000_000;

pub(crate) struct ImageAsset {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgb_zlib: Vec<u8>,
}

pub(crate) struct PageCanvas {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) content: Content,
    pub(crate) image_refs: Vec<usize>,
}

impl PageCanvas {
    pub(crate) fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            content: Content::new(),
            image_refs: Vec::new(),
        }
    }

    pub(crate) fn pdf_y(&self, y_top: f32) -> f32 {
        self.height - y_top
    }

    pub(crate) fn fill_rect(&mut self, x: f32, y_top: f32, w: f32, h: f32, rgb: (f32, f32, f32)) {
        self.content.save_state();
        self.content.set_fill_rgb(rgb.0, rgb.1, rgb.2);
        self.content.rect(x, self.pdf_y(y_top + h), w, h);
        self.content.fill_nonzero();
        self.content.restore_state();
    }

    pub(crate) fn stroke_rect(
        &mut self,
        x: f32,
        y_top: f32,
        w: f32,
        h: f32,
        rgb: (f32, f32, f32),
        line_width: f32,
    ) {
        self.content.save_state();
        self.content.set_stroke_rgb(rgb.0, rgb.1, rgb.2);
        self.content.set_line_width(line_width);
        self.content.rect(x, self.pdf_y(y_top + h), w, h);
        self.content.stroke();
        self.content.restore_state();
    }

    pub(crate) fn stroke_line(
        &mut self,
        x1: f32,
        y1_top: f32,
        x2: f32,
        y2_top: f32,
        rgb: (f32, f32, f32),
        line_width: f32,
    ) {
        self.content.save_state();
        self.content.set_stroke_rgb(rgb.0, rgb.1, rgb.2);
        self.content.set_line_width(line_width);
        self.content.move_to(x1, self.pdf_y(y1_top));
        self.content.line_to(x2, self.pdf_y(y2_top));
        self.content.stroke();
        self.content.restore_state();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_text(
        &mut self,
        fonts: &mut FontSet,
        x: f32,
        y_top: f32,
        text: &str,
        size: f32,
        bold: bool,
        rgb: (f32, f32, f32),
    ) {
        if text.is_empty() {
            return;
        }
        let encoded = fonts.encode(text, bold);
        if encoded.is_empty() {
            return;
        }
        let baseline = self.pdf_y(y_top + size * 0.82);
        let font_name = if bold { Name(b"F2") } else { Name(b"F1") };
        self.content.save_state();
        self.content.begin_text();
        self.content.set_fill_rgb(rgb.0, rgb.1, rgb.2);
        self.content.set_font(font_name, size);
        self.content.next_line(x, baseline);
        self.content.show(Str(&encoded));
        self.content.end_text();
        self.content.restore_state();
    }

    pub(crate) fn draw_spans(
        &mut self,
        fonts: &mut FontSet,
        x: f32,
        y_top: f32,
        line_size: f32,
        spans: &[StyledSpan],
    ) {
        if spans.is_empty() {
            return;
        }
        let mut cursor_x = x;
        for span in spans {
            let y_offset = (line_size - span.size) * 0.82;
            self.draw_text(
                fonts,
                cursor_x,
                y_top + y_offset,
                &span.text,
                span.size,
                span.bold,
                span.color,
            );
            cursor_x += fonts.measure(&span.text, span.size, span.bold);
        }
    }

    pub(crate) fn draw_image(&mut self, img_idx: usize, x: f32, y_top: f32, w: f32, h: f32) {
        if !self.image_refs.contains(&img_idx) {
            self.image_refs.push(img_idx);
        }
        let name = format!("Im{img_idx}");
        self.content.save_state();
        self.content
            .transform([w, 0.0, 0.0, h, x, self.pdf_y(y_top + h)]);
        self.content.x_object(Name(name.as_bytes()));
        self.content.restore_state();
    }
}

pub(crate) struct PdfDoc {
    pub(crate) fonts: FontSet,
    pub(crate) pages: Vec<PageCanvas>,
    pub(crate) images: Vec<ImageAsset>,
}

impl PdfDoc {
    pub(crate) fn new() -> Result<Self, OfficeError> {
        Ok(Self {
            fonts: FontSet::load()?,
            pages: Vec::new(),
            images: Vec::new(),
        })
    }

    pub(crate) fn add_image_bytes(&mut self, raw: &[u8]) -> Option<(usize, u32, u32)> {
        let img = image::load_from_memory(raw).ok()?;
        let w = img.width();
        let h = img.height();
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
            return None;
        }
        let rgba = img.to_rgba8();
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for px in rgba.pixels() {
            let a = f32::from(px[3]) / 255.0;
            let inv = 1.0 - a;
            rgb.push((f32::from(px[0]) * a + 255.0 * inv).round() as u8);
            rgb.push((f32::from(px[1]) * a + 255.0 * inv).round() as u8);
            rgb.push((f32::from(px[2]) * a + 255.0 * inv).round() as u8);
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&rgb).ok()?;
        let rgb_zlib = enc.finish().ok()?;
        let idx = self.images.len();
        self.images.push(ImageAsset {
            width: w,
            height: h,
            rgb_zlib,
        });
        Some((idx, w, h))
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, OfficeError> {
        let mut pdf = Pdf::new();
        let mut next_id = 1i32;
        let regular_ref = self.fonts.regular.write_to_pdf(&mut pdf, &mut next_id)?;
        let bold_ref = self.fonts.bold.write_to_pdf(&mut pdf, &mut next_id)?;
        let mut alloc = || {
            let r = Ref::new(next_id);
            next_id += 1;
            r
        };

        let catalog_ref = alloc();
        let pages_ref = alloc();

        let mut img_refs = Vec::with_capacity(self.images.len());
        for asset in &self.images {
            let r = alloc();
            let mut xobj = pdf.image_xobject(r, &asset.rgb_zlib);
            xobj.filter(Filter::FlateDecode);
            xobj.width(asset.width as i32);
            xobj.height(asset.height as i32);
            xobj.color_space().device_rgb();
            xobj.bits_per_component(8);
            xobj.finish();
            img_refs.push(r);
        }

        let mut page_refs = Vec::with_capacity(self.pages.len());
        for page in self.pages {
            let page_ref = alloc();
            let content_ref = alloc();
            let raw_content = page.content.finish();
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
            enc.write_all(raw_content.as_slice())?;
            let compressed = enc.finish()?;
            pdf.stream(content_ref, &compressed)
                .filter(Filter::FlateDecode)
                .finish();

            let mut p = pdf.page(page_ref);
            p.parent(pages_ref);
            p.media_box(Rect::new(0.0, 0.0, page.width, page.height));
            p.contents(content_ref);
            let mut resources = p.resources();
            let mut font_res = resources.fonts();
            font_res.pair(Name(b"F1"), regular_ref);
            font_res.pair(Name(b"F2"), bold_ref);
            font_res.finish();
            if !page.image_refs.is_empty() {
                let mut xobjs = resources.x_objects();
                for &idx in &page.image_refs {
                    let name = format!("Im{idx}");
                    xobjs.pair(Name(name.as_bytes()), img_refs[idx]);
                }
                xobjs.finish();
            }
            resources.finish();
            p.finish();
            page_refs.push(page_ref);
        }

        pdf.pages(pages_ref)
            .kids(page_refs.iter().copied())
            .count(page_refs.len() as i32)
            .finish();
        pdf.catalog(catalog_ref).pages(pages_ref).finish();

        Ok(pdf.finish())
    }
}

pub(crate) fn parse_rgb(raw: &str) -> (f32, f32, f32) {
    let norm = crate::docx::normalize_color(raw).unwrap_or_else(|| "16181d".to_string());
    if norm.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&norm[0..2], 16),
            u8::from_str_radix(&norm[2..4], 16),
            u8::from_str_radix(&norm[4..6], 16),
        )
    {
        return (
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        );
    }
    (0.09, 0.09, 0.11)
}

pub(crate) fn decode_data_image(src: &str) -> Option<Vec<u8>> {
    let rest = src.trim().strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    if !meta.starts_with("image/") || !meta.contains(";base64") {
        return None;
    }
    let clean: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if clean.len() > MAX_IMAGE_B64_LEN {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(clean).ok()
}

pub(crate) fn fit_contain(src_w: u32, src_h: u32, box_w: f32, box_h: f32) -> (f32, f32) {
    if src_w == 0 || src_h == 0 || box_w <= 0.0 || box_h <= 0.0 {
        return (box_w, box_h);
    }
    let scale = (box_w / src_w as f32).min(box_h / src_h as f32);
    (src_w as f32 * scale, src_h as f32 * scale)
}

pub(crate) fn span_line_width(fonts: &FontSet, spans: &[StyledSpan]) -> f32 {
    spans
        .iter()
        .map(|s| fonts.measure(&s.text, s.size, s.bold))
        .sum()
}
