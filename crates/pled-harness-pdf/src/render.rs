//! Pure-Rust PDF page rasterization via `hayro`, bounded to `MAX_RENDER_LONG_SIDE`
//! and prepared through `pled-harness-image`.

use std::io::Cursor;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use image::ImageFormat;

use crate::PdfError;
use crate::budget::ImageBudget;
use crate::limits::MAX_RENDER_LONG_SIDE;
use crate::protocol::RenderedPage;

/// Maximum raster scale factor so small pages (e.g. 200pt stamps) are not blown up past ~144 DPI.
const MAX_RENDER_SCALE: f32 = 2.0;

/// Parse a PDF with `hayro-syntax` for page rendering.
pub(crate) fn open_hayro_pdf(pdf_bytes: &[u8]) -> Result<Pdf, PdfError> {
    Pdf::new(pdf_bytes.to_vec())
        .map_err(|e| PdfError::Render(format!("hayro failed to parse pdf: {e:?}")))
}

/// Pages rasterized within an image budget, and the ones the budget left out.
#[derive(Debug, Default)]
pub struct Rendered {
    pub pages: Vec<RenderedPage>,
    /// 1-based pages not rendered (or rendered but over budget), in request order.
    pub omitted: Vec<u32>,
}

/// Rasterize the specified 1-based `pages` from `pdf_bytes` and prepare each via
/// `pled-harness-image` (resized to `<= 1568px` long side and capped to 5 MiB), admitting
/// them against `budget`.
pub fn render_pages(
    pdf_bytes: &[u8],
    pages_1based: &[u32],
    budget: &mut ImageBudget,
) -> Result<Rendered, PdfError> {
    if pages_1based.is_empty() {
        return Ok(Rendered::default());
    }
    let pdf = open_hayro_pdf(pdf_bytes)?;
    render_pages_from_pdf(&pdf, pages_1based, budget)
}

/// Rasterize the specified 1-based `pages` from an already-parsed `hayro` [`Pdf`]. Once the
/// budget refuses a page the rest are listed as omitted without being rendered.
pub(crate) fn render_pages_from_pdf(
    pdf: &Pdf,
    pages_1based: &[u32],
    budget: &mut ImageBudget,
) -> Result<Rendered, PdfError> {
    let cache = RenderCache::new();
    let interp = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let all_pages = pdf.pages();

    let mut out = Rendered {
        pages: Vec::with_capacity(pages_1based.len()),
        omitted: Vec::new(),
    };
    for &page_num in pages_1based {
        if !out.omitted.is_empty() {
            out.omitted.push(page_num);
            continue;
        }
        let idx = page_num
            .checked_sub(1)
            .ok_or_else(|| PdfError::InvalidPageSpec("page numbers are 1-based".to_string()))?
            as usize;
        let page = all_pages.get(idx).ok_or_else(|| {
            PdfError::InvalidPageSpec(format!(
                "page {page_num} out of range (document has {} pages)",
                all_pages.len()
            ))
        })?;

        let png = render_single_page_png(page, &cache, &interp, &render_settings)?;
        let prepared = pled_harness_image::prepare(&png)
            .map_err(|e| PdfError::Render(format!("prepare rendered page {page_num}: {e}")))?;
        let rendered =
            crate::protocol::payload_from_prepared(format!("page {page_num}"), page_num, &prepared);
        if budget.admit(&rendered) {
            out.pages.push(rendered);
        } else {
            out.omitted.push(page_num);
        }
    }
    Ok(out)
}

