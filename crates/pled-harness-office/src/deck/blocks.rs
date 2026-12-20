//! Slide blocks as measurable, placeable items: text, lists, quotes, stats, big-number, media.
//!
//! Ported from plexify `packages/docs-engine/src/deck/blocks.ts`.

use crate::ast::{Block, Run};
use crate::frames::{
    ChartColors, ChartFrame, FigureFrame, Frame, MarkerKind, ShapeFrame, TextFrame, TextMarker,
    TextPara, TextRun,
};

use super::components::{cards_item, cta_item, image_item, price_item, table_item};
use super::measure::{text_width, wrap};
use super::style::{
    MONO_FONT, Palette, SLIDE_FONT, SPACE_BLOCK_GAP, SPACE_LIST_ITEM_GAP, SPACE_RULE_H,
    SPACE_RULE_W, TIER_BIG_NUMBER, TIER_BODY, TIER_CAPTION, TIER_H1, TIER_H2, TIER_H3,
    TIER_QUOTE_INLINE, TIER_STAT_VALUE, TIER_STAT_VALUE_BIG, Tier, hex_color, size_at,
};

const BULLET_GLYPHS: [&str; 3] = ["•", "◦", "▪"];

pub(crate) struct FlexSpec {
    pub max: f32,
}

type HeightFn<'a> = Box<dyn Fn(f32, f32) -> f32 + 'a>;
type EmitFn<'a> = Box<dyn Fn(f32, f32, f32, f32, f32) -> Vec<Frame> + 'a>;

pub(crate) struct Item<'a> {
    pub height_fn: HeightFn<'a>,
    pub emit_fn: EmitFn<'a>,
    pub gap: f32,
    pub flex: Option<FlexSpec>,
}

impl<'a> Item<'a> {
    pub fn height(&self, s: f32, w: f32) -> f32 {
        (self.height_fn)(s, w)
    }

    pub fn emit(&self, x: f32, y: f32, w: f32, h: f32, s: f32) -> Vec<Frame> {
        (self.emit_fn)(x, y, w, h, s)
    }
}

#[derive(Clone)]
pub(crate) struct RunBase<'a> {
    pub size: f32,
    pub color: &'a str,
    pub bold: bool,
    pub italic: bool,
    pub font: &'a str,
    pub tracking: f32,
}

impl<'a> RunBase<'a> {
    pub fn new(size: f32, color: &'a str) -> Self {
        Self {
            size,
            color,
            bold: false,
            italic: false,
            font: SLIDE_FONT,
            tracking: 0.0,
        }
    }
}

pub(crate) fn to_runs(runs: &[Run], base: &RunBase<'_>) -> Vec<TextRun> {
    runs.iter()
        .filter(|r| !r.text.is_empty())
        .map(|r| {
            let st = &r.style;
            let font = if st.mono.unwrap_or(false) {
                MONO_FONT.to_string()
            } else {
                st.font.clone().unwrap_or_else(|| base.font.to_string())
            };
            TextRun {
                text: r.text.clone(),
                size: st.size.unwrap_or(base.size),
                color: hex_color(st.color.as_deref()).unwrap_or_else(|| base.color.to_string()),
                font,
                bold: st.bold.unwrap_or(false) || base.bold,
                italic: st.italic.unwrap_or(false) || base.italic,
                underline: st.underline.unwrap_or(false),
                sup: st.sup.unwrap_or(false),
                tracking: base.tracking,
            }
        })
        .collect()
}

pub(crate) fn plain(text: &str, base: &RunBase<'_>) -> Vec<TextRun> {
    if text.is_empty() {
        return Vec::new();
    }
    vec![TextRun {
        text: text.to_string(),
        size: base.size,
        color: base.color.to_string(),
        font: base.font.to_string(),
        bold: base.bold,
        italic: base.italic,
        underline: false,
        sup: false,
        tracking: base.tracking,
    }]
}

pub(crate) fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

