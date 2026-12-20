//! Individual slide layout implementations split from `deck/mod.rs`.

use crate::ast::{Block, Run, Slide};
use crate::frames::{
    Frame, Gradient, GradientStop, STAGE_H, STAGE_W, ShapeFrame, TextPara, TextRun,
};
use crate::theme::ResolvedTheme;

use super::blocks::{Item, RunBase, block_items, para, paras_height, plain, round2, text_frame};
use super::components::{eyebrow_item, image_frame, rule_item, subtitle_item, title_item};
use super::measure::text_width;
use super::style::{
    META_CREDIT, Palette, SLIDE_FONT, SPACE_BLOCK_GAP, SPACE_EYEBROW_GAP, SPACE_MARGIN_TOP,
    SPACE_MARGIN_X, SPACE_SPLIT_IMAGE_W, SPACE_SPLIT_PAD_X, SPACE_TITLE_GAP, TIER_CAPTION,
    TIER_HERO_TITLE, TIER_QUOTE, TIER_TITLE, Tier, photo_palette,
};
use super::{CONTENT, Region, SlideLayoutResult, SplitSide, columns_item, fitted, header_and_body};

fn credit_tab(text: &str, x: f32, bottom: f32, max_w: f32) -> Vec<Frame> {
    let size = META_CREDIT;
    let lh_val = size * 1.3;
    let base = RunBase::new(size, "#f3f4f6");
    let runs = plain(text, &base);
    let tw = (max_w - 16.0).min(text_width(text, size, false, SLIDE_FONT, 0.0) * 1.03 + 2.0);
    let h = lh_val + 8.0;
    vec![
        Frame::Shape(ShapeFrame {
            x: round2(x),
            y: round2(bottom - h),
            w: round2(tw + 16.0),
            h: round2(h),
            fill: "#000000".into(),
            opacity: Some(0.55),
            radius: 4.0,
            gradient: None,
            role: "credit-tab".into(),
        }),
        text_frame(
            x + 8.0,
            bottom - h + 4.0,
            tw,
            lh_val,
            vec![para(runs, lh_val, None, 0.0, 0.0, None)],
            "credit",
        ),
    ]
}

fn header_items<'a>(slide: &'a Slide, pal: &'a Palette, t: Tier) -> Vec<Item<'a>> {
    let mut items = Vec::new();
    if let Some(eyebrow) = slide.eyebrow.as_deref().filter(|e| !e.is_empty()) {
        items.push(eyebrow_item(eyebrow, pal));
    }
    if let Some(title) = slide.title.as_deref().filter(|t| !t.is_empty()) {
        items.push(title_item(title, t, pal, SPACE_EYEBROW_GAP));
    }
    items
}

fn headed_stack<'a>(
    slide: &'a Slide,
    body: &'a [Block],
    pal: &'a Palette,
    t: Tier,
) -> Vec<Item<'a>> {
    let has_lead = matches!(body.first(), Some(Block::BigNumber { .. }));
    let lead = if has_lead {
        block_items(&body[..1], pal, false)
    } else {
        Vec::new()
    };
    let rest = if has_lead {
        block_items(&body[1..], pal, false)
    } else {
        block_items(body, pal, false)
    };
    let mut items = Vec::new();
    if let Some(eyebrow) = slide.eyebrow.as_deref().filter(|e| !e.is_empty()) {
        items.push(eyebrow_item(eyebrow, pal));
    }
    for mut it in lead {
        it.gap = if items.is_empty() {
            0.0
        } else {
            SPACE_EYEBROW_GAP
        };
        items.push(it);
    }
    if let Some(title) = slide.title.as_deref().filter(|t| !t.is_empty()) {
        let gap = if items.is_empty() {
            0.0
        } else if has_lead {
            SPACE_BLOCK_GAP
        } else {
            SPACE_EYEBROW_GAP
        };
        items.push(title_item(title, t, pal, gap));
    }
    for (i, mut it) in rest.into_iter().enumerate() {
        if i == 0 && !items.is_empty() {
            it.gap = SPACE_TITLE_GAP;
        }
        items.push(it);
    }
    items
}

