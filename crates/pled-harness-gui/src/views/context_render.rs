//! Header, window gauge, and stacked composition bar render helpers for [`super::ContextView`].

use std::collections::BTreeSet;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, pattern_slash, px, relative};
use pled_harness_i18n::t;

use crate::format::format_context_usage_ratio;
use crate::icons::{arrow_left_icon, bolt_icon};
use crate::theme::Theme;
use crate::widgets::{Button, ButtonVariant, IconButton};

use super::context::ContextView;
use super::context_logic::{ContextSegment, ContextSegmentKind, ContextViewEvent};
use super::context_math::{
    BreakpointMarker, GaugeGeometry, MarkerLabel, SegmentLayout, compute_breakpoint_markers,
    compute_segment_layouts, effective_window_tokens, format_tokens_short, layout_marker_labels,
};

pub(super) fn render_header(
    view: &ContextView,
    used_tokens: u64,
    window_tokens: u64,
    theme: &Theme,
    cx: &mut Context<ContextView>,
) -> AnyElement {
    let entity_id = cx.entity_id();
    let cache_text = match view.snapshot.usage.cache_hit_percent() {
        Some(pct) => t!(
            "settings-context-cache-percent",
            percent = pct.round() as u32
        ),
        None => t!("settings-context-cache-unknown"),
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s12)
        .min_h(px(44.0))
        .pl(theme.spacing.s8)
        .pr(theme.spacing.s12)
        .py(theme.spacing.s6)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .child(
            IconButton::new(
                ("ctx-back", entity_id),
                arrow_left_icon(theme.fg_dim, px(16.0)),
            )
            .on_click(cx.listener(|_this, _, _window, cx| {
                cx.emit(ContextViewEvent::Close);
            })),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_14)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(t!("settings-context-title")),
        )
        .child(
            div()
                .min_w_0()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .truncate()
                .child(format!(
                    "{} · {}",
                    view.snapshot.agent_label, view.snapshot.model_label
                )),
        )
        .child(div().flex_1().min_w(theme.spacing.s8))
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_strong)
                .child(format_context_usage_ratio(used_tokens, Some(window_tokens))),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s4)
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(bolt_icon(theme.fg_faint, px(12.0)))
                .child(cache_text),
        )
        .child(
            Button::new(
                ("ctx-compact", entity_id),
                t!("settings-context-button-compact"),
            )
            .variant(ButtonVariant::Secondary)
            .small()
            .disabled(used_tokens == 0)
            .on_click(cx.listener(|_this, _, _window, cx| {
                cx.emit(ContextViewEvent::CompactNow);
            })),
        )
        .into_any_element()
}

pub(super) fn render_window_gauge(gauge: GaugeGeometry, theme: &Theme) -> AnyElement {
    let pct = (gauge.compact_threshold_fraction * 100.0).round() as u32;
    let fill_color = if gauge.over_threshold {
        theme.yellow
    } else {
        theme.cyan
    };

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(t!("settings-context-window-heading"))
                .child(div().font_family(theme.fonts.mono.clone()).child(t!(
                    "settings-context-window-auto-compact",
                    percent = pct,
                    tokens = format_tokens_short(gauge.compact_threshold_tokens)
                ))),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(px(6.0))
                .rounded(theme.radii.xs)
                .bg(theme.line)
                .when(gauge.retained_fraction > 0.0, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(relative(gauge.retained_fraction))
                            .rounded(theme.radii.xs)
                            .bg(fill_color),
                    )
                })
                .when(gauge.marked_fraction > 0.0, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(relative(gauge.retained_fraction))
                            .w(relative(gauge.marked_fraction))
                            .bg(theme.red.opacity(0.45))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .bg(pattern_slash(theme.red, 1.5, 5.0)),
                            ),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .top(px(-3.0))
                        .bottom(px(-3.0))
                        .left(relative(gauge.compact_threshold_fraction))
                        .w(px(2.0))
                        .ml(px(-1.0))
                        .rounded(theme.radii.xs)
                        .bg(theme.fg_strong),
                ),
        )
        .into_any_element()
}