pub(crate) fn para(
    runs: Vec<TextRun>,
    line_height: f32,
    align: Option<&str>,
    space_before: f32,
    indent: f32,
    marker: Option<TextMarker>,
) -> TextPara {
    TextPara {
        runs,
        align: align.filter(|&a| a != "left").map(str::to_string),
        line_height: round2(line_height),
        space_before: round2(space_before),
        indent: round2(indent),
        marker: marker.map(|mut m| {
            m.hang = round2(m.hang);
            m
        }),
    }
}

pub(crate) fn paras_height(paras: &[TextPara], w: f32) -> f32 {
    paras
        .iter()
        .map(|p| p.space_before + (wrap(&p.runs, w - p.indent).0 as f32) * p.line_height)
        .sum()
}

pub(crate) fn text_frame(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    paras: Vec<TextPara>,
    role: &str,
) -> Frame {
    Frame::Text(TextFrame {
        x: round2(x),
        y: round2(y),
        w: round2(w),
        h: round2(h),
        paras,
        anchor: None,
        role: role.to_string(),
    })
}

pub(crate) fn text_item<'a, F>(make: F, role: &'static str, gap: f32) -> Item<'a>
where
    F: Fn(f32) -> Vec<TextPara> + 'a,
{
    let make = std::rc::Rc::new(make);
    let make_h = make.clone();
    Item {
        gap,
        flex: None,
        height_fn: Box::new(move |s, w| paras_height(&make_h(s), w)),
        emit_fn: Box::new(move |x, y, w, _h, s| {
            let paras = make(s);
            let h = paras_height(&paras, w);
            vec![text_frame(x, y, w, h, paras, role)]
        }),
    }
}

pub(crate) fn media_item<'a, F>(emit: F, min: f32, max: f32) -> Item<'a>
where
    F: Fn(f32, f32, f32, f32) -> Vec<Frame> + 'a,
{
    Item {
        gap: SPACE_BLOCK_GAP,
        flex: Some(FlexSpec { max }),
        height_fn: Box::new(move |_s, _w| min),
        emit_fn: Box::new(move |x, y, w, h, _s| emit(x, y, w, h)),
    }
}

pub(crate) fn lh(t: Tier, s: f32) -> f32 {
    size_at(t, s) * t.lh
}

pub(crate) fn block_items<'a>(
    blocks: &'a [Block],
    pal: &'a Palette,
    big_stats: bool,
) -> Vec<Item<'a>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < blocks.len() {
        if matches!(blocks[i], Block::Stat { .. }) {
            let start = i;
            while i < blocks.len() && matches!(blocks[i], Block::Stat { .. }) {
                i += 1;
            }
            out.push(stats_row(&blocks[start..i], pal, big_stats));
            continue;
        }
        if let Some(mut item) = block_item(&blocks[i], pal) {
            if i > 0 {
                match &blocks[i - 1] {
                    Block::Heading { .. } => item.gap = SPACE_BLOCK_GAP / 2.0,
                    Block::Stat { .. } => item.gap = SPACE_BLOCK_GAP * 1.6,
                    Block::Paragraph { .. }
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
                    | Block::Quote { .. }
                    | Block::BigNumber { .. }
                    | Block::Cards { .. }
                    | Block::Price { .. }
                    | Block::Cta { .. } => {}
                }
            }
            out.push(item);
        }
        i += 1;
    }
    out
}