pub(crate) fn content_layout(slide: &Slide, pal: &Palette, big_stats: bool) -> SlideLayoutResult {
    let body_slice = slide.body.as_deref().unwrap_or(&[]);
    if !big_stats && matches!(body_slice.first(), Some(Block::BigNumber { .. })) {
        let items = headed_stack(slide, body_slice, pal, TIER_TITLE);
        return fitted(&items, CONTENT, 0.0);
    }
    let mut body = block_items(body_slice, pal, big_stats);
    if let Some(first) = body.first_mut() {
        first.gap = SPACE_TITLE_GAP;
    }
    header_and_body(
        header_items(slide, pal, TIER_TITLE),
        body,
        CONTENT,
        if big_stats { 0.45 } else { 0.35 },
    )
}

pub(crate) fn two_column_layout(slide: &Slide, pal: &Palette) -> SlideLayoutResult {
    let left = slide
        .columns
        .as_deref()
        .and_then(|c| c.first())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let right = slide
        .columns
        .as_deref()
        .and_then(|c| c.get(1))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let cols = columns_item(
        block_items(left, pal, false),
        block_items(right, pal, false),
        SPACE_TITLE_GAP,
    );
    header_and_body(
        header_items(slide, pal, TIER_TITLE),
        vec![cols],
        CONTENT,
        0.35,
    )
}

pub(crate) fn split_layout(
    slide: &Slide,
    pal: &Palette,
    side: SplitSide,
    img_idx: usize,
) -> (SlideLayoutResult, f32, f32) {
    let body_slice = slide.body.as_deref().unwrap_or(&[]);
    let Block::Image {
        src,
        fit,
        alt,
        credit,
        ..
    } = &body_slice[img_idx]
    else {
        return (
            SlideLayoutResult {
                frames: Vec::new(),
                overflow: false,
            },
            SPACE_MARGIN_X,
            CONTENT.w,
        );
    };
    let img_x = match side {
        SplitSide::Left => 0.0,
        SplitSide::Right => STAGE_W - SPACE_SPLIT_IMAGE_W,
    };
    let mut frames = vec![image_frame(
        src,
        fit.as_deref().unwrap_or("cover"),
        alt.as_deref(),
        img_x,
        0.0,
        SPACE_SPLIT_IMAGE_W,
        STAGE_H,
        "photo",
        0.0,
    )];
    if let Some(c) = credit.as_deref().filter(|c| !c.is_empty()) {
        frames.extend(credit_tab(
            c,
            img_x + 16.0,
            STAGE_H - 16.0,
            SPACE_SPLIT_IMAGE_W - 32.0,
        ));
    }
    let text_x = match side {
        SplitSide::Left => SPACE_SPLIT_IMAGE_W + SPACE_SPLIT_PAD_X,
        SplitSide::Right => SPACE_SPLIT_PAD_X,
    };
    let text_w = STAGE_W - SPACE_SPLIT_IMAGE_W - 2.0 * SPACE_SPLIT_PAD_X;
    let remaining: Vec<Block> = body_slice
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != img_idx)
        .map(|(_, b)| b.clone())
        .collect();
    let region = Region {
        x: text_x,
        y: SPACE_MARGIN_TOP,
        w: text_w,
        h: CONTENT.h,
    };
    let items = headed_stack(slide, &remaining, pal, TIER_TITLE);
    let r = fitted(&items, region, 0.42);
    frames.extend(r.frames);
    (
        SlideLayoutResult {
            frames,
            overflow: r.overflow,
        },
        text_x,
        text_w,
    )
}

