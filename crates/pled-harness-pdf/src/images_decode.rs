//! Embedded Image XObject pixel decoding (`DCTDecode`, `FlateDecode`/raw/LZW/etc.,
//! Gray/RGB/CMYK/ICCBased/Indexed, optional `/SMask`).

use std::io::Cursor;

use image::{DynamicImage, GrayImage, ImageFormat, RgbImage, RgbaImage};
use lopdf::{Dictionary, Document, Object, Stream};

use crate::PdfError;
use crate::images::{ImageOccurrence, image_dimensions};

pub(super) fn decode_xobject_to_image_bytes(
    doc: &Document,
    stream: &Stream,
    occ: &ImageOccurrence,
) -> Result<Vec<u8>, PdfError> {
    let filters = filter_names(&stream.dict);
    let smask = load_smask(doc, &stream.dict, occ.width, occ.height);

    // Raw JPEG stream (no soft mask): pass directly to `pled_harness_image::prepare`.
    if filters.as_slice() == [b"DCTDecode".as_slice()] && smask.is_none() {
        return Ok(stream.content.clone());
    }
    if filters.last().map(Vec::as_slice) == Some(b"DCTDecode".as_slice()) {
        let jpeg_bytes = if filters.len() == 1 {
            stream.content.clone()
        } else {
            return Err(PdfError::Extract(format!(
                "chained DCTDecode filter on {} requires raster fallback",
                occ.id
            )));
        };
        if let Some(alpha) = smask {
            let decoded = image::load_from_memory_with_format(&jpeg_bytes, ImageFormat::Jpeg)
                .map_err(|e| PdfError::Extract(format!("jpeg decode {}: {e}", occ.id)))?;
            return encode_with_alpha(decoded, &alpha, occ.width, occ.height);
        }
        return Ok(jpeg_bytes);
    }

    if filters.iter().any(|f| {
        matches!(
            f.as_slice(),
            b"JPXDecode" | b"JBIG2Decode" | b"CCITTFaxDecode"
        )
    }) {
        return Err(PdfError::Extract(format!(
            "filter requires raster fallback for {}",
            occ.id
        )));
    }

    let raw = if filters.is_empty() {
        stream.content.clone()
    } else {
        stream
            .decompressed_content()
            .map_err(|e| PdfError::Extract(format!("decompress {}: {e}", occ.id)))?
    };

    let bpc = stream
        .dict
        .get(b"BitsPerComponent")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(8) as u8;

    let color_space = resolve_color_space(doc, &stream.dict)?;
    let img = pixels_to_dynamic_image(&raw, occ.width, occ.height, bpc, color_space)?;
    if let Some(alpha) = smask {
        encode_with_alpha(img, &alpha, occ.width, occ.height)
    } else {
        encode_png(&img)
    }
}

fn filter_names(dict: &Dictionary) -> Vec<Vec<u8>> {
    match dict.get(b"Filter") {
        Ok(Object::Name(n)) => vec![n.clone()],
        Ok(Object::Array(arr)) => arr
            .iter()
            .filter_map(|o| o.as_name().ok().map(|n| n.to_vec()))
            .collect(),
        _ => Vec::new(),
    }
}

enum SimpleColorSpace {
    Gray,
    Rgb,
    Cmyk,
    Indexed { palette: Vec<[u8; 3]> },
}

fn resolve_color_space(doc: &Document, dict: &Dictionary) -> Result<SimpleColorSpace, PdfError> {
    let cs_obj = match dict.get(b"ColorSpace") {
        Ok(Object::Reference(id)) => doc
            .get_object(*id)
            .map_err(|e| PdfError::Extract(format!("colorspace ref: {e}")))?,
        Ok(obj) => obj,
        Err(_) => return Ok(SimpleColorSpace::Gray),
    };
    match cs_obj {
        Object::Name(n) => match n.as_slice() {
            b"DeviceGray" | b"G" => Ok(SimpleColorSpace::Gray),
            b"DeviceRGB" | b"RGB" => Ok(SimpleColorSpace::Rgb),
            b"DeviceCMYK" | b"CMYK" => Ok(SimpleColorSpace::Cmyk),
            other => Err(PdfError::Extract(format!(
                "unsupported colorspace {}",
                String::from_utf8_lossy(other)
            ))),
        },
        Object::Array(arr) => {
            let tag = arr.first().and_then(|o| o.as_name().ok()).unwrap_or(b"");
            match tag {
                b"CalGray" => Ok(SimpleColorSpace::Gray),
                b"CalRGB" => Ok(SimpleColorSpace::Rgb),
                b"ICCBased" => {
                    let profile = arr
                        .get(1)
                        .and_then(|o| o.as_reference().ok())
                        .and_then(|id| doc.get_object(id).ok())
                        .and_then(|o| o.as_stream().ok());
                    let n = profile
                        .and_then(|s| s.dict.get(b"N").ok())
                        .and_then(|o| o.as_i64().ok())
                        .unwrap_or(3);
                    match n {
                        1 => Ok(SimpleColorSpace::Gray),
                        3 => Ok(SimpleColorSpace::Rgb),
                        4 => Ok(SimpleColorSpace::Cmyk),
                        _ => Err(PdfError::Extract(format!("unsupported ICCBased /N {n}"))),
                    }
                }
                b"Indexed" | b"I" => resolve_indexed_palette(doc, arr),
                other => Err(PdfError::Extract(format!(
                    "unsupported colorspace array {}",
                    String::from_utf8_lossy(other)
                ))),
            }
        }
        _ => Err(PdfError::Extract("invalid colorspace object".to_string())),
    }
}