fn block_item<'a>(block: &'a Block, pal: &'a Palette) -> Option<Item<'a>> {
    match block {
        Block::Paragraph { align, runs } => Some(text_item(
            move |s| {
                let base = RunBase::new(size_at(TIER_BODY, s), &pal.ink);
                vec![para(
                    to_runs(runs, &base),
                    lh(TIER_BODY, s),
                    align.as_deref(),
                    0.0,
                    0.0,
                    None,
                )]
            },
            "body",
            SPACE_BLOCK_GAP,
        )),
        Block::Heading { level, runs } => {
            let t = match level {
                1 => TIER_H1,
                2 => TIER_H2,
                _ => TIER_H3,
            };
            Some(text_item(
                move |s| {
                    let mut base = RunBase::new(size_at(t, s), &pal.ink);
                    base.bold = true;
                    vec![para(to_runs(runs, &base), lh(t, s), None, 0.0, 0.0, None)]
                },
                "heading",
                SPACE_BLOCK_GAP,
            ))
        }
        Block::List { .. } => Some(text_item(
            move |s| list_paras(block, pal, s),
            "list",
            SPACE_BLOCK_GAP,
        )),
        Block::Quote { runs, author } => Some(quote_item(runs, author.as_deref(), pal)),
        Block::BigNumber { value, label } => Some(big_number_item(value, label.as_deref(), pal)),
        Block::Cards { cards } => Some(cards_item(cards, pal)),
        Block::Price { value, label } => Some(price_item(value, label.as_deref(), pal)),
        Block::Cta { text } => Some(cta_item(text, pal)),
        Block::Table { rows } => Some(table_item(rows, pal)),
        Block::Image {
            src,
            fit,
            alt,
            credit,
            ..
        } => Some(image_item(
            src,
            fit.as_deref().unwrap_or("cover"),
            alt.as_deref(),
            credit.as_deref(),
            pal,
        )),
        Block::Chart { .. } => {
            let colors = ChartColors {
                series: vec![
                    pal.accent.clone(),
                    pal.accent2.clone(),
                    "#94a3b8".into(),
                    "#f472b6".into(),
                    "#34d399".into(),
                ],
                ink: pal.ink.clone(),
                muted: pal.muted.clone(),
                surface: pal.surface.clone(),
            };
            Some(media_item(
                move |x, y, w, h| {
                    vec![Frame::Chart(ChartFrame {
                        x: round2(x),
                        y: round2(y),
                        w: round2(w),
                        h: round2(h),
                        chart: block.clone(),
                        colors: Some(colors.clone()),
                        role: "chart".into(),
                    })]
                },
                160.0,
                f32::INFINITY,
            ))
        }
        Block::Diagram { .. } | Block::ChartSpec { .. } => Some(media_item(
            move |x, y, w, h| {
                vec![Frame::Figure(FigureFrame {
                    x: round2(x),
                    y: round2(y),
                    w: round2(w),
                    h: round2(h),
                    block: block.clone(),
                    role: "figure".into(),
                })]
            },
            140.0,
            f32::INFINITY,
        )),
        Block::Formula { .. } => Some(media_item(
            move |x, y, w, h| {
                vec![Frame::Figure(FigureFrame {
                    x: round2(x),
                    y: round2(y),
                    w: round2(w),
                    h: round2(h),
                    block: block.clone(),
                    role: "formula".into(),
                })]
            },
            60.0,
            140.0,
        )),
        Block::Stat { .. } => Some(stats_row(std::slice::from_ref(block), pal, false)),
        Block::Toc { .. } | Block::Figures { .. } | Block::PageBreak => None,
    }
}

fn list_paras(list: &Block, pal: &Palette, s: f32) -> Vec<TextPara> {
    let size = size_at(TIER_BODY, s);
    let mut out = Vec::new();
    walk_list(list, pal, size, 0, "", 0.0, &mut out);
    out
}

fn walk_list(
    block: &Block,
    pal: &Palette,
    size: f32,
    depth: usize,
    prefix: &str,
    outer: f32,
    out: &mut Vec<TextPara>,
) {
    let Block::List {
        items,
        ordered,
        sublists,
    } = block
    else {
        return;
    };
    let ordered = ordered.unwrap_or(false);
    let markers: Vec<(String, String)> = (0..items.len())
        .map(|i| {
            if ordered {
                let m = format!("{prefix}{}.", i + 1);
                (m.clone(), m)
            } else {
                let g = BULLET_GLYPHS[depth.min(BULLET_GLYPHS.len() - 1)];
                (g.to_string(), String::new())
            }
        })
        .collect();

    let hang = if ordered {
        let widest = markers
            .iter()
            .map(|(m, _)| text_width(m, size, false, SLIDE_FONT, 0.0))
            .fold(0.0f32, f32::max);
        widest + size * 0.45
    } else {
        size * 1.05
    };
    let indent = outer + hang;
    let base = RunBase::new(size, &pal.ink);

    for (i, runs) in items.iter().enumerate() {
        let (marker_text, child_prefix) = &markers[i];
        if !runs.is_empty() {
            let space_before = if out.is_empty() {
                0.0
            } else {
                size * SPACE_LIST_ITEM_GAP
            };
            out.push(para(
                to_runs(runs, &base),
                size * TIER_BODY.lh,
                None,
                space_before,
                indent,
                Some(TextMarker {
                    text: marker_text.clone(),
                    kind: if ordered {
                        MarkerKind::Number
                    } else {
                        MarkerKind::Bullet
                    },
                    color: pal.accent.clone(),
                    hang,
                }),
            ));
        }
        if let Some(Some(sub)) = sublists.as_deref().and_then(|subs| subs.get(i)) {
            walk_list(sub, pal, size, depth + 1, child_prefix, indent, out);
        }
    }
}