pub(crate) fn hero_layout(
    slide: &Slide,
    theme: &ResolvedTheme,
    img_idx: usize,
) -> SlideLayoutResult {
    let body_slice = slide.body.as_deref().unwrap_or(&[]);
    let Block::Image {
        src,
        fit,
        alt,
        credit,
        ..
    } = &body_slice[img_idx]
    else {
        return SlideLayoutResult {
            frames: Vec::new(),
            overflow: false,
        };
    };
    let pal = photo_palette(theme);
    let bg_fill = if slide.background.is_none() {
        theme
            .overrides
            .as_ref()
            .and_then(|o| o.bg.as_ref())
            .map(|c| c.to_ascii_lowercase())
            .unwrap_or_else(|| "#000000".into())
    } else {
        "#000000".into()
    };
    let mut frames = vec![
        Frame::Shape(ShapeFrame {
            x: 0.0,
            y: 0.0,
            w: STAGE_W,
            h: STAGE_H,
            fill: bg_fill,
            opacity: None,
            radius: 0.0,
            gradient: None,
            role: "background".into(),
        }),
        image_frame(
            src,
            fit.as_deref().unwrap_or("cover"),
            alt.as_deref(),
            0.0,
            0.0,
            STAGE_W,
            STAGE_H,
            "photo",
            0.0,
        ),
        Frame::Shape(ShapeFrame {
            x: 0.0,
            y: 0.0,
            w: STAGE_W,
            h: STAGE_H,
            fill: "#000000".into(),
            opacity: None,
            radius: 0.0,
            gradient: Some(Gradient {
                angle: 180.0,
                stops: vec![
                    GradientStop {
                        at: 0.0,
                        color: "#000000".into(),
                        opacity: 0.12,
                    },
                    GradientStop {
                        at: 0.45,
                        color: "#000000".into(),
                        opacity: 0.28,
                    },
                    GradientStop {
                        at: 1.0,
                        color: "#000000".into(),
                        opacity: 0.82,
                    },
                ],
            }),
            role: "scrim".into(),
        }),
    ];

    let remaining: Vec<Block> = body_slice
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != img_idx)
        .map(|(_, b)| b.clone())
        .collect();
    let mut items = Vec::new();
    if let Some(eyebrow) = slide.eyebrow.as_deref().filter(|e| !e.is_empty()) {
        items.push(eyebrow_item(eyebrow, &pal));
    }
    if let Some(title) = slide.title.as_deref().filter(|t| !t.is_empty()) {
        items.push(title_item(title, TIER_HERO_TITLE, &pal, SPACE_EYEBROW_GAP));
    }
    if let Some(sub) = slide.subtitle.as_deref().filter(|s| !s.is_empty()) {
        items.push(subtitle_item(sub, &pal, 12.0));
    }
    for (i, mut it) in block_items(&remaining, &pal, false).into_iter().enumerate() {
        if i == 0 && !items.is_empty() {
            it.gap = SPACE_TITLE_GAP;
        }
        items.push(it);
    }
    let region = Region {
        x: SPACE_MARGIN_X,
        y: SPACE_MARGIN_TOP,
        w: 620.0,
        h: STAGE_H - SPACE_MARGIN_TOP - 60.0,
    };
    let r = fitted(&items, region, 1.0);
    frames.extend(r.frames);

    if let Some(c) = credit.as_deref().filter(|c| !c.is_empty()) {
        let size = META_CREDIT;
        let w = 360.0f32.min(text_width(c, size, false, SLIDE_FONT, 0.0) * 1.03 + 2.0);
        let base = RunBase::new(size, "#d1d5db");
        frames.push(text_frame(
            STAGE_W - SPACE_MARGIN_X - w,
            STAGE_H - 30.0,
            w,
            size * 1.3,
            vec![para(
                plain(c, &base),
                size * 1.3,
                Some("right"),
                0.0,
                0.0,
                None,
            )],
            "credit",
        ));
    }
    SlideLayoutResult {
        frames,
        overflow: r.overflow,
    }
}

pub(crate) fn cover_layout(slide: &Slide, pal: &Palette, t: Tier) -> SlideLayoutResult {
    let mut items = header_items(slide, pal, t);
    let has_sub = slide.subtitle.as_deref().is_some_and(|s| !s.is_empty());
    if !items.is_empty() && has_sub {
        items.push(rule_item(pal, 22.0));
    }
    if let Some(sub) = slide.subtitle.as_deref().filter(|s| !s.is_empty()) {
        let gap = if items.is_empty() { 0.0 } else { 20.0 };
        items.push(subtitle_item(sub, pal, gap));
    }
    let body_slice = slide.body.as_deref().unwrap_or(&[]);
    for (i, mut it) in block_items(body_slice, pal, false).into_iter().enumerate() {
        if i == 0 && !items.is_empty() {
            it.gap = SPACE_TITLE_GAP;
        }
        items.push(it);
    }
    fitted(
        &items,
        Region {
            x: SPACE_MARGIN_X,
            y: SPACE_MARGIN_TOP,
            w: 780.0,
            h: CONTENT.h,
        },
        0.45,
    )
}

