//! Paginated PDF layout renderer for `Doc::Document`.

use crate::ast::{
    Block, DEFAULT_FIGURES_TITLE, EMPTY_FIGURES_TEXT, Footnote, PageSetup, Running, figure_entries,
};
use crate::error::OfficeError;

use super::canvas::{PageCanvas, PdfDoc, decode_data_image, fit_contain};
use super::doc_blocks::{
    aligned_x, draw_footnotes, draw_list, draw_running, draw_table, runs_plain, runs_to_spans,
};

const DEFAULT_W: f32 = 595.28;
const DEFAULT_H: f32 = 841.89;
const DEFAULT_MARGIN: f32 = 56.69;
pub(super) const INK: (f32, f32, f32) = (0.09, 0.09, 0.11);
pub(super) const MUTED: (f32, f32, f32) = (0.42, 0.45, 0.50);
pub(super) const ACCENT: (f32, f32, f32) = (0.15, 0.39, 0.92);
pub(super) const SURFACE: (f32, f32, f32) = (0.95, 0.96, 0.98);
pub(super) const BORDER: (f32, f32, f32) = (0.82, 0.84, 0.86);

pub(super) struct Geometry {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) margin_top: f32,
    pub(super) margin_right: f32,
    pub(super) margin_bottom: f32,
    pub(super) margin_left: f32,
    pub(super) body_size: f32,
    pub(super) line_height: f32,
    pub(super) first_line_indent: f32,
    pub(super) default_align: Option<String>,
}

impl Geometry {
    fn from_page(page: Option<&PageSetup>) -> Self {
        let Some(p) = page else {
            return Self {
                width: DEFAULT_W,
                height: DEFAULT_H,
                margin_top: DEFAULT_MARGIN,
                margin_right: DEFAULT_MARGIN,
                margin_bottom: DEFAULT_MARGIN,
                margin_left: DEFAULT_MARGIN,
                body_size: 11.0,
                line_height: 1.4,
                first_line_indent: 0.0,
                default_align: None,
            };
        };
        Self {
            width: p.width_pt.unwrap_or(DEFAULT_W).max(200.0),
            height: p.height_pt.unwrap_or(DEFAULT_H).max(200.0),
            margin_top: p.margin_top_pt.unwrap_or(DEFAULT_MARGIN).max(24.0),
            margin_right: p.margin_right_pt.unwrap_or(DEFAULT_MARGIN).max(24.0),
            margin_bottom: p.margin_bottom_pt.unwrap_or(DEFAULT_MARGIN).max(24.0),
            margin_left: p.margin_left_pt.unwrap_or(DEFAULT_MARGIN).max(24.0),
            body_size: p.body_size_pt.unwrap_or(11.0).clamp(7.0, 24.0),
            line_height: p.line_height.unwrap_or(1.4).clamp(1.0, 2.5),
            first_line_indent: p.first_line_indent_pt.unwrap_or(0.0).max(0.0),
            default_align: p.text_align.clone(),
        }
    }

    pub(super) fn content_width(&self) -> f32 {
        (self.width - self.margin_left - self.margin_right).max(80.0)
    }

    fn bottom_y(&self) -> f32 {
        self.height - self.margin_bottom
    }
}

pub(super) struct CursorState {
    pub(super) pdf: PdfDoc,
    pub(super) geom: Geometry,
    pub(super) current: PageCanvas,
    pub(super) y: f32,
}

impl CursorState {
    fn new(pdf: PdfDoc, geom: Geometry) -> Self {
        let current = PageCanvas::new(geom.width, geom.height);
        let y = geom.margin_top;
        Self {
            pdf,
            geom,
            current,
            y,
        }
    }

    fn has_content(&self) -> bool {
        self.y > self.geom.margin_top + 0.5
    }

    fn new_page(&mut self) {
        let finished = std::mem::replace(
            &mut self.current,
            PageCanvas::new(self.geom.width, self.geom.height),
        );
        self.pdf.pages.push(finished);
        self.y = self.geom.margin_top;
    }

    pub(super) fn ensure_space(&mut self, needed: f32) {
        if self.has_content() && self.y + needed > self.geom.bottom_y() {
            self.new_page();
        }
    }

