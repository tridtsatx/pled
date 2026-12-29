//! Landscape paginated PDF renderer for `Doc::Workbook` using evaluated cached formula values.

use crate::ast::{Doc, WorkbookCell, WorkbookDateSystem, Worksheet};
use crate::dsl::workbook::validate_workbook;
use crate::error::OfficeError;
use crate::xlsx::formula::{EvaluatedWorkbook, FormulaValue, evaluate_workbook};

use super::canvas::{PageCanvas, PdfDoc, parse_rgb};

const PAGE_W: f32 = 841.89; // A4 landscape
const PAGE_H: f32 = 595.28;
const MARGIN_X: f32 = 34.0;
const MARGIN_TOP: f32 = 42.0;
const MARGIN_BOTTOM: f32 = 34.0;
const TITLE_BAND: f32 = 28.0;
const FONT_SIZE: f32 = 8.5;
const LINE_H: f32 = 11.2;
const CELL_PAD_X: f32 = 4.0;
const CELL_PAD_Y: f32 = 3.5;

const INK: (f32, f32, f32) = (0.09, 0.09, 0.11);
const MUTED: (f32, f32, f32) = (0.42, 0.45, 0.50);
const HEADER_BG: (f32, f32, f32) = (0.94, 0.95, 0.97);
const BORDER: (f32, f32, f32) = (0.80, 0.82, 0.86);

pub(crate) fn render(doc: &Doc) -> Result<Vec<u8>, OfficeError> {
    let Doc::Workbook {
        title,
        date_system,
        worksheets,
    } = doc
    else {
        return Err(OfficeError::Validation("expected workbook AST".into()));
    };
    validate_workbook(doc)?;
    let evaluated = evaluate_workbook(worksheets, *date_system);
    let mut pdf = PdfDoc::new()?;
    let mut meta: Vec<String> = Vec::new();

    for (s_idx, sheet) in worksheets.iter().enumerate() {
        render_sheet(
            &mut pdf,
            &mut meta,
            title.as_deref(),
            s_idx,
            sheet,
            &evaluated,
            *date_system,
        );
    }

    let total = pdf.pages.len();
    for (idx, page) in pdf.pages.iter_mut().enumerate() {
        let sheet_label = meta.get(idx).map(String::as_str).unwrap_or("");
        page.draw_text(
            &mut pdf.fonts,
            MARGIN_X,
            PAGE_H - MARGIN_BOTTOM + 10.0,
            sheet_label,
            8.0,
            false,
            MUTED,
        );
        let counter = format!("{} / {total}", idx + 1);
        let cw = pdf.fonts.measure(&counter, 8.0, false);
        page.draw_text(
            &mut pdf.fonts,
            PAGE_W - MARGIN_X - cw,
            PAGE_H - MARGIN_BOTTOM + 10.0,
            &counter,
            8.0,
            false,
            MUTED,
        );
    }
    pdf.finish()
}