fn resolve_indexed_palette(doc: &Document, arr: &[Object]) -> Result<SimpleColorSpace, PdfError> {
    if arr.len() < 4 {
        return Err(PdfError::Extract(
            "malformed /Indexed colorspace".to_string(),
        ));
    }
    let base_name = match &arr[1] {
        Object::Name(n) => n.as_slice(),
        Object::Reference(id) => doc
            .get_object(*id)
            .ok()
            .and_then(|o| o.as_name().ok())
            .unwrap_or(b""),
        Object::Array(base_arr) => base_arr
            .first()
            .and_then(|o| o.as_name().ok())
            .unwrap_or(b""),
        _ => b"",
    };
    let hival = arr[2].as_i64().unwrap_or(0).clamp(0, 255) as usize;
    let lookup: Vec<u8> = match &arr[3] {
        Object::String(bytes, _) => bytes.clone(),
        Object::Reference(id) => match doc.get_object(*id) {
            Ok(Object::Stream(s)) => s
                .decompressed_content()
                .unwrap_or_else(|_| s.content.clone()),
            Ok(Object::String(bytes, _)) => bytes.clone(),
            _ => {
                return Err(PdfError::Extract("unreadable /Indexed lookup".to_string()));
            }
        },
        _ => return Err(PdfError::Extract("invalid /Indexed lookup".to_string())),
    };
    let count = hival + 1;
    let mut palette = Vec::with_capacity(count);
    match base_name {
        b"DeviceRGB" | b"RGB" | b"CalRGB" => {
            for i in 0..count {
                let base = i * 3;
                let r = lookup.get(base).copied().unwrap_or(0);
                let g = lookup.get(base + 1).copied().unwrap_or(0);
                let b = lookup.get(base + 2).copied().unwrap_or(0);
                palette.push([r, g, b]);
            }
        }
        b"DeviceGray" | b"G" | b"CalGray" => {
            for i in 0..count {
                let g = lookup.get(i).copied().unwrap_or(0);
                palette.push([g, g, g]);
            }
        }
        _ => {
            return Err(PdfError::Extract(
                "unsupported /Indexed base colorspace".to_string(),
            ));
        }
    }
    Ok(SimpleColorSpace::Indexed { palette })
}

