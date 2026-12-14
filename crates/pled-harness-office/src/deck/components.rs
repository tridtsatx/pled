//! Cards, price, CTA, image, table, and furniture items split from `deck/blocks.rs`.

use crate::ast::{Card, Run};
use crate::frames::{Frame, ImageFrame, ShapeFrame, TableCellFrame, TableFrame, TextPara};

use super::blocks::{
    Item, RunBase, lh, media_item, para, paras_height, plain, round2, text_frame, text_item,
    to_runs,
};
use super::measure::wrap;
use super::style::{
    META_CREDIT, META_EYEBROW, META_EYEBROW_TRACKING, META_PRICE_LABEL, Palette, SPACE_BLOCK_GAP,
    SPACE_CARD_GAP, SPACE_CARD_PAD, SPACE_CARD_RADIUS, SPACE_RULE_H, SPACE_RULE_W, TIER_CARD_TEXT,
    TIER_CARD_TITLE, TIER_CTA, TIER_PRICE, TIER_SUBTITLE, TIER_TABLE, Tier, size_at,
};

fn card_columns(n: usize) -> usize {
    if n <= 3 {
        n.max(1)
    } else if n == 4 {
        2
    } else {
        3
    }
}

pub(crate) fn cards_item<'a>(cards: &'a [Card], pal: &'a Palette) -> Item<'a> {
    let cols = card_columns(cards.len());
    let rows = cards.len().div_ceil(cols);
    let content = move |c: &Card, s: f32| {
        let mut out = Vec::new();
        if let Some(title) = c.title.as_deref().filter(|t| !t.is_empty()) {
            let mut tb = RunBase::new(size_at(TIER_CARD_TITLE, s), &pal.accent);
            tb.bold = true;
            out.push(para(
                plain(title, &tb),
                lh(TIER_CARD_TITLE, s),
                None,
                0.0,
                0.0,
                None,
            ));
        }
        if !c.runs.is_empty() {
            let sb = if out.is_empty() { 0.0 } else { 8.0 * s };
            let rb = RunBase::new(size_at(TIER_CARD_TEXT, s), &pal.muted);
            out.push(para(
                to_runs(&c.runs, &rb),
                lh(TIER_CARD_TEXT, s),
                None,
                sb,
                0.0,
                None,
            ));
        }
        out
    };
    let card_h = move |s: f32, w: f32| {
        let gap = SPACE_CARD_GAP * s;
        let pad = SPACE_CARD_PAD * s.min(1.0);
        let cw = (w - gap * ((cols - 1) as f32)) / (cols as f32);
        let max_inner = cards
            .iter()
            .map(|c| paras_height(&content(c, s), cw - 2.0 * pad))
            .fold(0.0f32, f32::max);
        max_inner + 2.0 * pad
    };
    Item {
        gap: SPACE_BLOCK_GAP * 1.2,
        flex: None,
        height_fn: Box::new(move |s, w| {
            let gap = SPACE_CARD_GAP * s;
            (rows as f32) * card_h(s, w) + ((rows.saturating_sub(1)) as f32) * gap
        }),
        emit_fn: Box::new(move |x, y, w, _h, s| {
            let gap = SPACE_CARD_GAP * s;
            let pad = SPACE_CARD_PAD * s.min(1.0);
            let cw = (w - gap * ((cols - 1) as f32)) / (cols as f32);
            let ch = card_h(s, w);
            let mut frames = Vec::with_capacity(cards.len() * 2);
            for (i, c) in cards.iter().enumerate() {
                let cx = x + ((i % cols) as f32) * (cw + gap);
                let cy = y + ((i / cols) as f32) * (ch + gap);
                let paras = content(c, s);
                let ph = paras_height(&paras, cw - 2.0 * pad);
                frames.push(Frame::Shape(ShapeFrame {
                    x: round2(cx),
                    y: round2(cy),
                    w: round2(cw),
                    h: round2(ch),
                    fill: pal.surface.clone(),
                    opacity: None,
                    radius: SPACE_CARD_RADIUS,
                    gradient: None,
                    role: "card".into(),
                }));
                frames.push(text_frame(
                    cx + pad,
                    cy + pad,
                    cw - 2.0 * pad,
                    ph,
                    paras,
                    "card-text",
                ));
            }
            frames
        }),
    }
}