pub(super) fn render_composition(
    view: &ContextView,
    segments: &[ContextSegment],
    is_fallback: bool,
    theme: &Theme,
) -> AnyElement {
    let total_tokens: u64 = segments.iter().map(|s| s.tokens).sum();
    let measured_w = view.bar_width_px.get().max(120.0);
    let layouts = compute_segment_layouts(segments, measured_w, 0.0, 2.0);
    let markers = compute_breakpoint_markers(&view.snapshot.breakpoints, total_tokens);

    let bar_width_cell = view.bar_width_px.clone();
    let total_segs = layouts.len();

    let bar_cells = layouts
        .iter()
        .enumerate()
        .map(|(ix, seg)| render_bar_segment(seg, ix == 0, ix + 1 == total_segs, theme));

    // Labels are laid out from their text width so neighbours (a static prefix and the last
    // request a few hundred tokens apart) never print over each other: a second row, then out.
    let label_texts: Vec<String> = markers
        .iter()
        .map(|bp| {
            format!(
                "{} · {}",
                short_cache_label(&bp.label),
                format_tokens_short(bp.at_tokens)
            )
        })
        .collect();
    // Monospace advance is ~0.62 em; a little extra keeps the estimate on the safe side.
    let char_px = f32::from(theme.font_sizes.fs_11) * 0.64;
    let placed = layout_marker_labels(
        &markers
            .iter()
            .zip(&label_texts)
            .map(|(bp, text)| MarkerLabel {
                position_fraction: bp.position_fraction,
                width_px: text.chars().count() as f32 * char_px,
                priority: bp.is_latest,
            })
            .collect::<Vec<_>>(),
        measured_w,
    );
    let label_rows = placed
        .iter()
        .flatten()
        .map(|&(_, row)| row + 1)
        .max()
        .unwrap_or(0);
    let marker_labels = label_texts
        .into_iter()
        .zip(&placed)
        .filter_map(|(text, slot)| slot.map(|(left, row)| (text, left, row)))
        .map(|(text, left, row)| {
            div()
                .absolute()
                .top(px(row as f32 * 16.0))
                .left(px(left))
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .whitespace_nowrap()
                .child(text)
        });

    let marker_lines = markers.iter().map(|bp| {
        div()
            .absolute()
            .top(px(-4.0))
            .bottom(px(-4.0))
            .left(relative(bp.position_fraction))
            .w(px(2.0))
            .ml(px(-1.0))
            .rounded(theme.radii.xs)
            .bg(theme.fg_strong)
    });

    let bar = if layouts.is_empty() {
        div()
            .w_full()
            .h(px(28.0))
            .rounded(theme.radii.sm)
            .bg(theme.surface)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .flex()
            .items_center()
            .px(theme.spacing.s12)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.fg_faint)
            .child(t!("settings-context-bar-empty"))
            .into_any_element()
    } else if is_fallback && layouts.len() == 1 {
        let win = effective_window_tokens(&view.snapshot).max(1);
        let fill_frac = ((layouts[0].tokens as f64 / win as f64).clamp(0.0, 1.0)) as f32;
        let seg = &layouts[0];
        let base_color = seg.kind.color(theme);
        div()
            .relative()
            .w_full()
            .h(px(28.0))
            .rounded(theme.radii.sm)
            .bg(theme.surface)
            .border(theme.borders.thin)
            .border_color(theme.line)
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .h_full()
                    .w(relative(fill_frac))
                    .min_w(px(4.0))
                    .bg(base_color)
                    .when(seg.cached_fraction > 0.0, |this| {
                        this.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(relative(seg.cached_fraction))
                                .bg(pattern_slash(theme.cyan.opacity(0.36), 1.25, 5.0)),
                        )
                    }),
            )
            .into_any_element()
    } else {
        div()
            .on_children_prepainted(move |children_bounds, window, _cx| {
                if let Some(bounds) = children_bounds.first() {
                    let w = f32::from(bounds.size.width);
                    if w > 1.0 && (bar_width_cell.get() - w).abs() > 2.0 {
                        bar_width_cell.set(w);
                        window.on_next_frame(|window, _cx| {
                            window.refresh();
                        });
                    }
                }
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(28.0))
                    .rounded(theme.radii.sm)
                    .flex()
                    .flex_row()
                    .children(bar_cells)
                    .children(marker_lines),
            )
            .into_any_element()
    };

    let legend = render_legend(segments, &markers, is_fallback, theme);

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s12)
        .child(
            div()
                .relative()
                .pt(px(
                    label_rows as f32 * 16.0 + if label_rows > 0 { 2.0 } else { 0.0 }
                ))
                .when(label_rows > 0, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(label_rows as f32 * 16.0))
                            .children(marker_labels),
                    )
                })
                .child(bar),
        )
        .child(legend)
        .into_any_element()
}