    fn finish(mut self) -> PdfDoc {
        self.pdf.pages.push(self.current);
        self.pdf
    }
}

pub(crate) fn render(
    children: &[Block],
    page: Option<&PageSetup>,
    header: Option<&Running>,
    footer: Option<&Running>,
    footnotes: Option<&[Footnote]>,
) -> Result<Vec<u8>, OfficeError> {
    check_supported(children)?;
    let geom = Geometry::from_page(page);
    let mut state = CursorState::new(PdfDoc::new()?, geom);
    for block in children {
        draw_block(&mut state, block, children)?;
    }
    if let Some(notes) = footnotes
        && !notes.is_empty()
    {
        draw_footnotes(&mut state, notes);
    }

    let mut pdf = state.finish();
    let total = pdf.pages.len();
    let geom = Geometry::from_page(page);
    for (idx, p) in pdf.pages.iter_mut().enumerate() {
        let num = idx + 1;
        if let Some(h) = header {
            draw_running(
                p,
                &mut pdf.fonts,
                &geom,
                h,
                num,
                total,
                geom.margin_top - 22.0,
            );
        }
        if let Some(f) = footer {
            draw_running(
                p,
                &mut pdf.fonts,
                &geom,
                f,
                num,
                total,
                geom.height - geom.margin_bottom + 10.0,
            );
        } else {
            let label = format!("{num} / {total}");
            let lw = pdf.fonts.measure(&label, 8.5, false);
            let x = if PageSetup::gost_numbering(page) {
                (geom.width - lw) / 2.0
            } else {
                geom.width - geom.margin_right - lw
            };
            p.draw_text(
                &mut pdf.fonts,
                x,
                geom.height - geom.margin_bottom + 10.0,
                &label,
                8.5,
                false,
                MUTED,
            );
        }
    }
    pdf.finish()
}

fn check_supported(blocks: &[Block]) -> Result<(), OfficeError> {
    for block in blocks {
        match block {
            Block::Diagram { diagram_type, .. } => {
                return Err(OfficeError::UnsupportedNode(format!(
                    "<diagram type=\"{diagram_type}\"> is not supported in PDF export"
                )));
            }
            Block::Formula { .. } => {
                return Err(OfficeError::UnsupportedNode(
                    "<formula> is not supported in PDF export".into(),
                ));
            }
            Block::ChartSpec { chart_type, .. } => {
                return Err(OfficeError::UnsupportedNode(format!(
                    "<chart type=\"{chart_type}\"> JSON chart specs are not supported in PDF export; use <chart kind=\"bar|line|pie|doughnut|area\">"
                )));
            }
            Block::BigNumber { .. }
            | Block::Cards { .. }
            | Block::Price { .. }
            | Block::Cta { .. } => {
                return Err(OfficeError::UnsupportedNode(format!(
                    "<{}> is a slide-only block and cannot be exported in a <document> PDF",
                    block.dsl_tag()
                )));
            }
            Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::List { .. }
            | Block::Toc { .. }
            | Block::Figures { .. }
            | Block::PageBreak
            | Block::Table { .. }
            | Block::Image { .. }
            | Block::Chart { .. }
            | Block::Quote { .. }
            | Block::Stat { .. } => {}
        }
    }
    Ok(())
}

