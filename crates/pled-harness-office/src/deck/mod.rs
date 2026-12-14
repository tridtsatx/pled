//! Slide layout planner: `Slide` → positioned 960 x 540 pt `Frame` list.
//!
//! Ported from plexify `packages/docs-engine/src/deck/layout.ts`.

mod blocks;
mod components;
mod font_metrics;
mod layouts;
mod measure;
mod style;

use crate::ast::{Block, Doc, Slide};
use crate::frames::{Frame, Gradient, GradientStop, STAGE_H, STAGE_W, ShapeFrame};
use crate::theme::{ResolvedTheme, resolve_theme};

use self::blocks::{Item, RunBase, para, plain, text_frame};
use self::components::image_frame;
use self::layouts::{
    content_layout, cover_layout, hero_layout, quote_layout, split_layout, two_column_layout,
};
use self::style::{
    META_FOOTER, META_FOOTER_TRACKING, Palette, SCALE_MAX, SCALE_MIN, SPACE_COLUMN_GAP,
    SPACE_CONTENT_BOTTOM, SPACE_FOOTER_Y, SPACE_MARGIN_TOP, SPACE_MARGIN_X, TIER_COVER_TITLE,
    TIER_SECTION_TITLE, mix, palette,
};

#[derive(Clone, Copy)]
pub(crate) struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitSide {
    Left,
    Right,
}

/// Laid-out slide output: positioned frames and overflow flag.
pub struct SlideLayoutResult {
    pub frames: Vec<Frame>,
    pub overflow: bool,
}

struct SlideContext<'a> {
    theme: &'a ResolvedTheme,
    index: usize,
    total: usize,
    brand: Option<&'a str>,
    side: Option<SplitSide>,
}

pub(crate) const CONTENT: Region = Region {
    x: SPACE_MARGIN_X,
    y: SPACE_MARGIN_TOP,
    w: STAGE_W - 2.0 * SPACE_MARGIN_X,
    h: SPACE_CONTENT_BOTTOM - SPACE_MARGIN_TOP,
};

