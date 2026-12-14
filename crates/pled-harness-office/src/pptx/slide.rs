//! One PPTX slide: translates laid-out `Frame` values into DrawingML and media parts.
//!
//! Ported from plexify `apps/converter/src/pptx/slide.rs`.

use std::io::Cursor;

use base64::Engine;

use crate::error::OfficeError;
use crate::frames::{ChartFrame, Frame, ImageFrame};

use super::geom::Area;
use super::shapes::{self, Crop};

const MAX_IMAGE_B64_LEN: usize = 34_000_000;

pub struct Media {
    pub name: String,
    pub data: Vec<u8>,
}

pub struct SlideParts {
    pub xml: String,
    pub media: Vec<Media>,
}

struct Builder {
    slide_num: usize,
    body: String,
    media: Vec<Media>,
    next_id: usize,
}

impl Builder {
    fn id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    fn add_media(&mut self, data: Vec<u8>, ext: &str) -> usize {
        let n = self.media.len() + 1;
        self.media.push(Media {
            name: format!("image-{}-{n}.{ext}", self.slide_num),
            data,
        });
        n
    }

    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        name: &str,
        area: Area,
        bytes: Vec<u8>,
        ext: &str,
        fit: &str,
        radius: f32,
        px: (u32, u32),
    ) {
        let (area, crop) = match fit {
            "contain" => (contain(px, area), Crop::default()),
            _ => (area, cover_crop(px, area)),
        };
        let rid = self.add_media(bytes, ext);
        let id = self.id();
        self.body
            .push_str(&shapes::picture(id, name, area, rid, crop, radius));
    }

    fn image(&mut self, f: &ImageFrame) {
        let area = Area::new(f.x, f.y, f.w, f.h);
        let name = role_or(&f.role, "Image");
        let Some((bytes, ext)) = decode_data_image(&f.src) else {
            let id = self.id();
            self.body
                .push_str(&shapes::placeholder(id, name, area, f.alt.as_deref()));
            return;
        };
        let px = f
            .src_width
            .zip(f.src_height)
            .filter(|(w, h)| *w > 0 && *h > 0)
            .or_else(|| pixel_size(&bytes));
        match px {
            Some(px) => self.place(name, area, bytes, &ext, &f.fit, f.radius, px),
            None => {
                let id = self.id();
                self.body
                    .push_str(&shapes::placeholder(id, name, area, f.alt.as_deref()));
            }
        }
    }

    fn chart(&mut self, f: &ChartFrame) -> Result<(), OfficeError> {
        let area = Area::new(f.x, f.y, f.w, f.h);
        let name = role_or(&f.role, "Chart");
        let png = crate::chart::render_chart(&f.chart)?;
        match pixel_size(&png) {
            Some(px) => self.place(name, area, png, "png", "contain", 0.0, px),
            None => {
                let id = self.id();
                self.body
                    .push_str(&shapes::placeholder(id, name, area, None));
            }
        }
        Ok(())
    }
}

fn role_or<'a>(role: &'a str, fallback: &'a str) -> &'a str {
    if role.is_empty() { fallback } else { role }
}

pub fn build(frames: &[Frame], slide_num: usize) -> Result<SlideParts, OfficeError> {
    let mut b = Builder {
        slide_num,
        body: String::new(),
        media: Vec::new(),
        next_id: 1,
    };

    let (bg, rest) = match frames.split_first() {
        Some((Frame::Shape(s), rest)) if shapes::is_background(s) => (shapes::background(s), rest),
        _ => (String::new(), frames),
    };

    for f in rest {
        match f {
            Frame::Text(t) => {
                let id = b.id();
                b.body
                    .push_str(&shapes::text_box(id, role_or(&t.role, "Text"), t));
            }
            Frame::Shape(s) => {
                let id = b.id();
                b.body
                    .push_str(&shapes::shape(id, role_or(&s.role, "Shape"), s));
            }
            Frame::Image(i) => b.image(i),
            Frame::Chart(c) => b.chart(c)?,
            Frame::Table(t) => {
                let id = b.id();
                b.body
                    .push_str(&shapes::table(id, role_or(&t.role, "Table"), t));
            }
            Frame::Figure(fig) => {
                let tag = fig.block.dsl_tag();
                return Err(OfficeError::UnsupportedNode(format!(
                    "<{tag}> on slide {slide_num} requires browser rasterization and is not supported in stage 1"
                )));
            }
        }
    }

    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
         <p:cSld name=\"Slide {slide_num}\">{bg}<p:spTree>\
         <p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
         <p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/>\
         <a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>\
         {}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        b.body
    );
    Ok(SlideParts {
        xml,
        media: b.media,
    })
}