pub(crate) fn price_item<'a>(value: &'a str, label: Option<&'a str>, pal: &'a Palette) -> Item<'a> {
    text_item(
        move |s| {
            let mut out = Vec::new();
            if let Some(l) = label.filter(|l| !l.is_empty()) {
                let mut lb = RunBase::new(META_PRICE_LABEL, &pal.muted);
                lb.bold = true;
                lb.tracking = META_EYEBROW_TRACKING;
                out.push(para(
                    plain(&l.to_uppercase(), &lb),
                    META_PRICE_LABEL * 1.4,
                    None,
                    0.0,
                    0.0,
                    None,
                ));
            }
            let sb = if out.is_empty() { 0.0 } else { 4.0 };
            let mut vb = RunBase::new(size_at(TIER_PRICE, s), &pal.ink);
            vb.bold = true;
            out.push(para(
                plain(value, &vb),
                lh(TIER_PRICE, s),
                None,
                sb,
                0.0,
                None,
            ));
            out
        },
        "price",
        SPACE_BLOCK_GAP,
    )
}

pub(crate) fn cta_item<'a>(text: &'a str, pal: &'a Palette) -> Item<'a> {
    let geom = move |s: f32, w: f32| {
        let sz = size_at(TIER_CTA, s);
        let pad_x = sz * 1.4;
        let pad_y = sz * 0.75;
        let mut base = RunBase::new(sz, &pal.on_accent);
        base.bold = true;
        let runs = plain(text, &base);
        let (_, widest) = wrap(&runs, w - 2.0 * pad_x);
        let inner = (w - 2.0 * pad_x).min(widest);
        let paras = vec![para(runs, lh(TIER_CTA, s), Some("center"), 0.0, 0.0, None)];
        let th = paras_height(&paras, inner + 1.0);
        (
            paras,
            inner,
            th,
            inner + 2.0 * pad_x,
            th + 2.0 * pad_y,
            pad_x,
            pad_y,
        )
    };
    Item {
        gap: SPACE_BLOCK_GAP * 1.4,
        flex: None,
        height_fn: Box::new(move |s, w| geom(s, w).4),
        emit_fn: Box::new(move |x, y, w, _h, s| {
            let (paras, inner, th, bw, bh, pad_x, pad_y) = geom(s, w);
            vec![
                Frame::Shape(ShapeFrame {
                    x: round2(x),
                    y: round2(y),
                    w: round2(bw),
                    h: round2(bh),
                    fill: pal.accent.clone(),
                    opacity: None,
                    radius: round2((bh / 2.0).min(28.0)),
                    gradient: None,
                    role: "cta".into(),
                }),
                text_frame(x + pad_x, y + pad_y, inner + 1.0, th, paras, "cta-text"),
            ]
        }),
    }
}