fn quote_item<'a>(runs: &'a [Run], author: Option<&'a str>, pal: &'a Palette) -> Item<'a> {
    let bar = 4.0f32;
    let pad = 20.0f32;
    let make = std::rc::Rc::new(move |s: f32| {
        let mut base = RunBase::new(size_at(TIER_QUOTE_INLINE, s), &pal.ink);
        base.italic = true;
        let mut paras = vec![para(
            to_runs(runs, &base),
            lh(TIER_QUOTE_INLINE, s),
            None,
            0.0,
            0.0,
            None,
        )];
        if let Some(a) = author {
            let cap_base = RunBase::new(size_at(TIER_CAPTION, s), &pal.muted);
            paras.push(para(
                plain(&format!("— {a}"), &cap_base),
                lh(TIER_CAPTION, s),
                None,
                8.0 * s,
                0.0,
                None,
            ));
        }
        paras
    });
    let make_h = make.clone();
    Item {
        gap: SPACE_BLOCK_GAP,
        flex: None,
        height_fn: Box::new(move |s, w| paras_height(&make_h(s), w - pad)),
        emit_fn: Box::new(move |x, y, w, _h, s| {
            let paras = make(s);
            let h = paras_height(&paras, w - pad);
            vec![
                Frame::Shape(ShapeFrame {
                    x: round2(x),
                    y: round2(y),
                    w: bar,
                    h: round2(h),
                    fill: pal.accent.clone(),
                    opacity: None,
                    radius: 0.0,
                    gradient: None,
                    role: "quote-bar".into(),
                }),
                text_frame(x + pad, y, w - pad, h, paras, "quote"),
            ]
        }),
    }
}

fn as_stat(block: &Block) -> Option<(&str, &str)> {
    match block {
        Block::Stat { value, label } => Some((value.as_str(), label.as_str())),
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
        | Block::Quote { .. }
        | Block::BigNumber { .. }
        | Block::Cards { .. }
        | Block::Price { .. }
        | Block::Cta { .. } => None,
    }
}