fn render_sheet(
    pdf: &mut PdfDoc,
    meta: &mut Vec<String>,
    wb_title: Option<&str>,
    s_idx: usize,
    sheet: &Worksheet,
    evaluated: &EvaluatedWorkbook,
    _date_system: Option<WorkbookDateSystem>,
) {
    let avail_w = PAGE_W - 2.0 * MARGIN_X;
    let col_count = sheet
        .rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(sheet.column_widths.as_ref().map_or(0, Vec::len));
    if col_count == 0 || sheet.rows.is_empty() {
        let mut page = PageCanvas::new(PAGE_W, PAGE_H);
        draw_sheet_title(&mut page, pdf, wb_title, &sheet.name, None);
        page.draw_text(
            &mut pdf.fonts,
            MARGIN_X,
            MARGIN_TOP + TITLE_BAND,
            "(Empty worksheet)",
            9.5,
            false,
            MUTED,
        );
        pdf.pages.push(page);
        meta.push(sheet.name.clone());
        return;
    }

    let raw_widths: Vec<f32> = (0..col_count)
        .map(|c| {
            sheet
                .column_widths
                .as_ref()
                .and_then(|v| v.get(c))
                .map_or(84.0, |w| (*w as f32 * 5.6).clamp(44.0, 220.0))
        })
        .collect();
    let bands = split_column_bands(&raw_widths, avail_w);
    let repeat_header = sheet.freeze_rows.unwrap_or(0) >= 1 && !sheet.rows.is_empty();
    let bottom_y = PAGE_H - MARGIN_BOTTOM;

    for (band_idx, &(c_start, c_end)) in bands.iter().enumerate() {
        let slice_sum: f32 = raw_widths[c_start..c_end].iter().sum();
        let scale = (avail_w / slice_sum.max(1.0)).min(1.6);
        let col_widths: Vec<f32> = raw_widths[c_start..c_end]
            .iter()
            .map(|w| w * scale)
            .collect();
        let suffix = if bands.len() > 1 {
            Some(format!("cols {}-{}", band_idx + 1, bands.len()))
        } else {
            None
        };

        let mut page = PageCanvas::new(PAGE_W, PAGE_H);
        draw_sheet_title(&mut page, pdf, wb_title, &sheet.name, suffix.as_deref());
        let mut y = MARGIN_TOP + TITLE_BAND;

        for (r_idx, row) in sheet.rows.iter().enumerate() {
            let row_h = measure_row_height(
                &pdf.fonts,
                row,
                s_idx,
                r_idx,
                c_start,
                c_end,
                &col_widths,
                evaluated,
            );
            if y + row_h > bottom_y && y > MARGIN_TOP + TITLE_BAND + 1.0 {
                pdf.pages.push(page);
                meta.push(sheet.name.clone());
                page = PageCanvas::new(PAGE_W, PAGE_H);
                draw_sheet_title(&mut page, pdf, wb_title, &sheet.name, suffix.as_deref());
                y = MARGIN_TOP + TITLE_BAND;
                if repeat_header && r_idx > 0 {
                    let hdr = &sheet.rows[0];
                    let hh = measure_row_height(
                        &pdf.fonts,
                        hdr,
                        s_idx,
                        0,
                        c_start,
                        c_end,
                        &col_widths,
                        evaluated,
                    );
                    draw_row(
                        &mut page,
                        pdf,
                        hdr,
                        s_idx,
                        0,
                        c_start,
                        c_end,
                        &col_widths,
                        evaluated,
                        y,
                        hh,
                        true,
                    );
                    y += hh;
                }
            }
            draw_row(
                &mut page,
                pdf,
                row,
                s_idx,
                r_idx,
                c_start,
                c_end,
                &col_widths,
                evaluated,
                y,
                row_h,
                r_idx == 0,
            );
            y += row_h;
        }
        pdf.pages.push(page);
        meta.push(sheet.name.clone());
    }
}

fn draw_sheet_title(
    page: &mut PageCanvas,
    pdf: &mut PdfDoc,
    wb_title: Option<&str>,
    sheet_name: &str,
    suffix: Option<&str>,
) {
    let mut heading = match wb_title.filter(|t| !t.trim().is_empty()) {
        Some(t) => format!("{t} — {sheet_name}"),
        None => sheet_name.to_string(),
    };
    if let Some(s) = suffix {
        heading.push_str(&format!(" ({s})"));
    }
    page.draw_text(
        &mut pdf.fonts,
        MARGIN_X,
        MARGIN_TOP - 2.0,
        &heading,
        13.0,
        true,
        INK,
    );
    page.stroke_line(
        MARGIN_X,
        MARGIN_TOP + 18.0,
        PAGE_W - MARGIN_X,
        MARGIN_TOP + 18.0,
        BORDER,
        0.75,
    );
}

fn split_column_bands(widths: &[f32], avail_w: f32) -> Vec<(usize, usize)> {
    let total: f32 = widths.iter().sum();
    if total <= avail_w * 1.15 || widths.len() <= 1 {
        return vec![(0, widths.len())];
    }
    let mut bands = Vec::new();
    let mut start = 0usize;
    let mut acc = 0.0f32;
    for (idx, &w) in widths.iter().enumerate() {
        if idx > start && acc + w > avail_w {
            bands.push((start, idx));
            start = idx;
            acc = 0.0;
        }
        acc += w;
    }
    bands.push((start, widths.len()));
    bands
}

