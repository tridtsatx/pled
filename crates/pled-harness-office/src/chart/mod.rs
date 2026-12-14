//! Chart rasterization: `Block::Chart` → deterministic in-memory PNG using `plotters` + `ab_glyph`.
//!
//! Pure Rust (no system fontconfig/freetype), using embedded IBM Plex Sans TTF faces.
//!
//! Ported from plexify `apps/converter/src/chart.rs`.

mod xy;

use std::f64::consts::PI;
use std::io::Cursor;
use std::sync::LazyLock;

use image::ImageFormat;
use plotters::prelude::*;
use plotters::style::register_font;

use crate::ast::{Block, ChartSeries};
use crate::error::OfficeError;

const FONT_REGULAR_BYTES: &[u8] = include_bytes!("../../assets/IBMPlexSans-Regular.ttf");
const FONT_BOLD_BYTES: &[u8] = include_bytes!("../../assets/IBMPlexSans-SemiBold.ttf");
pub(crate) const FONT: &str = "chartfont";
static FONT_INIT: LazyLock<Result<(), ()>> = LazyLock::new(|| {
    if register_font(FONT, FontStyle::Normal, FONT_REGULAR_BYTES).is_err()
        || register_font(FONT, FontStyle::Bold, FONT_BOLD_BYTES).is_err()
    {
        return Err(());
    }
    Ok(())
});

pub(crate) fn ensure_font() -> Result<(), OfficeError> {
    (*FONT_INIT).map_err(|()| OfficeError::Render("failed to register embedded chart font".into()))
}

pub(crate) const W: u32 = 900;
pub(crate) const H: u32 = 540;
pub(crate) const PAD: i32 = 24;

pub(crate) const TITLE_PT: f64 = 30.0;
pub(crate) const LEGEND_PT: f64 = 19.0;
pub(crate) const CAT_PT: f64 = 18.0;
pub(crate) const VALUE_PT: f64 = 17.0;
pub(crate) const PCT_PT: f64 = 21.0;

pub(crate) const INK: RGBColor = RGBColor(0x11, 0x18, 0x27);
pub(crate) const MUTED: RGBColor = RGBColor(0x55, 0x5c, 0x69);
pub(crate) const GRID: RGBColor = RGBColor(0x9c, 0xa3, 0xaf);

const CHIP: i32 = 16;
const CHIP_GAP: i32 = 8;
const ENTRY_GAP: i32 = 22;
const LEGEND_ENTRY_MAX: i32 = 210;

const CHART_PALETTE: [(u8, u8, u8); 5] = [
    (0x25, 0x63, 0xeb),
    (0x7c, 0x3a, 0xed),
    (0x06, 0xb6, 0xd4),
    (0xf5, 0x9e, 0x0b),
    (0x10, 0xb9, 0x81),
];

pub(crate) fn series_color(i: usize) -> RGBColor {
    let (r, g, b) = CHART_PALETTE[i % CHART_PALETTE.len()];
    RGBColor(r, g, b)
}

pub(crate) type Area<'a> = DrawingArea<BitMapBackend<'a>, plotters::coord::Shift>;

/// Render a `Block::Chart` AST node to deterministic PNG bytes.
pub fn render_chart(node: &Block) -> Result<Vec<u8>, OfficeError> {
    let Block::Chart {
        kind,
        title,
        labels,
        series,
    } = node
    else {
        return Err(OfficeError::Render(
            "render_chart called with non-chart block".into(),
        ));
    };
    ensure_font()?;
    let title = title.as_deref().unwrap_or("");
    let mut buf = vec![255u8; (W * H * 3) as usize];
    {
        let root = BitMapBackend::with_buffer(&mut buf, (W, H)).into_drawing_area();
        root.fill(&WHITE)
            .map_err(|e| OfficeError::Render(format!("chart fill failed: {e}")))?;
        match kind.as_str() {
            "pie" | "doughnut" => draw_pie(&root, title, labels, series, kind == "doughnut")?,
            _ => xy::draw_xy(&root, kind, title, labels, series)?,
        }
        root.present()
            .map_err(|e| OfficeError::Render(format!("chart present failed: {e}")))?;
    }
    let img = image::RgbImage::from_raw(W, H, buf)
        .ok_or_else(|| OfficeError::Render("invalid chart RGB buffer".into()))?;
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| OfficeError::Render(format!("chart PNG encode failed: {e}")))?;
    Ok(out.into_inner())
}