fn stats_row<'a>(stats: &'a [Block], pal: &'a Palette, big: bool) -> Item<'a> {
    let value_tier = if big {
        TIER_STAT_VALUE_BIG
    } else {
        TIER_STAT_VALUE
    };
    let align = if big { Some("center") } else { None };
    let gap_of = move |s: f32| (if big { 40.0 } else { 28.0 }) * s;

    let cell_w = move |w: f32, s: f32| {
        let count = stats.len().max(1) as f32;
        (w - gap_of(s) * (count - 1.0)) / count
    };
    let value_size = move |s: f32, cw: f32| {
        let want = size_at(value_tier, s);
        let widest = stats
            .iter()
            .filter_map(|b| {
                as_stat(b).map(|(value, _)| text_width(value, want, true, SLIDE_FONT, 0.0))
            })
            .fold(0.0f32, f32::max);
        let fit = if widest * 1.02 <= cw {
            want
        } else {
            ((want * cw) / (widest * 1.02)).floor()
        };
        fit.min(want).max(24.0)
    };
    let make_cell = move |value: &str, label: &str, s: f32, cw: f32| {
        let vs = value_size(s, cw);
        let mut vbase = RunBase::new(vs, &pal.accent);
        vbase.bold = true;
        let lbase = RunBase::new(size_at(TIER_CAPTION, s), &pal.muted);
        vec![
            para(
                plain(value, &vbase),
                vs * value_tier.lh,
                align,
                0.0,
                0.0,
                None,
            ),
            para(
                plain(label, &lbase),
                lh(TIER_CAPTION, s),
                align,
                6.0 * s,
                0.0,
                None,
            ),
        ]
    };

    Item {
        gap: if big {
            SPACE_BLOCK_GAP * 2.0
        } else {
            SPACE_BLOCK_GAP * 1.4
        },
        flex: None,
        height_fn: Box::new(move |s, w| {
            let cw = cell_w(w, s);
            stats
                .iter()
                .filter_map(|b| {
                    as_stat(b)
                        .map(|(value, label)| paras_height(&make_cell(value, label, s, cw), cw))
                })
                .fold(0.0f32, f32::max)
        }),
        emit_fn: Box::new(move |x, y, w, _h, s| {
            let cw = cell_w(w, s);
            let h = stats
                .iter()
                .filter_map(|b| {
                    as_stat(b)
                        .map(|(value, label)| paras_height(&make_cell(value, label, s, cw), cw))
                })
                .fold(0.0f32, f32::max);
            stats
                .iter()
                .enumerate()
                .filter_map(|(i, b)| {
                    as_stat(b).map(|(value, label)| {
                        text_frame(
                            x + (i as f32) * (cw + gap_of(s)),
                            y,
                            cw,
                            h,
                            make_cell(value, label, s, cw),
                            "stat",
                        )
                    })
                })
                .collect()
        }),
    }
}

fn big_number_item<'a>(value: &'a str, label: Option<&'a str>, pal: &'a Palette) -> Item<'a> {
    let size = move |s: f32, w: f32| {
        let want = size_at(TIER_BIG_NUMBER, s);
        let width = text_width(value, want, true, SLIDE_FONT, 0.0) * 1.03;
        if width <= w {
            want
        } else {
            ((want * w) / width).floor().max(24.0)
        }
    };
    let make_label = move |s: f32| -> Vec<TextPara> {
        match label {
            Some(l) => {
                let base = RunBase::new(size_at(TIER_CAPTION, s), &pal.muted);
                vec![para(
                    plain(l, &base),
                    lh(TIER_CAPTION, s),
                    None,
                    0.0,
                    0.0,
                    None,
                )]
            }
            None => Vec::new(),
        }
    };
    Item {
        gap: SPACE_BLOCK_GAP,
        flex: None,
        height_fn: Box::new(move |s, w| {
            let n = size(s, w) * TIER_BIG_NUMBER.lh;
            let rg = 10.0 * s;
            let lbl = make_label(s);
            n + rg
                + SPACE_RULE_H
                + if lbl.is_empty() {
                    0.0
                } else {
                    rg + paras_height(&lbl, w)
                }
        }),
        emit_fn: Box::new(move |x, y, w, _h, s| {
            let sz = size(s, w);
            let nh = sz * TIER_BIG_NUMBER.lh;
            let rg = 10.0 * s;
            let mut nbase = RunBase::new(sz, &pal.accent);
            nbase.bold = true;
            let mut frames = vec![
                text_frame(
                    x,
                    y,
                    w,
                    nh,
                    vec![para(plain(value, &nbase), nh, None, 0.0, 0.0, None)],
                    "big-number",
                ),
                Frame::Shape(ShapeFrame {
                    x: round2(x),
                    y: round2(y + nh + rg),
                    w: SPACE_RULE_W,
                    h: SPACE_RULE_H,
                    fill: pal.accent.clone(),
                    opacity: None,
                    radius: 0.0,
                    gradient: None,
                    role: "rule".into(),
                }),
            ];
            let lbl = make_label(s);
            if !lbl.is_empty() {
                let ly = y + nh + rg + SPACE_RULE_H + rg;
                let lh_val = paras_height(&lbl, w);
                frames.push(text_frame(x, ly, w, lh_val, lbl, "big-number-label"));
            }
            frames
        }),
    }
}
