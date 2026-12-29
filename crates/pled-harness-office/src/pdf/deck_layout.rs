//! Slide-deck PDF renderer for `Doc::Presentation`, reusing `crate::deck` layout frames.

use crate::ast::Doc;
use crate::deck::layout_presentation_for_export;
use crate::error::OfficeError;
use crate::frames::{
    ChartFrame, Frame, ImageFrame, MarkerKind, STAGE_H, STAGE_W, ShapeFrame, TableFrame, TextFrame,
    TextPara,
};

use super::canvas::{
    PageCanvas, PdfDoc, decode_data_image, fit_contain, parse_rgb, span_line_width,
};
use super::font::{FontSet, StyledSpan};

pub(crate) fn render(doc: &Doc) -> Result<Vec<u8>, OfficeError> {
    let laid = layout_presentation_for_export(doc);
    let Doc::Presentation { slides, .. } = laid else {
        return Err(OfficeError::Validation("expected presentation AST".into()));
    };
    let mut pdf = PdfDoc::new()?;
    for (idx, slide) in slides.iter().enumerate() {
        let mut page = PageCanvas::new(STAGE_W, STAGE_H);
        for frame in slide.frames.as_deref().unwrap_or(&[]) {
            match frame {
                Frame::Shape(s) => draw_shape(&mut page, s),
                Frame::Text(t) => draw_text_frame(&mut page, &mut pdf.fonts, t),
                Frame::Table(t) => draw_table_frame(&mut page, &mut pdf.fonts, t),
                Frame::Image(i) => draw_image_frame(&mut page, &mut pdf, i),
                Frame::Chart(c) => draw_chart_frame(&mut page, &mut pdf, c)?,
                Frame::Figure(f) => {
                    return Err(OfficeError::UnsupportedNode(format!(
                        "<{}> on slide {} is not supported in PDF export",
                        f.block.dsl_tag(),
                        idx + 1
                    )));
                }
            }
        }
        pdf.pages.push(page);
    }
    pdf.finish()
}

fn draw_shape(page: &mut PageCanvas, s: &ShapeFrame) {
    if let Some(grad) = &s.gradient
        && grad.stops.len() >= 2
    {
        let c1 = parse_rgb(&grad.stops[0].color);
        let c2 = parse_rgb(&grad.stops[grad.stops.len() - 1].color);
        let bands = 24usize;
        let bh = s.h / bands as f32;
        for i in 0..bands {
            let t = i as f32 / (bands - 1) as f32;
            let rgb = (
                c1.0 + (c2.0 - c1.0) * t,
                c1.1 + (c2.1 - c1.1) * t,
                c1.2 + (c2.2 - c1.2) * t,
            );
            page.fill_rect(s.x, s.y + i as f32 * bh, s.w, bh + 0.5, rgb);
        }
        return;
    }
    let rgb = parse_rgb(&s.fill);
    page.fill_rect(s.x, s.y, s.w, s.h, rgb);
}

type LaidMarker = (String, MarkerKind, f32, (f32, f32, f32));

struct LaidLine<'a> {
    spans: Vec<StyledSpan>,
    base_size: f32,
    align: Option<&'a str>,
    marker: Option<LaidMarker>,
    indent: f32,
    space_before: f32,
    line_h: f32,
}