fn pixels_to_dynamic_image(
    raw: &[u8],
    width: u32,
    height: u32,
    bpc: u8,
    cs: SimpleColorSpace,
) -> Result<DynamicImage, PdfError> {
    let w = width as usize;
    let h = height as usize;
    let pixels = w.saturating_mul(h);

    match cs {
        SimpleColorSpace::Rgb if bpc == 8 => {
            let need = pixels.saturating_mul(3);
            if raw.len() < need {
                return Err(PdfError::Extract("truncated RGB image stream".to_string()));
            }
            let buf = RgbImage::from_raw(width, height, raw[..need].to_vec())
                .ok_or_else(|| PdfError::Extract("invalid RGB dimensions".to_string()))?;
            Ok(DynamicImage::ImageRgb8(buf))
        }
        SimpleColorSpace::Gray if bpc == 8 => {
            if raw.len() < pixels {
                return Err(PdfError::Extract("truncated Gray image stream".to_string()));
            }
            let buf = GrayImage::from_raw(width, height, raw[..pixels].to_vec())
                .ok_or_else(|| PdfError::Extract("invalid Gray dimensions".to_string()))?;
            Ok(DynamicImage::ImageLuma8(buf))
        }
        SimpleColorSpace::Gray if matches!(bpc, 1 | 2 | 4) => {
            let samples = unpack_sub_byte(raw, w, h, bpc)?;
            let scale = 255u32 / ((1u32 << bpc) - 1);
            let gray: Vec<u8> = samples
                .into_iter()
                .map(|v| (u32::from(v) * scale) as u8)
                .collect();
            let buf = GrayImage::from_raw(width, height, gray)
                .ok_or_else(|| PdfError::Extract("invalid sub-byte Gray dimensions".to_string()))?;
            Ok(DynamicImage::ImageLuma8(buf))
        }
        SimpleColorSpace::Cmyk if bpc == 8 => {
            let need = pixels.saturating_mul(4);
            if raw.len() < need {
                return Err(PdfError::Extract("truncated CMYK image stream".to_string()));
            }
            let mut rgb = Vec::with_capacity(pixels.saturating_mul(3));
            for chunk in raw[..need].chunks_exact(4) {
                let c = u32::from(chunk[0]);
                let m = u32::from(chunk[1]);
                let y = u32::from(chunk[2]);
                let k = u32::from(chunk[3]);
                rgb.push(((255 - c) * (255 - k) / 255) as u8);
                rgb.push(((255 - m) * (255 - k) / 255) as u8);
                rgb.push(((255 - y) * (255 - k) / 255) as u8);
            }
            let buf = RgbImage::from_raw(width, height, rgb)
                .ok_or_else(|| PdfError::Extract("invalid CMYK dimensions".to_string()))?;
            Ok(DynamicImage::ImageRgb8(buf))
        }
        SimpleColorSpace::Indexed { palette } if matches!(bpc, 1 | 2 | 4 | 8) => {
            let indices = if bpc == 8 {
                if raw.len() < pixels {
                    return Err(PdfError::Extract(
                        "truncated indexed image stream".to_string(),
                    ));
                }
                raw[..pixels].to_vec()
            } else {
                unpack_sub_byte(raw, w, h, bpc)?
            };
            let mut rgb = Vec::with_capacity(pixels.saturating_mul(3));
            for idx in indices {
                let [r, g, b] = palette.get(idx as usize).copied().unwrap_or([0, 0, 0]);
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
            }
            let buf = RgbImage::from_raw(width, height, rgb)
                .ok_or_else(|| PdfError::Extract("invalid indexed dimensions".to_string()))?;
            Ok(DynamicImage::ImageRgb8(buf))
        }
        _ => Err(PdfError::Extract(format!(
            "unsupported image bit depth {bpc} for direct decode"
        ))),
    }
}

fn unpack_sub_byte(raw: &[u8], width: usize, height: usize, bpc: u8) -> Result<Vec<u8>, PdfError> {
    let bits_per_row = width.saturating_mul(bpc as usize);
    let row_bytes = bits_per_row.div_ceil(8);
    if raw.len() < row_bytes.saturating_mul(height) {
        return Err(PdfError::Extract(
            "truncated packed image stream".to_string(),
        ));
    }
    let mask = (1u8 << bpc) - 1;
    let mut out = Vec::with_capacity(width.saturating_mul(height));
    for row in 0..height {
        let row_slice = &raw[row * row_bytes..(row + 1) * row_bytes];
        for col in 0..width {
            let bit_offset = col * bpc as usize;
            let byte = row_slice[bit_offset / 8];
            let shift = 8 - bpc as usize - (bit_offset % 8);
            out.push((byte >> shift) & mask);
        }
    }
    Ok(out)
}

fn load_smask(doc: &Document, dict: &Dictionary, width: u32, height: u32) -> Option<Vec<u8>> {
    let smask_id = dict.get(b"SMask").ok()?.as_reference().ok()?;
    let Object::Stream(smask) = doc.get_object(smask_id).ok()? else {
        return None;
    };
    let (sw, sh) = image_dimensions(&smask.dict)?;
    if sw != width || sh != height {
        return None;
    }
    let bpc = smask
        .dict
        .get(b"BitsPerComponent")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(8);
    if bpc != 8 {
        return None;
    }
    let data = if filter_names(&smask.dict).is_empty() {
        smask.content.clone()
    } else {
        smask.decompressed_content().ok()?
    };
    let need = (width as usize).saturating_mul(height as usize);
    (data.len() >= need).then(|| data[..need].to_vec())
}

fn encode_with_alpha(
    img: DynamicImage,
    alpha: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, PdfError> {
    let rgb = img.to_rgb8();
    if rgb.width() != width || rgb.height() != height {
        return encode_png(&img);
    }
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for (pixel, &a) in rgb.pixels().zip(alpha.iter()) {
        rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], a]);
    }
    let out_img = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| PdfError::Extract("invalid RGBA dimensions".to_string()))?;
    encode_png(&DynamicImage::ImageRgba8(out_img))
}

fn encode_png(img: &DynamicImage) -> Result<Vec<u8>, PdfError> {
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| PdfError::Extract(format!("png encode failed: {e}")))?;
    Ok(out)
}