pub(crate) fn text_style(size: f64, bold: bool, color: &'static RGBColor) -> TextStyle<'static> {
    let style = if bold {
        FontStyle::Bold
    } else {
        FontStyle::Normal
    };
    TextStyle::from((FONT, size, style).into_font()).color(color)
}

pub(crate) fn text_w(
    root: &Area<'_>,
    text: &str,
    style: &TextStyle<'_>,
) -> Result<i32, OfficeError> {
    let (w, _) = root
        .estimate_text_size(text, style)
        .map_err(|e| OfficeError::Render(format!("chart text measure failed: {e}")))?;
    Ok(w as i32)
}

pub(crate) fn put_text(
    root: &Area<'_>,
    text: &str,
    style: &TextStyle<'_>,
    at: (i32, i32),
) -> Result<(), OfficeError> {
    root.draw_text(text, style, at)
        .map_err(|e| OfficeError::Render(format!("chart text draw failed: {e}")))
}

pub(crate) fn text_top(cap_top: i32, size: f64) -> i32 {
    cap_top + (0.22 * size).round() as i32
}

pub(crate) fn text_middle(center_y: i32, size: f64) -> i32 {
    center_y - (0.14 * size).round() as i32
}

pub(crate) fn line_h(size: f64) -> i32 {
    (0.78 * size).round() as i32
}

pub(crate) fn ellipsize(
    root: &Area<'_>,
    text: &str,
    style: &TextStyle<'_>,
    max_w: i32,
) -> Result<String, OfficeError> {
    if max_w <= 0 {
        return Ok(String::new());
    }
    if text_w(root, text, style)? <= max_w {
        return Ok(text.to_string());
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len().saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut cand: String = chars[..mid].iter().collect();
        cand.push('…');
        if text_w(root, &cand, style)? <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    Ok(out)
}

pub(crate) fn fmt_value(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let a = v.abs();
    let (scaled, suffix) = if a >= 1e9 {
        (v / 1e9, "B")
    } else if a >= 1e6 {
        (v / 1e6, "M")
    } else if a >= 1e4 {
        (v / 1e3, "k")
    } else {
        (v, "")
    };
    let decimals = if !suffix.is_empty() {
        if scaled.abs() < 100.0 { 1 } else { 0 }
    } else if a >= 0.1 || a == 0.0 {
        3
    } else {
        6
    };
    let mut s = format!("{scaled:.decimals$}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if s == "-0" {
        s = "0".to_string();
    }
    s.push_str(suffix);
    s
}

pub(crate) fn draw_header(
    root: &Area<'_>,
    title: &str,
    entries: &[(String, RGBColor)],
) -> Result<i32, OfficeError> {
    let left = PAD;
    let right = W as i32 - PAD;
    let avail = right - left;
    let title_style = text_style(TITLE_PT, true, &INK);
    let legend_style = text_style(LEGEND_PT, false, &INK);
    let top = 12;

    let title_text = if title.is_empty() {
        String::new()
    } else {
        ellipsize(root, title, &title_style, avail)?
    };
    let title_w = if title_text.is_empty() {
        0
    } else {
        text_w(root, &title_text, &title_style)?
    };
    let title_h = if title_text.is_empty() {
        0
    } else {
        line_h(TITLE_PT)
    };
    if !title_text.is_empty() {
        put_text(
            root,
            &title_text,
            &title_style,
            (left, text_top(top, TITLE_PT)),
        )?;
    }

    let mut items: Vec<(String, RGBColor, i32)> = Vec::with_capacity(entries.len());
    for (name, color) in entries {
        let text = ellipsize(root, name, &legend_style, LEGEND_ENTRY_MAX)?;
        let w = CHIP + CHIP_GAP + text_w(root, &text, &legend_style)?;
        items.push((text, *color, w));
    }
    if items.is_empty() {
        return Ok(top + title_h + if title_h > 0 { 10 } else { 0 });
    }

    let row_h = line_h(LEGEND_PT) + 12;
    if !title_text.is_empty() && row_width(&items) <= avail - title_w - 28 {
        draw_legend_row(root, &items, right, top + title_h / 2, &legend_style)?;
        return Ok(top + title_h.max(row_h - 12) + 12);
    }

    let mut y = top + title_h + if title_h > 0 { 10 } else { 0 };
    let mut i = 0;
    while i < items.len() {
        let mut j = i + 1;
        while j < items.len() && row_width(&items[i..=j]) <= avail {
            j += 1;
        }
        draw_legend_row(root, &items[i..j], right, y + row_h / 2, &legend_style)?;
        y += row_h;
        i = j;
    }
    Ok(y + 6)
}

fn row_width(items: &[(String, RGBColor, i32)]) -> i32 {
    items.iter().map(|i| i.2).sum::<i32>() + ENTRY_GAP * (items.len() as i32 - 1).max(0)
}

fn draw_legend_row(
    root: &Area<'_>,
    items: &[(String, RGBColor, i32)],
    right: i32,
    mid: i32,
    style: &TextStyle<'_>,
) -> Result<(), OfficeError> {
    let mut x = right - row_width(items);
    for (text, color, w) in items {
        root.draw(&Rectangle::new(
            [(x, mid - CHIP / 2), (x + CHIP, mid + CHIP / 2)],
            color.filled(),
        ))
        .map_err(|e| OfficeError::Render(format!("legend chip failed: {e}")))?;
        put_text(
            root,
            text,
            style,
            (x + CHIP + CHIP_GAP, text_middle(mid, LEGEND_PT)),
        )?;
        x += w + ENTRY_GAP;
    }
    Ok(())
}

fn draw_pie(
    root: &Area<'_>,
    title: &str,
    labels: &[String],
    series: &[ChartSeries],
    doughnut: bool,
) -> Result<(), OfficeError> {
    let header = draw_header(root, title, &[])?;
    let slices: Vec<(f64, String, usize)> = series
        .first()
        .map(|s| {
            s.values
                .iter()
                .enumerate()
                .filter(|(_, v)| v.is_finite() && **v > 0.0)
                .map(|(i, v)| (*v, labels.get(i).cloned().unwrap_or_default(), i))
                .collect()
        })
        .unwrap_or_default();
    if slices.is_empty() {
        return Ok(());
    }
    let total: f64 = slices.iter().map(|(v, _, _)| *v).sum();

    let left = PAD;
    let right = W as i32 - PAD;
    let top = header;
    let bottom = H as i32 - PAD;
    let legend_style = text_style(LEGEND_PT, false, &INK);

    let cap = (right - left) * 2 / 5;
    let mut names = Vec::with_capacity(slices.len());
    let mut legend_w = 0;
    for (_, label, _) in &slices {
        let t = ellipsize(root, label, &legend_style, cap - CHIP - CHIP_GAP)?;
        legend_w = legend_w.max(CHIP + CHIP_GAP + text_w(root, &t, &legend_style)?);
        names.push(t);
    }
    let legend_x = right - legend_w;
    let pie_right = legend_x - 24;
    let center = ((left + pie_right) / 2, (top + bottom) / 2);
    let radius = (((pie_right - left) / 2).min((bottom - top) / 2) as f64 - 6.0).max(10.0);

    let sizes: Vec<f64> = slices.iter().map(|(v, _, _)| *v).collect();
    let colors: Vec<RGBColor> = slices.iter().map(|(_, _, i)| series_color(*i)).collect();
    let blanks: Vec<String> = vec![String::new(); slices.len()];
    let mut pie = Pie::new(&center, &radius, &sizes, &colors, &blanks);
    pie.label_style(text_style(CAT_PT, false, &MUTED));
    pie.start_angle(-90.0);
    if doughnut {
        pie.donut_hole(radius * 0.55);
    }
    root.draw(&pie)
        .map_err(|e| OfficeError::Render(format!("pie draw failed: {e}")))?;

    let pct_style = text_style(PCT_PT, true, &WHITE);
    let label_r = if doughnut {
        radius * 0.775
    } else {
        radius * 0.62
    };
    let mut theta = -PI / 2.0;
    for (v, _, _) in &slices {
        let ratio = v / total;
        let mid = theta + ratio * PI;
        theta += ratio * 2.0 * PI;
        if ratio < 0.05 {
            continue;
        }
        let pct = format!("{}%", (ratio * 100.0).round() as i64);
        let w = text_w(root, &pct, &pct_style)?;
        let x = center.0 + (label_r * mid.cos()).round() as i32 - w / 2;
        let y = center.1 + (label_r * mid.sin()).round() as i32;
        put_text(root, &pct, &pct_style, (x, text_middle(y, PCT_PT)))?;
    }

    let avail = bottom - top;
    let min_row = line_h(LEGEND_PT) + 4;
    let fits = (avail / min_row).max(1) as usize;
    let (shown, extra) = if names.len() <= fits {
        (names.len(), 0)
    } else {
        (fits.saturating_sub(1), names.len() - fits + 1)
    };
    let rows = shown + usize::from(extra > 0);
    let row_h = (avail / rows.max(1) as i32).clamp(min_row, 34);
    let mut y = center.1 - row_h * rows as i32 / 2 + row_h / 2;
    for (i, name) in names.iter().take(shown).enumerate() {
        root.draw(&Rectangle::new(
            [(legend_x, y - CHIP / 2), (legend_x + CHIP, y + CHIP / 2)],
            series_color(slices[i].2).filled(),
        ))
        .map_err(|e| OfficeError::Render(format!("pie legend chip failed: {e}")))?;
        put_text(
            root,
            name,
            &legend_style,
            (legend_x + CHIP + CHIP_GAP, text_middle(y, LEGEND_PT)),
        )?;
        y += row_h;
    }
    if extra > 0 {
        put_text(
            root,
            &format!("+{extra}"),
            &text_style(LEGEND_PT, false, &MUTED),
            (legend_x + CHIP + CHIP_GAP, text_middle(y, LEGEND_PT)),
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod chart_tests;