fn display_cell(
    cell: &WorkbookCell,
    coord: (usize, usize, usize),
    evaluated: &EvaluatedWorkbook,
) -> (String, bool) {
    match cell.kind.as_str() {
        "formula" => match evaluated.get(&coord) {
            Some(FormulaValue::Number(n)) => (FormulaValue::format_number(*n), true),
            Some(val) => (val.to_display_string(), false),
            None => (
                format!(
                    "={}",
                    cell.value
                        .trim()
                        .strip_prefix('=')
                        .unwrap_or(cell.value.trim())
                ),
                false,
            ),
        },
        "number" => (cell.value.clone(), true),
        "boolean" => (
            if cell.value == "true" {
                "TRUE"
            } else {
                "FALSE"
            }
            .to_string(),
            false,
        ),
        _ => (cell.value.clone(), false),
    }
}

#[allow(clippy::too_many_arguments)]
fn measure_row_height(
    fonts: &super::font::FontSet,
    row: &[WorkbookCell],
    s_idx: usize,
    r_idx: usize,
    c_start: usize,
    c_end: usize,
    col_widths: &[f32],
    evaluated: &EvaluatedWorkbook,
) -> f32 {
    let mut max_lines = 1usize;
    for col in c_start..c_end {
        let Some(cell) = row.get(col) else {
            continue;
        };
        let (text, _) = display_cell(cell, (s_idx, r_idx, col), evaluated);
        let span = cell.colspan.unwrap_or(1).max(1).min(c_end - col);
        let w: f32 = col_widths[col - c_start..col - c_start + span].iter().sum();
        let bold = cell.bold || r_idx == 0;
        let lines = fonts.wrap_text(&text, (w - 2.0 * CELL_PAD_X).max(12.0), FONT_SIZE, bold);
        max_lines = max_lines.max(lines.len());
    }
    (max_lines as f32 * LINE_H + 2.0 * CELL_PAD_Y).max(18.0)
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    page: &mut PageCanvas,
    pdf: &mut PdfDoc,
    row: &[WorkbookCell],
    s_idx: usize,
    r_idx: usize,
    c_start: usize,
    c_end: usize,
    col_widths: &[f32],
    evaluated: &EvaluatedWorkbook,
    y: f32,
    row_h: f32,
    is_header: bool,
) {
    let mut x = MARGIN_X;
    let mut col = c_start;
    while col < c_end {
        let cell = row.get(col);
        let span = cell
            .map_or(1, |c| c.colspan.unwrap_or(1).max(1))
            .min(c_end - col);
        let w: f32 = col_widths[col - c_start..col - c_start + span].iter().sum();
        let bg = cell
            .and_then(|c| c.background.as_deref())
            .map(parse_rgb)
            .or(is_header.then_some(HEADER_BG));
        if let Some(fill) = bg {
            page.fill_rect(x, y, w, row_h, fill);
        }
        page.stroke_rect(x, y, w, row_h, BORDER, 0.45);
        if let Some(c) = cell {
            let (text, right_align) = display_cell(c, (s_idx, r_idx, col), evaluated);
            let bold = c.bold || is_header;
            let color = c.color.as_deref().map_or(INK, parse_rgb);
            let lines =
                pdf.fonts
                    .wrap_text(&text, (w - 2.0 * CELL_PAD_X).max(12.0), FONT_SIZE, bold);
            for (li, line) in lines.iter().enumerate() {
                let lw = pdf.fonts.measure(line, FONT_SIZE, bold);
                let tx = if right_align && !is_header {
                    (x + w - CELL_PAD_X - lw).max(x + CELL_PAD_X)
                } else {
                    x + CELL_PAD_X
                };
                page.draw_text(
                    &mut pdf.fonts,
                    tx,
                    y + CELL_PAD_Y + li as f32 * LINE_H,
                    line,
                    FONT_SIZE,
                    bold,
                    color,
                );
            }
        }
        x += w;
        col += span;
    }
}