fn quote_paras(runs: &[Run], author: Option<&str>, pal: &Palette, s: f32) -> Vec<TextPara> {
    let size = (TIER_QUOTE.base * s).clamp(TIER_QUOTE.min, TIER_QUOTE.max);
    let text_runs: Vec<TextRun> = runs
        .iter()
        .filter(|r| !r.text.is_empty())
        .map(|r| TextRun {
            text: r.text.clone(),
            size,
            color: pal.ink.clone(),
            font: SLIDE_FONT.into(),
            bold: r.style.bold.unwrap_or(false),
            italic: r.style.italic.unwrap_or(false),
            underline: false,
            sup: false,
            tracking: 0.0,
        })
        .collect();
    let mut paras = vec![para(text_runs, size * TIER_QUOTE.lh, None, 0.0, 0.0, None)];
    if let Some(a) = author.filter(|a| !a.is_empty()) {
        let cs = (18.0 * s).clamp(TIER_CAPTION.min, TIER_CAPTION.max * 1.2);
        let base = RunBase::new(cs, &pal.muted);
        paras.push(para(
            plain(&format!("— {a}"), &base),
            cs * 1.3,
            None,
            20.0 * s,
            0.0,
            None,
        ));
    }
    paras
}

pub(crate) fn quote_layout(slide: &Slide, pal: &Palette) -> SlideLayoutResult {
    let found = slide.body.as_deref().and_then(|blocks| {
        blocks.iter().find_map(|b| match b {
            Block::Quote { runs, author } => Some((runs.as_slice(), author.as_deref())),
            Block::Heading { .. }
            | Block::Paragraph { .. }
            | Block::List { .. }
            | Block::Toc { .. }
            | Block::Figures { .. }
            | Block::PageBreak
            | Block::Table { .. }
            | Block::Image { .. }
            | Block::Chart { .. }
            | Block::Diagram { .. }
            | Block::ChartSpec { .. }
            | Block::Formula { .. }
            | Block::Stat { .. }
            | Block::BigNumber { .. }
            | Block::Cards { .. }
            | Block::Price { .. }
            | Block::Cta { .. } => None,
        })
    });
    let Some((runs, author)) = found else {
        return SlideLayoutResult {
            frames: Vec::new(),
            overflow: false,
        };
    };
    let mark_size = 120.0f32;
    let items = vec![
        Item {
            gap: 0.0,
            flex: None,
            height_fn: Box::new(move |_s, _w| mark_size * 0.62),
            emit_fn: Box::new(move |x, y, w, _h, _s| {
                let mut base = RunBase::new(mark_size, &pal.accent);
                base.bold = true;
                vec![text_frame(
                    x - 4.0,
                    y,
                    w,
                    mark_size * 0.62,
                    vec![para(
                        plain("“", &base),
                        mark_size * 0.62,
                        None,
                        0.0,
                        0.0,
                        None,
                    )],
                    "quote-mark",
                )]
            }),
        },
        Item {
            gap: 0.0,
            flex: None,
            height_fn: Box::new(move |s, w| paras_height(&quote_paras(runs, author, pal, s), w)),
            emit_fn: Box::new(move |x, y, w, _h, s| {
                let paras = quote_paras(runs, author, pal, s);
                let h = paras_height(&paras, w);
                vec![text_frame(x, y, w, h, paras, "quote")]
            }),
        },
    ];
    fitted(
        &items,
        Region {
            x: 96.0,
            y: SPACE_MARGIN_TOP,
            w: STAGE_W - 192.0,
            h: CONTENT.h,
        },
        0.45,
    )
}