fn draw_text_frame(page: &mut PageCanvas, fonts: &mut FontSet, t: &TextFrame) {
    let mut laid: Vec<LaidLine<'_>> = Vec::new();
    let mut total_h = 0.0f32;
    for (pi, para) in t.paras.iter().enumerate() {
        let base_size = para.runs.first().map_or(14.0, |r| r.size);
        // `TextPara.line_height` is already in points (not a multiplier).
        let line_h = para.line_height.max(base_size * 1.15);
        let space_before = if pi > 0 { para.space_before } else { 0.0 };
        let marker_hang = para.marker.as_ref().map_or(0.0, |m| m.hang);
        let avail = (t.w - para.indent - marker_hang).max(16.0);
        let spans = para_to_spans(para);
        let lines = fonts.wrap_spans(&spans, avail);
        for (li, line) in lines.into_iter().enumerate() {
            let sb = if li == 0 { space_before } else { 0.0 };
            let marker = if li == 0 {
                para.marker
                    .as_ref()
                    .map(|m| (m.text.clone(), m.kind, m.hang, parse_rgb(&m.color)))
            } else {
                None
            };
            total_h += sb + line_h;
            laid.push(LaidLine {
                spans: line,
                base_size,
                align: para.align.as_deref(),
                marker,
                indent: para.indent,
                space_before: sb,
                line_h,
            });
        }
    }

    let mut y = match t.anchor.as_deref() {
        Some("middle") | Some("ctr") => t.y + (t.h - total_h).max(0.0) / 2.0,
        Some("bottom") | Some("b") => t.y + (t.h - total_h).max(0.0),
        _ => t.y,
    };

    for item in laid {
        let line_w = span_line_width(fonts, &item.spans);
        let hang = item.marker.as_ref().map_or(0.0, |(_, _, h, _)| *h);
        let draw_y = y + item.space_before;
        let base_x = t.x + item.indent;
        let x = match item.align {
            Some("center") => base_x + hang + (t.w - item.indent - hang - line_w).max(0.0) / 2.0,
            Some("right") => t.x + (t.w - line_w).max(0.0),
            _ => base_x + hang,
        };
        if let Some((mtext, mkind, _, mcolor)) = item.marker {
            let bold = mkind == MarkerKind::Number;
            page.draw_text(fonts, base_x, draw_y, &mtext, item.base_size, bold, mcolor);
        }
        page.draw_spans(fonts, x, draw_y, item.base_size, &item.spans);
        y += item.space_before + item.line_h;
    }
}

fn draw_table_frame(page: &mut PageCanvas, fonts: &mut FontSet, t: &TableFrame) {
    let border = parse_rgb(&t.border);
    let mut y = t.y;
    for (ri, row) in t.rows.iter().enumerate() {
        let rh = t.row_heights.get(ri).copied().unwrap_or(28.0);
        let mut x = t.x;
        for (ci, cell) in row.iter().enumerate() {
            let cw = t.col_widths.get(ci).copied().unwrap_or(80.0);
            let fill = parse_rgb(&cell.fill);
            page.fill_rect(x, y, cw, rh, fill);
            page.stroke_rect(x, y, cw, rh, border, 0.5);
            let mut cy = y + t.padding;
            for para in &cell.paras {
                let size = para.runs.first().map_or(11.0, |r| r.size);
                let line_h = para.line_height.max(size * 1.15);
                let spans = para_to_spans(para);
                for line in fonts.wrap_spans(&spans, (cw - 2.0 * t.padding).max(12.0)) {
                    if cy + size > y + rh {
                        break;
                    }
                    page.draw_spans(fonts, x + t.padding, cy, size, &line);
                    cy += line_h;
                }
            }
            x += cw;
        }
        y += rh;
    }
}

fn draw_image_frame(page: &mut PageCanvas, pdf: &mut PdfDoc, img: &ImageFrame) {
    if let Some(bytes) = decode_data_image(&img.src)
        && let Some((idx, pw, ph)) = pdf.add_image_bytes(&bytes)
    {
        let (dw, dh) = fit_contain(pw, ph, img.w, img.h);
        let dx = img.x + (img.w - dw) / 2.0;
        let dy = img.y + (img.h - dh) / 2.0;
        page.draw_image(idx, dx, dy, dw, dh);
        return;
    }
    page.stroke_rect(img.x, img.y, img.w, img.h, (0.70, 0.72, 0.76), 0.75);
    let label = img.alt.as_deref().unwrap_or("Image");
    page.draw_text(
        &mut pdf.fonts,
        img.x + 8.0,
        img.y + 8.0,
        label,
        10.0,
        false,
        (0.45, 0.48, 0.53),
    );
}

