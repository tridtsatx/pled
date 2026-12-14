//! Paper geometry and GOST 7.32 typography for `.docx` documents with a `PageSetup`.
//!
//! Ported from plexify `apps/converter/src/docx_paper.rs`.

use docx_rs::{
    AlignmentType, Docx, LineSpacing, LineSpacingType, PageMargin, Paragraph, RunFonts,
    SpecialIndentType, Style, StyleType,
};

use crate::ast::PageSetup;

const TWIPS_PER_PT: f32 = 20.0;
const EMU_PER_PT: f32 = 12_700.0;

const SHEET_MIN: f32 = 72.0;
const SHEET_MAX: f32 = 5040.0;
const MARGIN_MAX: f32 = 288.0;
const A4_W: f32 = 595.28;
const A4_H: f32 = 841.89;
const DEFAULT_MARGIN: f32 = 56.69;
const BODY_MIN: f32 = 4.0;
const BODY_MAX: f32 = 72.0;
const LINE_HEIGHT_MIN: f32 = 0.8;
const LINE_HEIGHT_MAX: f32 = 4.0;
const INDENT_MAX: f32 = 144.0;

const RUNNING_DISTANCE_TWIPS: i32 = 567;
const HEADING_GAP_TWIPS: u32 = 240;
const PIC_HEIGHT_SHARE: f32 = 0.9;

pub(crate) struct Paper {
    w: f32,
    h: f32,
    margins: [f32; 4],
    body_pt: f32,
    line_height: f32,
    font: Option<String>,
    first_line_twips: i32,
    justify: bool,
    gost: bool,
}

impl Paper {
    pub fn new(p: &PageSetup) -> Self {
        let num = |v: Option<f32>, lo: f32, hi: f32, default: f32| match v {
            Some(x) if x.is_finite() => x.clamp(lo, hi),
            _ => default,
        };
        let w = num(p.width_pt, SHEET_MIN, SHEET_MAX, A4_W);
        let h = num(p.height_pt, SHEET_MIN, SHEET_MAX, A4_H);
        let margin = |v| num(v, 0.0, MARGIN_MAX, DEFAULT_MARGIN);
        let font = p
            .font_family
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty() && f.len() <= 64)
            .map(str::to_owned);
        Self {
            w,
            h,
            margins: [
                margin(p.margin_top_pt),
                margin(p.margin_right_pt),
                margin(p.margin_bottom_pt),
                margin(p.margin_left_pt),
            ],
            body_pt: num(p.body_size_pt, BODY_MIN, BODY_MAX, 12.0),
            line_height: num(p.line_height, LINE_HEIGHT_MIN, LINE_HEIGHT_MAX, 1.0),
            font,
            first_line_twips: twips(num(p.first_line_indent_pt, 0.0, INDENT_MAX, 0.0)),
            justify: p.text_align.as_deref() == Some("justify"),
            gost: PageSetup::gost_numbering(Some(p)),
        }
    }

    pub fn apply(&self, d: Docx) -> Docx {
        let [top, right, bottom, left] = self.margins;
        let mut d = d
            .page_size(twips(self.w) as u32, twips(self.h) as u32)
            .page_margin(
                PageMargin::new()
                    .top(twips(top))
                    .right(twips(right))
                    .bottom(twips(bottom))
                    .left(twips(left))
                    .header(RUNNING_DISTANCE_TWIPS)
                    .footer(RUNNING_DISTANCE_TWIPS)
                    .gutter(0),
            )
            .default_size(self.half_points())
            .default_line_spacing(
                LineSpacing::new()
                    .line((self.line_height * 240.0).round() as i32)
                    .line_rule(LineSpacingType::Auto)
                    .before(0)
                    .after(0),
            );
        if let Some(f) = &self.font {
            d = d.default_fonts(RunFonts::new().ascii(f).hi_ansi(f).cs(f).east_asia(f));
        }
        d
    }

    pub fn half_points(&self) -> usize {
        (self.body_pt * 2.0).round() as usize
    }

    pub fn gost(&self) -> bool {
        self.gost
    }

    pub fn heading_style(&self, level: u8) -> Style {
        let name = format!("Heading{level}");
        Style::new(&name, StyleType::Paragraph)
            .name(format!("Heading {level}"))
            .size(self.half_points())
            .bold()
            .color("000000")
            .line_spacing(
                LineSpacing::new()
                    .before(HEADING_GAP_TWIPS)
                    .after(HEADING_GAP_TWIPS),
            )
            .outline_lvl(usize::from(level).saturating_sub(1).min(8))
    }

    pub fn heading(&self, p: Paragraph, text: &str) -> Paragraph {
        let p = p.keep_next(true);
        if is_structural(text) {
            p.align(AlignmentType::Center)
        } else {
            self.indented(p)
        }
    }

    pub fn body(&self, p: Paragraph) -> Paragraph {
        let p = if self.justify {
            p.align(AlignmentType::Both)
        } else {
            p
        };
        self.indented(p)
    }

    fn indented(&self, p: Paragraph) -> Paragraph {
        if self.first_line_twips > 0 {
            p.indent(
                None,
                Some(SpecialIndentType::FirstLine(self.first_line_twips)),
                None,
                None,
            )
        } else {
            p
        }
    }

    pub fn cell(&self, p: Paragraph) -> Paragraph {
        p.line_spacing(
            LineSpacing::new()
                .line(240)
                .line_rule(LineSpacingType::Auto),
        )
    }

    pub fn text_width_twips(&self) -> usize {
        let [_, right, _, left] = self.margins;
        twips((self.w - left - right).max(SHEET_MIN)) as usize
    }

    pub fn picture_box(&self) -> (u32, u32) {
        let [top, right, bottom, left] = self.margins;
        let w = (self.w - left - right).max(SHEET_MIN);
        let h = (self.h - top - bottom).max(SHEET_MIN) * PIC_HEIGHT_SHARE;
        ((w * EMU_PER_PT) as u32, (h * EMU_PER_PT) as u32)
    }
}

fn twips(pt: f32) -> i32 {
    (pt * TWIPS_PER_PT).round() as i32
}

pub(crate) fn is_structural(text: &str) -> bool {
    let mut letters = text.chars().filter(|c| c.is_alphabetic()).peekable();
    letters.peek().is_some() && letters.all(char::is_uppercase)
}