pub(crate) fn cover_crop((w, h): (u32, u32), area: Area) -> Crop {
    if w == 0 || h == 0 || area.w <= 0.0 || area.h <= 0.0 {
        return Crop::default();
    }
    let img = f64::from(w) / f64::from(h);
    let boxr = f64::from(area.w) / f64::from(area.h);
    if (img - boxr).abs() < 1e-9 {
        return Crop::default();
    }
    if img > boxr {
        let side = ((1.0 - boxr / img) / 2.0 * 100_000.0).round() as i64;
        Crop {
            l: side,
            t: 0,
            r: side,
            b: 0,
        }
    } else {
        let side = ((1.0 - img / boxr) / 2.0 * 100_000.0).round() as i64;
        Crop {
            l: 0,
            t: side,
            r: 0,
            b: side,
        }
    }
}

pub(crate) fn contain((w, h): (u32, u32), area: Area) -> Area {
    if w == 0 || h == 0 || area.w <= 0.0 || area.h <= 0.0 {
        return area;
    }
    let s = (area.w / w as f32).min(area.h / h as f32);
    let (dw, dh) = (w as f32 * s, h as f32 * s);
    Area::new(
        area.x + (area.w - dw) / 2.0,
        area.y + (area.h - dh) / 2.0,
        dw,
        dh,
    )
}

fn pixel_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let le16 = |i: usize| u32::from(u16::from_le_bytes([bytes[i], bytes[i + 1]]));
    let le24 = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], 0]);
    if bytes.len() >= 10 && bytes.starts_with(b"GIF8") {
        return Some((le16(6), le16(8)));
    }
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return match &bytes[12..16] {
            b"VP8 " => Some((le16(26) & 0x3fff, le16(28) & 0x3fff)),
            b"VP8L" => {
                let b = &bytes[21..25];
                let w = 1 + (u32::from(b[0]) | (u32::from(b[1] & 0x3f) << 8));
                let h = 1
                    + ((u32::from(b[1]) >> 6)
                        | (u32::from(b[2]) << 2)
                        | (u32::from(b[3] & 0x0f) << 10));
                Some((w, h))
            }
            b"VP8X" => Some((1 + le24(24), 1 + le24(27))),
            _ => None,
        };
    }
    let (w, h) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let o = exif_orientation(bytes);
        if (5..=8).contains(&o) {
            return Some((h, w));
        }
    }
    Some((w, h))
}

fn exif_orientation(bytes: &[u8]) -> u16 {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return 1;
    }
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if marker == 0xDA {
            break;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            break;
        }
        if marker == 0xE1 && len >= 8 && &bytes[i + 4..i + 10] == b"Exif\0\0" {
            return tiff_orientation(bytes, i + 10, i + 2 + len);
        }
        i += 2 + len;
    }
    1
}

fn tiff_orientation(bytes: &[u8], start: usize, end: usize) -> u16 {
    if start + 8 > end || start + 8 > bytes.len() {
        return 1;
    }
    let little = match (bytes[start], bytes[start + 1]) {
        (b'I', b'I') => true,
        (b'M', b'M') => false,
        _ => return 1,
    };
    let read16 = |at: usize| -> u16 {
        if at + 2 > bytes.len() {
            return 0;
        }
        if little {
            u16::from_le_bytes([bytes[at], bytes[at + 1]])
        } else {
            u16::from_be_bytes([bytes[at], bytes[at + 1]])
        }
    };
    let read32 = |at: usize| -> u32 {
        if at + 4 > bytes.len() {
            return 0;
        }
        let b = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    };
    if read16(start + 2) != 42 {
        return 1;
    }
    let offset = read32(start + 4) as usize;
    let absolute = (start as u64).saturating_add(offset as u64);
    if offset < 8 || absolute + 2 > end as u64 || absolute + 2 > bytes.len() as u64 {
        return 1;
    }
    let ifd = absolute as usize;
    let count = read16(ifd) as usize;
    for n in 0..count {
        let entry = ifd + 2 + n * 12;
        if entry + 12 > end || entry + 12 > bytes.len() {
            break;
        }
        if read16(entry) == 0x0112 && read16(entry + 2) == 3 {
            return read16(entry + 8);
        }
    }
    1
}

fn webp_to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP).ok()?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

fn decode_data_image(src: &str) -> Option<(Vec<u8>, String)> {
    let rest = src.strip_prefix("data:")?;
    let (mime, b64) = rest.split_once(";base64,")?;
    if b64.len() > MAX_IMAGE_B64_LEN {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .ok()?;
    if let Some(png) = webp_to_png(&bytes) {
        return Some((png, "png".to_string()));
    }
    Some((bytes, media_ext(mime)))
}

fn media_ext(mime: &str) -> String {
    let sub = mime.split('/').nth(1).unwrap_or("").to_ascii_lowercase();
    match sub.as_str() {
        "jpeg" => "jpeg".to_string(),
        "jpg" => "jpg".to_string(),
        "gif" => "gif".to_string(),
        "svg+xml" | "svg" => "svg".to_string(),
        _ => "png".to_string(),
    }
}