pub(crate) fn image_item<'a>(
    src: &'a str,
    fit: &'a str,
    alt: Option<&'a str>,
    credit: Option<&'a str>,
    pal: &'a Palette,
) -> Item<'a> {
    let credit_h = if credit.is_some() {
        META_CREDIT * 1.6
    } else {
        0.0
    };
    media_item(
        move |x, y, w, h| {
            let mut frames = vec![image_frame(
                src,
                fit,
                alt,
                x,
                y,
                w,
                h - credit_h,
                "image",
                10.0,
            )];
            if let Some(c) = credit {
                let base = RunBase::new(META_CREDIT, &pal.muted);
                frames.push(text_frame(
                    x,
                    y + h - credit_h + 3.0,
                    w,
                    META_CREDIT * 1.3,
                    vec![para(
                        plain(c, &base),
                        META_CREDIT * 1.3,
                        None,
                        0.0,
                        0.0,
                        None,
                    )],
                    "credit",
                ));
            }
            frames
        },
        120.0 + credit_h,
        f32::INFINITY,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn image_frame(
    src: &str,
    fit: &str,
    alt: Option<&str>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    role: &str,
    radius: f32,
) -> Frame {
    Frame::Image(ImageFrame {
        x: round2(x),
        y: round2(y),
        w: round2(w),
        h: round2(h),
        src: src.to_string(),
        fit: fit.to_string(),
        alt: alt.map(str::to_string),
        radius,
        role: role.to_string(),
        src_width: None,
        src_height: None,
    })
}

pub(crate) fn table_item<'a>(rows: &'a [Vec<Vec<Run>>], pal: &'a Palette) -> Item<'a> {
    let padding = 8.0f32;
    let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let cell_paras = move |s: f32, ri: usize, ci: usize| {
        let runs = rows
            .get(ri)
            .and_then(|r| r.get(ci))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let sz = size_at(TIER_TABLE, s);
        let is_header = ri == 0;
        let mut base = RunBase::new(sz, if is_header { &pal.header_ink } else { &pal.ink });
        base.bold = is_header;
        vec![para(
            to_runs(runs, &base),
            sz * TIER_TABLE.lh,
            None,
            0.0,
            0.0,
            None,
        )]
    };
    let grid = move |s: f32, w: f32| {
        let cw = w / (cols as f32);
        let heights: Vec<f32> = (0..rows.len())
            .map(|ri| {
                let tallest = (0..cols)
                    .map(|ci| paras_height(&cell_paras(s, ri, ci), cw - 2.0 * padding))
                    .fold(0.0f32, f32::max);
                tallest + 2.0 * padding
            })
            .collect();
        (cw, heights)
    };
    Item {
        gap: SPACE_BLOCK_GAP,
        flex: None,
        height_fn: Box::new(move |s, w| grid(s, w).1.into_iter().sum()),
        emit_fn: Box::new(move |x, y, w, _h, s| {
            let (cw, heights) = grid(s, w);
            let col_widths = vec![round2(cw); cols];
            let total_h: f32 = heights.iter().sum();
            let row_heights = heights.iter().map(|&h| round2(h)).collect();
            let table_rows = (0..rows.len())
                .map(|ri| {
                    (0..cols)
                        .map(|ci| TableCellFrame {
                            paras: cell_paras(s, ri, ci),
                            fill: if ri == 0 {
                                pal.header_fill.clone()
                            } else {
                                pal.surface.clone()
                            },
                        })
                        .collect()
                })
                .collect();
            vec![Frame::Table(TableFrame {
                x: round2(x),
                y: round2(y),
                w: round2(cw * (cols as f32)),
                h: round2(total_h),
                col_widths,
                row_heights,
                rows: table_rows,
                border: pal.border.clone(),
                padding,
                role: "table".into(),
            })]
        }),
    }
}

pub(crate) fn eyebrow_item<'a>(text: &'a str, pal: &'a Palette) -> Item<'a> {
    let rule = 26.0f32;
    let gap_x = 12.0f32;
    let line_h = META_EYEBROW * 1.35;
    let upper = text.to_uppercase();
    let make = std::rc::Rc::new(move || -> Vec<TextPara> {
        let mut base = RunBase::new(META_EYEBROW, &pal.accent);
        base.bold = true;
        base.tracking = META_EYEBROW_TRACKING;
        vec![para(plain(&upper, &base), line_h, None, 0.0, 0.0, None)]
    });
    let make_h = make.clone();
    Item {
        gap: 0.0,
        flex: None,
        height_fn: Box::new(move |_s, w| paras_height(&make_h(), w - rule - gap_x)),
        emit_fn: Box::new(move |x, y, w, _h, _s| {
            let p = make();
            let h = paras_height(&p, w - rule - gap_x);
            vec![
                Frame::Shape(ShapeFrame {
                    x: round2(x),
                    y: round2(y + line_h / 2.0 - 1.0),
                    w: rule,
                    h: 2.5,
                    fill: pal.accent.clone(),
                    opacity: None,
                    radius: 0.0,
                    gradient: None,
                    role: "eyebrow-rule".into(),
                }),
                text_frame(x + rule + gap_x, y, w - rule - gap_x, h, p, "eyebrow"),
            ]
        }),
    }
}

pub(crate) fn title_item<'a>(runs: &'a [Run], t: Tier, pal: &'a Palette, gap: f32) -> Item<'a> {
    text_item(
        move |s| {
            let mut base = RunBase::new(size_at(t, s), &pal.ink);
            base.bold = true;
            vec![para(to_runs(runs, &base), lh(t, s), None, 0.0, 0.0, None)]
        },
        "title",
        gap,
    )
}

pub(crate) fn subtitle_item<'a>(runs: &'a [Run], pal: &'a Palette, gap: f32) -> Item<'a> {
    text_item(
        move |s| {
            let base = RunBase::new(size_at(TIER_SUBTITLE, s), &pal.muted);
            vec![para(
                to_runs(runs, &base),
                lh(TIER_SUBTITLE, s),
                None,
                0.0,
                0.0,
                None,
            )]
        },
        "subtitle",
        gap,
    )
}

pub(crate) fn rule_item<'a>(pal: &'a Palette, gap: f32) -> Item<'a> {
    Item {
        gap,
        flex: None,
        height_fn: Box::new(|_s, _w| SPACE_RULE_H),
        emit_fn: Box::new(move |x, y, _w, _h, _s| {
            vec![Frame::Shape(ShapeFrame {
                x: round2(x),
                y: round2(y),
                w: SPACE_RULE_W,
                h: SPACE_RULE_H,
                fill: pal.accent.clone(),
                opacity: None,
                radius: 0.0,
                gradient: None,
                role: "rule".into(),
            })]
        }),
    }
}
