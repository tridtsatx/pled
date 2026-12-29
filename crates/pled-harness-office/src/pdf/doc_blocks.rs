//! Lists, tables, footnotes, running headers/footers, and run helpers for `<document>` PDFs.

use crate::ast::{Block, Footnote, PAGE_TOKEN, PAGES_TOKEN, Run, Running};

use super::canvas::{PageCanvas, parse_rgb, span_line_width};
use super::doc_layout::{ACCENT, BORDER, CursorState, Geometry, INK, MUTED, SURFACE};
use super::font::{FontSet, StyledSpan};

pub(super) fn draw_list(
    state: &mut CursorState,
    items: &[Vec<Run>],
    ordered: bool,
    sublists: Option<&[Option<Box<Block>>]>,
    depth: usize,
) {
    let body = state.geom.body_size;
    let line_h = body * state.geom.line_height;
    let indent = depth.min(6) as f32 * 16.0;
    let marker_w = 18.0;
    let avail = (state.geom.content_width() - indent - marker_w).max(40.0);

    for (i, item) in items.iter().enumerate() {
        let marker = if ordered {
            format!("{}.", i + 1)
        } else {
            "•".to_string()
        };
        let spans = runs_to_spans(item, body, false, INK);
        let lines = state.pdf.fonts.wrap_spans(&spans, avail);
        for (li, line) in lines.into_iter().enumerate() {
            state.ensure_space(line_h);
            let mx = state.geom.margin_left + indent;
            if li == 0 {
                state.current.draw_text(
                    &mut state.pdf.fonts,
                    mx,
                    state.y,
                    &marker,
                    body,
                    ordered,
                    INK,
                );
            }
            state
                .current
                .draw_spans(&mut state.pdf.fonts, mx + marker_w, state.y, body, &line);
            state.y += line_h;
        }
        if let Some(Some(sub)) = sublists.and_then(|s| s.get(i))
            && let Block::List {
                items: si,
                ordered: so,
                sublists: ss,
            } = sub.as_ref()
        {
            draw_list(state, si, so.unwrap_or(false), ss.as_deref(), depth + 1);
        }
    }
}

pub(super) fn draw_table(state: &mut CursorState, rows: &[Vec<Vec<Run>>]) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let cw = state.geom.content_width();
    let col_w = cw / cols as f32;
    let cell_size = (state.geom.body_size - 1.0).clamp(7.5, 10.5);
    let pad = 5.0;
    let line_h = cell_size * 1.3;

    for (ri, row) in rows.iter().enumerate() {
        let is_header = ri == 0;
        let wrapped: Vec<Vec<Vec<StyledSpan>>> = (0..cols)
            .map(|ci| {
                let runs = row.get(ci).map(Vec::as_slice).unwrap_or(&[]);
                let spans = runs_to_spans(runs, cell_size, is_header, INK);
                state
                    .pdf
                    .fonts
                    .wrap_spans(&spans, (col_w - 2.0 * pad).max(16.0))
            })
            .collect();
        let max_lines = wrapped.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let row_h = max_lines as f32 * line_h + 2.0 * pad;
        state.ensure_space(row_h);

        let y0 = state.y;
        for (ci, lines) in wrapped.iter().enumerate() {
            let x0 = state.geom.margin_left + ci as f32 * col_w;
            if is_header {
                state.current.fill_rect(x0, y0, col_w, row_h, SURFACE);
            }
            state.current.stroke_rect(x0, y0, col_w, row_h, BORDER, 0.5);
            for (li, line) in lines.iter().enumerate() {
                state.current.draw_spans(
                    &mut state.pdf.fonts,
                    x0 + pad,
                    y0 + pad + li as f32 * line_h,
                    cell_size,
                    line,
                );
            }
        }
        state.y += row_h;
    }
    state.y += 8.0;
}

pub(super) fn draw_footnotes(state: &mut CursorState, notes: &[Footnote]) {
    let cw = state.geom.content_width();
    let size = (state.geom.body_size - 2.0).max(7.5);
    let line_h = size * 1.35;
    state.ensure_space(line_h * 2.0 + 10.0);
    state.y += 8.0;
    state.current.stroke_line(
        state.geom.margin_left,
        state.y,
        state.geom.margin_left + cw.min(180.0),
        state.y,
        BORDER,
        0.5,
    );
    state.y += 6.0;
    for note in notes {
        let mut text = format!("{}. ", note.id);
        text.push_str(&runs_plain(&note.runs));
        for line in state.pdf.fonts.wrap_text(&text, cw, size, false) {
            state.ensure_space(line_h);
            state.current.draw_text(
                &mut state.pdf.fonts,
                state.geom.margin_left,
                state.y,
                &line,
                size,
                false,
                MUTED,
            );
            state.y += line_h;
        }
    }
}

pub(super) fn draw_running(
    page: &mut PageCanvas,
    fonts: &mut FontSet,
    geom: &Geometry,
    running: &Running,
    page_num: usize,
    total_pages: usize,
    y_top: f32,
) {
    let raw = runs_plain(&running.runs)
        .replace(PAGE_TOKEN, &page_num.to_string())
        .replace(PAGES_TOKEN, &total_pages.to_string());
    let size = 8.5;
    let tw = fonts.measure(&raw, size, false);
    let x = match running.align.as_deref() {
        Some("center") => (geom.width - tw) / 2.0,
        Some("right") => geom.width - geom.margin_right - tw,
        _ => geom.margin_left,
    };
    page.draw_text(fonts, x, y_top, &raw, size, false, MUTED);
}

pub(super) fn runs_to_spans(
    runs: &[Run],
    default_size: f32,
    default_bold: bool,
    default_color: (f32, f32, f32),
) -> Vec<StyledSpan> {
    let mut out = Vec::new();
    for r in runs {
        if !r.text.is_empty() {
            out.push(StyledSpan {
                text: r.text.clone(),
                size: r.style.size.unwrap_or(default_size).clamp(5.0, 72.0),
                bold: r.style.bold.unwrap_or(default_bold),
                color: r.style.color.as_deref().map_or(default_color, parse_rgb),
            });
        }
        if let Some(id) = r.footnote_id {
            out.push(StyledSpan {
                text: format!("[{id}]"),
                size: (default_size * 0.72).max(6.0),
                bold: false,
                color: ACCENT,
            });
        }
    }
    out
}

pub(super) fn runs_plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

pub(super) fn aligned_x(
    fonts: &FontSet,
    left: f32,
    width: f32,
    line: &[StyledSpan],
    align: Option<&str>,
) -> f32 {
    match align {
        Some("center") => left + (width - span_line_width(fonts, line)).max(0.0) / 2.0,
        Some("right") => left + (width - span_line_width(fonts, line)).max(0.0),
        _ => left,
    }
}