fn stack_height(items: &[Item<'_>], s: f32, w: f32) -> f32 {
    items
        .iter()
        .enumerate()
        .map(|(i, it)| (if i > 0 { it.gap * s } else { 0.0 }) + it.height(s, w))
        .sum()
}

fn fit_scale(measure: impl Fn(f32) -> f32, room: f32) -> (f32, bool) {
    if measure(SCALE_MAX) <= room {
        return (SCALE_MAX, false);
    }
    if measure(SCALE_MIN) > room + 0.5 {
        return (SCALE_MIN, true);
    }
    let mut lo = SCALE_MIN;
    let mut hi = SCALE_MAX;
    for _ in 0..16 {
        let mid = (lo + hi) / 2.0;
        if measure(mid) <= room {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, false)
}

fn place_stack(items: &[Item<'_>], r: Region, s: f32, bias: f32) -> Vec<Frame> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut heights: Vec<f32> = items.iter().map(|it| it.height(s, r.w)).collect();
    let gaps: Vec<f32> = items
        .iter()
        .enumerate()
        .map(|(i, it)| if i > 0 { it.gap * s } else { 0.0 })
        .collect();
    let used: f32 = heights.iter().sum::<f32>() + gaps.iter().sum::<f32>();
    let mut free = r.h - used;

    let mut growers: Vec<usize> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| it.flex.as_ref().map(|_| i))
        .collect();
    while free > 0.5 && !growers.is_empty() {
        let share = free / (growers.len() as f32);
        let mut next = Vec::new();
        for &i in &growers {
            let max_h = items[i].flex.as_ref().map_or(heights[i], |f| f.max);
            let cap = (max_h - heights[i]).max(0.0);
            let add = share.min(cap);
            heights[i] += add;
            free -= add;
            if (add - share).abs() < 1e-4 {
                next.push(i);
            }
        }
        if next.len() == growers.len() {
            break;
        }
        growers = next;
    }

    let mut y = r.y + free.max(0.0) * bias;
    let mut out = Vec::new();
    for (i, it) in items.iter().enumerate() {
        y += gaps[i];
        out.extend(it.emit(r.x, y, r.w, heights[i], s));
        y += heights[i];
    }
    out
}

pub(crate) fn columns_item<'a>(left: Vec<Item<'a>>, right: Vec<Item<'a>>, gap: f32) -> Item<'a> {
    let grows = left.iter().chain(right.iter()).any(|it| it.flex.is_some());
    let left = std::rc::Rc::new(left);
    let right = std::rc::Rc::new(right);
    let lh = left.clone();
    let rh = right.clone();
    Item {
        gap,
        flex: grows.then_some(blocks::FlexSpec { max: f32::INFINITY }),
        height_fn: Box::new(move |s, w| {
            let cw = (w - SPACE_COLUMN_GAP) / 2.0;
            stack_height(&lh, s, cw).max(stack_height(&rh, s, cw))
        }),
        emit_fn: Box::new(move |x, y, w, h, s| {
            let cw = (w - SPACE_COLUMN_GAP) / 2.0;
            let mut frames = place_stack(&left, Region { x, y, w: cw, h }, s, 0.0);
            frames.extend(place_stack(
                &right,
                Region {
                    x: x + cw + SPACE_COLUMN_GAP,
                    y,
                    w: cw,
                    h,
                },
                s,
                0.0,
            ));
            frames
        }),
    }
}

pub(crate) fn header_and_body(
    header: Vec<Item<'_>>,
    mut body: Vec<Item<'_>>,
    r: Region,
    body_bias: f32,
) -> SlideLayoutResult {
    let (s, overflow) = fit_scale(
        |sc| {
            let mut total = stack_height(&header, sc, r.w);
            if !body.is_empty() {
                let first_gap = if header.is_empty() {
                    0.0
                } else {
                    body[0].gap * sc
                };
                total += first_gap + stack_height(&body, sc, r.w);
            }
            total
        },
        r.h,
    );
    let hh = stack_height(&header, s, r.w);
    let mut frames = place_stack(
        &header,
        Region {
            x: r.x,
            y: r.y,
            w: r.w,
            h: hh,
        },
        s,
        0.0,
    );
    let gap = if !header.is_empty() && !body.is_empty() {
        body[0].gap * s
    } else {
        0.0
    };
    let top = r.y + hh + gap;
    if let Some(first) = body.first_mut() {
        first.gap = 0.0;
    }
    frames.extend(place_stack(
        &body,
        Region {
            x: r.x,
            y: top,
            w: r.w,
            h: r.y + r.h - top,
        },
        s,
        body_bias,
    ));
    SlideLayoutResult { frames, overflow }
}

pub(crate) fn fitted(items: &[Item<'_>], r: Region, bias: f32) -> SlideLayoutResult {
    let (s, overflow) = fit_scale(|sc| stack_height(items, sc, r.w), r.h);
    SlideLayoutResult {
        frames: place_stack(items, r, s, bias),
        overflow,
    }
}

fn background_spec(slide: &Slide, theme: &ResolvedTheme) -> String {
    if let Some(bg) = &slide.background {
        return bg.clone();
    }
    if theme.overrides.as_ref().is_some_and(|o| o.bg.is_some()) {
        return format!("solid:{}", theme.bg);
    }
    theme.background_for(&slide.layout).to_string()
}

fn background_frames(spec: &str, theme: &ResolvedTheme) -> (Vec<Frame>, String) {
    let full_shape =
        |fill: String, opacity: Option<f32>, gradient: Option<Gradient>, role: &str| {
            Frame::Shape(ShapeFrame {
                x: 0.0,
                y: 0.0,
                w: STAGE_W,
                h: STAGE_H,
                fill,
                opacity,
                radius: 0.0,
                gradient,
                role: role.into(),
            })
        };
    if spec == "accent" {
        return (
            vec![full_shape(theme.accent.clone(), None, None, "background")],
            theme.accent.clone(),
        );
    }
    if spec == "accent-gradient" {
        let grad = Gradient {
            angle: 135.0,
            stops: vec![
                GradientStop {
                    at: 0.0,
                    color: theme.accent.clone(),
                    opacity: 1.0,
                },
                GradientStop {
                    at: 1.0,
                    color: theme.accent2.clone(),
                    opacity: 1.0,
                },
            ],
        };
        return (
            vec![full_shape(
                theme.accent.clone(),
                None,
                Some(grad),
                "background",
            )],
            mix(&theme.accent, &theme.accent2, 0.5),
        );
    }
    if let Some(fill) = spec.strip_prefix("solid:") {
        let fill = fill.to_ascii_lowercase();
        return (
            vec![full_shape(fill.clone(), None, None, "background")],
            fill,
        );
    }
    if let Some(src) = spec.strip_prefix("image:") {
        return (
            vec![
                full_shape(theme.bg.clone(), None, None, "background"),
                image_frame(
                    src,
                    "cover",
                    None,
                    0.0,
                    0.0,
                    STAGE_W,
                    STAGE_H,
                    "background-photo",
                    0.0,
                ),
                full_shape(theme.bg.clone(), Some(0.62), None, "scrim"),
            ],
            theme.bg.clone(),
        );
    }
    (
        vec![full_shape(theme.bg.clone(), None, None, "background")],
        theme.bg.clone(),
    )
}

fn footer_frames(ctx: &SlideContext<'_>, pal: &Palette, x: f32, w: f32) -> Vec<Frame> {
    if ctx.index == 0 || ctx.total < 2 {
        return Vec::new();
    }
    let h = META_FOOTER * 1.4;
    let mut out = Vec::new();
    if let Some(brand) = ctx.brand.filter(|b| !b.is_empty()) {
        let mut rb = RunBase::new(META_FOOTER, &pal.muted);
        rb.bold = true;
        rb.tracking = META_FOOTER_TRACKING;
        out.push(text_frame(
            x,
            SPACE_FOOTER_Y,
            w * 0.6,
            h,
            vec![para(
                plain(&brand.to_uppercase(), &rb),
                h,
                None,
                0.0,
                0.0,
                None,
            )],
            "footer-brand",
        ));
    }
    let counter = format!("{:02} / {:02}", ctx.index + 1, ctx.total);
    let mut cb = RunBase::new(META_FOOTER, &pal.muted);
    cb.tracking = 1.0;
    out.push(text_frame(
        x + w * 0.6,
        SPACE_FOOTER_Y,
        w * 0.4,
        h,
        vec![para(plain(&counter, &cb), h, Some("right"), 0.0, 0.0, None)],
        "footer-counter",
    ));
    out
}

fn first_image_index(body: Option<&[Block]>) -> Option<usize> {
    body?.iter().position(|b| matches!(b, Block::Image { .. }))
}

fn layout_slide(slide: &Slide, ctx: &SlideContext<'_>) -> SlideLayoutResult {
    if let Some(existing) = &slide.frames {
        return SlideLayoutResult {
            frames: existing.clone(),
            overflow: false,
        };
    }
    let img_idx = first_image_index(slide.body.as_deref());
    if matches!(slide.layout.as_str(), "hero" | "image-full")
        && let Some(idx) = img_idx
    {
        return hero_layout(slide, ctx.theme, idx);
    }

    let spec = background_spec(slide, ctx.theme);
    let (mut frames, ground) = background_frames(&spec, ctx.theme);
    let pal = palette(ctx.theme, &ground);
    let mut foot = footer_frames(ctx, &pal, SPACE_MARGIN_X, CONTENT.w);

    let overflow = if matches!(
        slide.layout.as_str(),
        "split" | "image-left" | "image-right"
    ) && let Some(idx) = img_idx
    {
        let side = match slide.layout.as_str() {
            "image-left" => SplitSide::Left,
            "image-right" => SplitSide::Right,
            _ => ctx.side.unwrap_or(SplitSide::Right),
        };
        let (r, tx, tw) = split_layout(slide, &pal, side, idx);
        frames.extend(r.frames);
        foot = footer_frames(ctx, &pal, tx, tw);
        r.overflow
    } else {
        let r = match slide.layout.as_str() {
            "title" | "hero" | "image-full" => cover_layout(slide, &pal, TIER_COVER_TITLE),
            "section" => cover_layout(slide, &pal, TIER_SECTION_TITLE),
            "two-column" => two_column_layout(slide, &pal),
            "quote" => quote_layout(slide, &pal),
            "stats" => content_layout(slide, &pal, true),
            _ => content_layout(slide, &pal, false),
        };
        frames.extend(r.frames);
        r.overflow
    };

    frames.extend(foot);
    SlideLayoutResult { frames, overflow }
}

/// Lay out every slide of a `Doc::Presentation` so every slide carries positioned `frames`.
pub fn layout_presentation_for_export(doc: &Doc) -> Doc {
    let Doc::Presentation {
        theme,
        theme_overrides,
        brand,
        slides,
    } = doc
    else {
        return doc.clone();
    };
    let resolved = resolve_theme(theme.as_deref(), theme_overrides.as_ref());
    let mut last_side = SplitSide::Left;
    let total = slides.len();

    let laid_slides = slides
        .iter()
        .enumerate()
        .map(|(index, slide)| {
            let side = match slide.layout.as_str() {
                "split" => Some(if last_side == SplitSide::Right {
                    SplitSide::Left
                } else {
                    SplitSide::Right
                }),
                "image-left" => Some(SplitSide::Left),
                "image-right" => Some(SplitSide::Right),
                _ => None,
            };
            if let Some(s) = side
                && first_image_index(slide.body.as_deref()).is_some()
            {
                last_side = s;
            }
            let laid = layout_slide(
                slide,
                &SlideContext {
                    theme: &resolved,
                    index,
                    total,
                    brand: brand.as_deref(),
                    side,
                },
            );
            Slide {
                layout: slide.layout.clone(),
                background: None,
                eyebrow: None,
                title: None,
                subtitle: None,
                notes: slide.notes.clone(),
                columns: None,
                body: None,
                frames: Some(laid.frames),
            }
        })
        .collect();

    Doc::Presentation {
        theme: theme.clone(),
        theme_overrides: theme_overrides.clone(),
        brand: brand.clone(),
        slides: laid_slides,
    }
}

#[cfg(test)]
#[path = "deck_tests.rs"]
mod deck_tests;