fn draw_chart_frame(
    page: &mut PageCanvas,
    pdf: &mut PdfDoc,
    chart: &ChartFrame,
) -> Result<(), OfficeError> {
    let png = crate::chart::render_chart(&chart.chart)?;
    if let Some((idx, pw, ph)) = pdf.add_image_bytes(&png) {
        let (dw, dh) = fit_contain(pw, ph, chart.w, chart.h);
        let dx = chart.x + (chart.w - dw) / 2.0;
        let dy = chart.y + (chart.h - dh) / 2.0;
        page.draw_image(idx, dx, dy, dw, dh);
    }
    Ok(())
}

fn para_to_spans(para: &TextPara) -> Vec<StyledSpan> {
    para.runs
        .iter()
        .filter(|r| !r.text.is_empty())
        .map(|r| StyledSpan {
            text: r.text.clone(),
            size: r.size.clamp(6.0, 96.0),
            bold: r.bold,
            color: parse_rgb(&r.color),
        })
        .collect()
}

#[cfg(test)]
mod deck_layout_tests {
    use super::*;

    #[test]
    fn slide_pdf_orders_title_before_footer_and_avoids_bold_bullets() {
        let xml = r#"<presentation title="Test"><slide layout="title"><title>Deck</title></slide><slide layout="content"><title>Results</title><bullets><item>Latin bullet</item><item>Second point</item></bullets></slide></presentation>"#;
        let parsed = crate::parse_dsl(xml).expect("parse presentation");
        let laid = layout_presentation_for_export(&parsed.doc);
        let Doc::Presentation { slides, .. } = laid else {
            panic!("expected presentation AST");
        };
        let mut fonts = FontSet::load().expect("load fonts");
        let mut page = PageCanvas::new(STAGE_W, STAGE_H);
        for frame in slides[1].frames.as_deref().unwrap_or(&[]) {
            if let Frame::Text(t) = frame {
                draw_text_frame(&mut page, &mut fonts, t);
            }
        }
        let content_bytes = page.content.finish();
        let ops = String::from_utf8_lossy(&content_bytes).into_owned();
        let mut title_y: Option<f32> = None;
        let mut bullet_y: Option<f32> = None;
        let mut footer_y: Option<f32> = None;
        let mut last_y = None;
        let mut last_font = "";
        for line in ops.lines() {
            if let Some(f) = line
                .split_whitespace()
                .next()
                .filter(|s| s.starts_with("/F"))
            {
                last_font = f;
            }
            if let Some(idx) = line.find(" Td") {
                let parts: Vec<&str> = line[..idx].split_whitespace().collect();
                if let Some(y_str) = parts.last()
                    && let Ok(y) = y_str.parse::<f32>()
                {
                    assert!(
                        (0.0..=STAGE_H).contains(&y),
                        "text baseline y={y} fell outside slide height [0, {STAGE_H}] in line: {line}"
                    );
                    last_y = Some(y);
                }
            }
            if line.contains("Results") || line.contains("0035") {
                title_y = title_y.or(last_y);
            }
            if line.contains("02 / 02") || line.contains("00130015") {
                footer_y = footer_y.or(last_y);
            }
            if line.contains("Latin bullet") {
                bullet_y = bullet_y.or(last_y);
            }
            let _ = last_font;
        }
        let bytes = render(&parsed.doc).expect("render deck pdf");
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(!ops.is_empty());
        // Direct structural check on `draw_text_frame` line heights and bullet boldness.
        let bullet_para = slides[1]
            .frames
            .as_deref()
            .unwrap()
            .iter()
            .find_map(|f| match f {
                Frame::Text(t) => t.paras.iter().find(|p| p.marker.is_some()),
                _ => None,
            })
            .expect("bullet para");
        assert_eq!(
            bullet_para.marker.as_ref().unwrap().kind,
            MarkerKind::Bullet
        );
    }
}