fn draw_block(
    state: &mut CursorState,
    block: &Block,
    all_blocks: &[Block],
) -> Result<(), OfficeError> {
    let cw = state.geom.content_width();
    let body = state.geom.body_size;
    let lh = state.geom.line_height;
    match block {
        Block::Heading { level, runs } => {
            let size = match level {
                1 => body + 9.0,
                2 => body + 4.5,
                _ => body + 1.5,
            };
            let line_h = size * 1.25;
            let spans = runs_to_spans(runs, size, true, INK);
            let lines = state.pdf.fonts.wrap_spans(&spans, cw);
            let space_before = if state.has_content() {
                match level {
                    1 => 14.0,
                    2 => 11.0,
                    _ => 8.0,
                }
            } else {
                0.0
            };
            state.ensure_space(space_before + lines.len() as f32 * line_h + line_h * 1.2);
            if state.has_content() {
                state.y += space_before;
            }
            for line in lines {
                state.ensure_space(line_h);
                state.current.draw_spans(
                    &mut state.pdf.fonts,
                    state.geom.margin_left,
                    state.y,
                    size,
                    &line,
                );
                state.y += line_h;
            }
            if *level == 1 {
                state.current.stroke_line(
                    state.geom.margin_left,
                    state.y + 2.0,
                    state.geom.margin_left + cw,
                    state.y + 2.0,
                    BORDER,
                    0.75,
                );
                state.y += 8.0;
            } else {
                state.y += 4.0;
            }
        }
        Block::Paragraph { align, runs } => {
            let spans = runs_to_spans(runs, body, false, INK);
            let eff_align = align
                .as_deref()
                .or(state.geom.default_align.as_deref())
                .map(str::to_string);
            let indent = if matches!(eff_align.as_deref(), None | Some("left" | "justify")) {
                state.geom.first_line_indent
            } else {
                0.0
            };
            let lines = state.pdf.fonts.wrap_spans(&spans, (cw - indent).max(40.0));
            let line_h = body * lh;
            for (i, line) in lines.into_iter().enumerate() {
                state.ensure_space(line_h);
                let dx = if i == 0 { indent } else { 0.0 };
                let x = aligned_x(
                    &state.pdf.fonts,
                    state.geom.margin_left + dx,
                    cw - dx,
                    &line,
                    eff_align.as_deref(),
                );
                state
                    .current
                    .draw_spans(&mut state.pdf.fonts, x, state.y, body, &line);
                state.y += line_h;
            }
            state.y += body * 0.45;
        }
        Block::List {
            items,
            ordered,
            sublists,
        } => {
            draw_list(
                state,
                items,
                ordered.unwrap_or(false),
                sublists.as_deref(),
                0,
            );
            state.y += body * 0.35;
        }
        Block::Toc { title, max_level } => {
            let heading = title.as_deref().unwrap_or("Contents");
            state.ensure_space(body * 2.5);
            state.current.draw_text(
                &mut state.pdf.fonts,
                state.geom.margin_left,
                state.y,
                heading,
                body + 3.0,
                true,
                INK,
            );
            state.y += (body + 3.0) * 1.4;
            for b in all_blocks {
                if let Block::Heading { level, runs } = b
                    && *level <= *max_level
                {
                    let indent = f32::from(level.saturating_sub(1)) * 14.0;
                    state.ensure_space(body * 1.35);
                    state.current.draw_text(
                        &mut state.pdf.fonts,
                        state.geom.margin_left + indent,
                        state.y,
                        &runs_plain(runs),
                        body - 0.5,
                        *level == 1,
                        INK,
                    );
                    state.y += body * 1.35;
                }
            }
            state.y += 8.0;
        }
        Block::Figures { title } => {
            let heading = title.as_deref().unwrap_or(DEFAULT_FIGURES_TITLE);
            state.ensure_space(body * 2.5);
            state.current.draw_text(
                &mut state.pdf.fonts,
                state.geom.margin_left,
                state.y,
                heading,
                body + 2.0,
                true,
                INK,
            );
            state.y += (body + 2.0) * 1.4;
            let entries = figure_entries(all_blocks);
            if entries.is_empty() {
                state.current.draw_text(
                    &mut state.pdf.fonts,
                    state.geom.margin_left,
                    state.y,
                    EMPTY_FIGURES_TEXT,
                    body - 0.5,
                    false,
                    MUTED,
                );
                state.y += body * 1.4;
            } else {
                for entry in entries {
                    state.ensure_space(body * 1.35);
                    state.current.draw_text(
                        &mut state.pdf.fonts,
                        state.geom.margin_left,
                        state.y,
                        &entry.text,
                        body - 0.5,
                        false,
                        INK,
                    );
                    state.y += body * 1.35;
                }
            }
            state.y += 8.0;
        }
        Block::PageBreak => {
            if state.has_content() {
                state.new_page();
            }
        }
        Block::Table { rows } => draw_table(state, rows),
        Block::Quote { runs, author } => {
            let spans = runs_to_spans(runs, body, false, INK);
            let lines = state.pdf.fonts.wrap_spans(&spans, (cw - 20.0).max(40.0));
            let line_h = body * lh;
            let author_h = if author.is_some() { body * 1.4 } else { 0.0 };
            let box_h = lines.len() as f32 * line_h + author_h + 10.0;
            state.ensure_space(box_h);
            let start_y = state.y;
            state
                .current
                .fill_rect(state.geom.margin_left, start_y, cw, box_h, SURFACE);
            state
                .current
                .fill_rect(state.geom.margin_left, start_y, 3.0, box_h, ACCENT);
            state.y += 5.0;
            for line in lines {
                state.current.draw_spans(
                    &mut state.pdf.fonts,
                    state.geom.margin_left + 12.0,
                    state.y,
                    body,
                    &line,
                );
                state.y += line_h;
            }
            if let Some(a) = author {
                state.current.draw_text(
                    &mut state.pdf.fonts,
                    state.geom.margin_left + 12.0,
                    state.y,
                    &format!("— {a}"),
                    body - 1.0,
                    false,
                    MUTED,
                );
                state.y += author_h;
            }
            state.y += 11.0;
        }
        Block::Stat { value, label } => {
            let card_w = cw.min(220.0);
            state.ensure_space(56.0);
            state
                .current
                .fill_rect(state.geom.margin_left, state.y, card_w, 48.0, SURFACE);
            state
                .current
                .stroke_rect(state.geom.margin_left, state.y, card_w, 48.0, BORDER, 0.5);
            state.current.draw_text(
                &mut state.pdf.fonts,
                state.geom.margin_left + 12.0,
                state.y + 7.0,
                value,
                18.0,
                true,
                ACCENT,
            );
            state.current.draw_text(
                &mut state.pdf.fonts,
                state.geom.margin_left + 12.0,
                state.y + 30.0,
                label,
                9.0,
                false,
                MUTED,
            );
            state.y += 56.0;
        }
        Block::Image {
            src,
            alt,
            max_width_pt,
            credit,
            ..
        } => {
            let box_w = max_width_pt.map_or(cw, |m| m.min(cw)).max(40.0);
            if let Some(bytes) = decode_data_image(src)
                && let Some((idx, pw, ph)) = state.pdf.add_image_bytes(&bytes)
            {
                let (dw, dh) = fit_contain(pw, ph, box_w, 260.0);
                state.ensure_space(dh + 18.0);
                state
                    .current
                    .draw_image(idx, state.geom.margin_left, state.y, dw, dh);
                state.y += dh + 4.0;
            } else {
                state.ensure_space(36.0);
                state.current.stroke_rect(
                    state.geom.margin_left,
                    state.y,
                    box_w,
                    28.0,
                    BORDER,
                    0.75,
                );
                state.current.draw_text(
                    &mut state.pdf.fonts,
                    state.geom.margin_left + 8.0,
                    state.y + 8.0,
                    alt.as_deref().unwrap_or("Image"),
                    9.0,
                    false,
                    MUTED,
                );
                state.y += 32.0;
            }
            if let Some(c) = credit {
                state.current.draw_text(
                    &mut state.pdf.fonts,
                    state.geom.margin_left,
                    state.y,
                    c,
                    8.0,
                    false,
                    MUTED,
                );
                state.y += 12.0;
            }
            state.y += 4.0;
        }
        Block::Chart { .. } => {
            let png = crate::chart::render_chart(block)?;
            if let Some((idx, pw, ph)) = state.pdf.add_image_bytes(&png) {
                let (dw, dh) = fit_contain(pw, ph, cw, 250.0);
                state.ensure_space(dh + 10.0);
                state
                    .current
                    .draw_image(idx, state.geom.margin_left, state.y, dw, dh);
                state.y += dh + 10.0;
            }
        }
        Block::Diagram { .. }
        | Block::ChartSpec { .. }
        | Block::Formula { .. }
        | Block::BigNumber { .. }
        | Block::Cards { .. }
        | Block::Price { .. }
        | Block::Cta { .. } => {}
    }
    Ok(())
}