/// Fallback for embedded images whose PDF stream filter (`JPXDecode`, `JBIG2Decode`,
/// `CCITTFaxDecode`) or color space `lopdf` cannot decode directly: rasterize the page
/// via `hayro` and crop to the image's user-space bounding box.
pub(crate) fn render_page_crop_png(
    pdf_bytes: &[u8],
    page_1based: u32,
    bbox_user_space: [f32; 4],
) -> Result<Vec<u8>, PdfError> {
    let pdf = open_hayro_pdf(pdf_bytes)?;
    let idx = page_1based
        .checked_sub(1)
        .ok_or_else(|| PdfError::InvalidPageSpec("page numbers are 1-based".to_string()))?
        as usize;
    let page = pdf
        .pages()
        .get(idx)
        .ok_or_else(|| PdfError::Render(format!("page {page_1based} missing")))?;

    let cache = RenderCache::new();
    let interp = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let (page_w, page_h) = page.render_dimensions();
    let scale = compute_scale(page_w, page_h)?;
    let png = render_single_page_png_with_scale(page, &cache, &interp, &render_settings, scale)?;

    let decoded = image::load_from_memory_with_format(&png, ImageFormat::Png)
        .map_err(|e| PdfError::Render(format!("decode rendered page {page_1based}: {e}")))?;

    let img_w = decoded.width();
    let img_h = decoded.height();
    let crop_box = page.intersected_crop_box();
    let origin_x = crop_box.x0 as f32;
    let origin_y = crop_box.y0 as f32;

    let x0 = ((bbox_user_space[0] - origin_x) * scale).floor().max(0.0) as u32;
    let x1 = ((bbox_user_space[2] - origin_x) * scale)
        .ceil()
        .clamp(0.0, img_w as f32) as u32;
    // PDF user space is y-up; rendered image space is y-down.
    let y0 = ((page_h - (bbox_user_space[3] - origin_y)) * scale)
        .floor()
        .max(0.0) as u32;
    let y1 = ((page_h - (bbox_user_space[1] - origin_y)) * scale)
        .ceil()
        .clamp(0.0, img_h as f32) as u32;

    if x1 <= x0 || y1 <= y0 {
        return Ok(png);
    }

    let cropped = decoded.crop_imm(x0, y0, (x1 - x0).min(img_w - x0), (y1 - y0).min(img_h - y0));
    let mut out = Vec::new();
    cropped
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| PdfError::Render(format!("encode cropped image: {e}")))?;
    Ok(out)
}

fn compute_scale(width_pt: f32, height_pt: f32) -> Result<f32, PdfError> {
    if !width_pt.is_finite() || !height_pt.is_finite() || width_pt <= 0.0 || height_pt <= 0.0 {
        return Err(PdfError::Render(format!(
            "invalid page dimensions {width_pt}x{height_pt}"
        )));
    }
    let long_pt = width_pt.max(height_pt);
    let max_px = MAX_RENDER_LONG_SIDE as f32;
    // Ensure `(width * scale) as u16` never overflows and fits within MAX_RENDER_LONG_SIDE.
    let scale = (max_px / long_pt).min(MAX_RENDER_SCALE);
    let min_dim = width_pt.min(height_pt);
    let scale = if min_dim * scale < 1.0 {
        (1.0 / min_dim).min(max_px / long_pt)
    } else {
        scale
    };
    Ok(scale)
}

fn render_single_page_png<'a>(
    page: &'a hayro::hayro_syntax::page::Page<'a>,
    cache: &RenderCache<'a>,
    interp: &InterpreterSettings,
    render_settings: &RenderSettings,
) -> Result<Vec<u8>, PdfError> {
    let (w, h) = page.render_dimensions();
    let scale = compute_scale(w, h)?;
    render_single_page_png_with_scale(page, cache, interp, render_settings, scale)
}

fn render_single_page_png_with_scale<'a>(
    page: &'a hayro::hayro_syntax::page::Page<'a>,
    cache: &RenderCache<'a>,
    interp: &InterpreterSettings,
    render_settings: &RenderSettings,
    scale: f32,
) -> Result<Vec<u8>, PdfError> {
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    let pixmap = hayro::render(page, cache, interp, render_settings, &pixmap_settings);
    if pixmap.width() == 0 || pixmap.height() == 0 {
        return Err(PdfError::Render(
            "rendered page produced an empty bitmap".to_string(),
        ));
    }
    pixmap
        .into_png()
        .map_err(|e| PdfError::Render(format!("png encoding failed: {e}")))
}