fn render_bar_segment(
    seg: &SegmentLayout,
    is_first: bool,
    is_last: bool,
    theme: &Theme,
) -> AnyElement {
    let base_color = seg.kind.color(theme);

    div()
        .relative()
        .h_full()
        .w(relative(seg.width_fraction))
        .min_w(px(2.0))
        .bg(base_color)
        .when(is_first, |this| {
            this.rounded_tl(theme.radii.sm).rounded_bl(theme.radii.sm)
        })
        .when(is_last, |this| {
            this.rounded_tr(theme.radii.sm).rounded_br(theme.radii.sm)
        })
        .when(!is_last, |this| {
            this.border_r(theme.borders.thin).border_color(theme.bg)
        })
        .overflow_hidden()
        .when(seg.cached_fraction > 0.0, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(relative(seg.cached_fraction))
                    .bg(pattern_slash(theme.cyan.opacity(0.36), 1.25, 5.0)),
            )
        })
        .when(seg.marked_fraction > 0.0, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(relative(seg.marked_fraction))
                    .bg(pattern_slash(theme.red.opacity(0.75), 1.5, 5.5)),
            )
        })
        .into_any_element()
}

fn render_legend(
    segments: &[ContextSegment],
    markers: &[BreakpointMarker],
    is_fallback: bool,
    theme: &Theme,
) -> AnyElement {
    let mut kinds_present: BTreeSet<ContextSegmentKind> = BTreeSet::new();
    let mut any_cached = false;
    let mut any_marked = false;
    for seg in segments {
        if seg.tokens > 0 {
            kinds_present.insert(seg.kind);
        }
        any_cached |= seg.cached_tokens > 0;
        any_marked |= seg.marked_prune_tokens > 0;
    }

    let mut items: Vec<AnyElement> = Vec::new();
    if is_fallback && kinds_present.len() == 1 {
        if let Some(&only_kind) = kinds_present.iter().next() {
            items.push(legend_swatch_item(
                only_kind.color(theme),
                None,
                t!("settings-context-legend-active"),
                theme,
            ));
        }
    } else {
        for kind in ContextSegmentKind::ALL {
            if kinds_present.contains(&kind) {
                items.push(legend_swatch_item(
                    kind.color(theme),
                    None,
                    kind.label(),
                    theme,
                ));
            }
        }
    }

    if any_cached {
        items.push(legend_swatch_item(
            theme.surface_2,
            Some(pattern_slash(theme.cyan.opacity(0.45), 1.25, 5.0)),
            t!("settings-context-legend-cached"),
            theme,
        ));
    }
    if any_marked {
        items.push(legend_swatch_item(
            ContextSegmentKind::ToolOutputs.color(theme),
            Some(pattern_slash(theme.red.opacity(0.8), 1.5, 5.5)),
            t!("settings-context-legend-marked"),
            theme,
        ));
    }
    if !markers.is_empty() {
        items.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .child(
                    div()
                        .w(px(2.0))
                        .h(px(12.0))
                        .rounded(theme.radii.xs)
                        .bg(theme.fg_strong),
                )
                .child(t!("settings-context-legend-cache-breakpoint"))
                .into_any_element(),
        );
    }

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s16)
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .children(items)
        .into_any_element()
}

fn legend_swatch_item(
    bg: gpui::Hsla,
    hatch: Option<gpui::Background>,
    label: String,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s6)
        .child(
            div()
                .relative()
                .size(px(10.0))
                .rounded(theme.radii.xs)
                .bg(bg)
                .overflow_hidden()
                .when_some(hatch, |this, h| {
                    this.child(div().absolute().inset_0().bg(h))
                }),
        )
        .child(label)
        .into_any_element()
}

fn short_cache_label(label: &str) -> String {
    // The breakpoint labels come from the breakdown in English; only the short form is localized.
    label.replace(
        "Cache breakpoint",
        &t!("settings-context-cache-breakpoint-short"),
    )
}
