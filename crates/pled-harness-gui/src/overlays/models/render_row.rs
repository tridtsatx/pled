//! Rendering helpers for individual `uniform_list` model rows, fuzzy highlights,
//! log-scale context window bars, and index score bars.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, FontFeatures, FontWeight, HighlightStyle, Stateful, StyledText,
    UnderlineStyle, div, px, transparent_black,
};
use pled_harness_i18n::t;

use crate::icons::{eye_icon, shield_icon, star_icon};
use crate::overlays::common::sanitize_highlight_ranges;
use crate::theme::{Theme, mix};
use crate::widgets::{Chip, ChipTone};

use super::format::{
    context_bar_fraction, effective_intelligence, effective_speed, format_price_short_opt,
    profile_summary, row_window_label,
};
use super::kind_sections::localized_kind_label;
use super::logic::FilteredModelRow;
use super::picker::ModelPicker;
use super::types::ModelSort;
use pled_harness_types::{ModelTier, is_fusion_route};

pub(super) const MODEL_ROW_HEIGHT: f32 = 56.0;

/// Renders `text` with `ranges` highlighted using colour and underline ONLY so
/// font metrics and glyph widths never shift.
pub(super) fn render_highlighted_text(
    text: String,
    ranges: &[Range<usize>],
    underline_color: gpui::Hsla,
    text_color: gpui::Hsla,
) -> AnyElement {
    let clean = sanitize_highlight_ranges(&text, ranges);
    if clean.is_empty() {
        return div().truncate().child(text).into_any_element();
    }
    let highlights: Vec<(Range<usize>, HighlightStyle)> = clean
        .into_iter()
        .map(|range| {
            (
                range,
                HighlightStyle {
                    color: Some(text_color),
                    underline: Some(UnderlineStyle {
                        thickness: px(1.0),
                        color: Some(underline_color),
                        wavy: false,
                    }),
                    ..HighlightStyle::default()
                },
            )
        })
        .collect();

    div()
        .truncate()
        .child(StyledText::new(text).with_highlights(highlights))
        .into_any_element()
}

/// Renders the log-scale context window bar with an optional tick for `context_tokens` in use.
pub(super) fn render_window_bar(
    window_tokens: Option<u32>,
    context_tokens: u32,
    fits: bool,
    bar_width: Option<gpui::Pixels>,
    theme: &Theme,
) -> AnyElement {
    let fill = window_tokens.map(|win| {
        let frac = context_bar_fraction(win).max(0.04);
        let color = if fits {
            mix(theme.bg, theme.fg_dim, 0.85)
        } else {
            mix(theme.bg, theme.red, 0.78)
        };
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .w(gpui::relative(frac))
            .rounded(theme.radii.xs)
            .bg(color)
    });

    let tick = (context_tokens > 0).then(|| {
        let tick_frac = context_bar_fraction(context_tokens);
        div()
            .absolute()
            .top(px(-3.0))
            .bottom(px(-3.0))
            .left(gpui::relative(tick_frac))
            .w(px(2.0))
            .ml(px(-1.0))
            .rounded(theme.radii.xs)
            .bg(theme.fg_strong)
    });

    let track = div()
        .relative()
        .h(px(4.0))
        .rounded(theme.radii.xs)
        .bg(theme.line)
        .children(fill)
        .children(tick);

    match bar_width {
        Some(width) => track.w(width).into_any_element(),
        None => track.w_full().into_any_element(),
    }
}

/// Renders an index progress bar across `0.0..=100.0`.
pub(super) fn render_index_bar(
    value_pct: f32,
    strong: bool,
    height: gpui::Pixels,
    theme: &Theme,
) -> AnyElement {
    let frac = (value_pct / 100.0).clamp(0.0, 1.0);
    let fill_color = if strong {
        theme.accent
    } else {
        mix(theme.bg, theme.fg_dim, 0.70)
    };
    div()
        .relative()
        .w_full()
        .h(height)
        .rounded(theme.radii.xs)
        .bg(theme.line)
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(gpui::relative(frac))
                .rounded(theme.radii.xs)
                .bg(fill_color),
        )
        .into_any_element()
}

/// Visual density & optional columns for one model row based on list column width.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowDensity {
    pub compact: bool,
    pub show_id: bool,
    pub show_metric: bool,
}

/// Renders one uniform-height row inside `uniform_list`.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_model_row(
    ix: usize,
    row: &FilteredModelRow,
    provider: Option<&super::logic::ProviderEntry>,
    is_selected: bool,
    show_provider_prefix: bool,
    sort: ModelSort,
    context_tokens: u32,
    density: RowDensity,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> Stateful<gpui::Div> {
    let route = row.model.route.clone();
    let route_for_fav = row.model.route.clone();
    let next_fav = !row.is_favorite;

    let name_color = if row.fits_context {
        theme.fg_strong
    } else {
        theme.fg_dim
    };
    let (display_id, id_highlights) = row_route_label(row, show_provider_prefix);
    let prof = profile_summary(row.profile);
    let dot_color = match row.profile {
        Some(ModelTier::Frontier) => theme.accent,
        Some(ModelTier::Standard) => theme.fg,
        Some(ModelTier::Flash | ModelTier::Nano) => theme.fg_dim,
        None => theme.fg_faint,
    };

    let metric_cell = density
        .show_metric
        .then(|| render_row_metric(row, sort, theme))
        .flatten();
    let is_fusion = is_fusion_route(&row.model.route);
    let show_kind_chip = row.model.kind != pled_harness_types::ModelKind::Chat;
    let ctx_text = row_window_label(&row.model);
    let ctx_color = if row.fits_context {
        theme.fg
    } else {
        theme.red
    };
    let price_opt = format_price_short_opt(&row.model, row.is_local);
    let plan_price = row.model.pricing.is_some()
        && row.model.price_kind == pled_harness_types::PriceKind::PlanReference;
    // A discount window the provider runs on this model, in the reader's time.
    let promo = row_promo_badge(("mpx-row-promo", ix), &row.model, cx);
    let row_h = if density.compact {
        48.0
    } else {
        MODEL_ROW_HEIGHT
    };

    div()
        .id(("mpx-row", ix))
        .cursor_pointer()
        .w_full()
        .h(px(row_h))
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(if is_selected {
            theme.accent_line
        } else {
            transparent_black()
        })
        .bg(if is_selected {
            theme.sel
        } else {
            transparent_black()
        })
        .when(!is_selected, |this| this.hover(|s| s.bg(theme.hover)))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.select_route(&route, window, cx);
            if event.click_count() >= 2 {
                this.apply_selected(window, cx);
            }
        }))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .child(
            div()
                .flex_1()
                .min_w_0()
                // Long chip lines are cut at the metric cells, never drawn over them.
                .overflow_hidden()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .min_w_0()
                        .when_some(provider, |this, p| {
                            this.child(super::render_scopes::provider_icon(
                                p,
                                theme.fg_dim,
                                px(14.0),
                            ))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_shrink_1()
                                .font_family(theme.fonts.ui.clone())
                                .text_size(theme.font_sizes.fs_14)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(name_color)
                                .child(render_highlighted_text(
                                    row.pretty_name.clone(),
                                    &row.name_highlights,
                                    theme.accent_text,
                                    name_color,
                                )),
                        )
                        .when(density.show_id, |this| {
                            this.child(
                                div()
                                    .min_w_0()
                                    .flex_shrink_1()
                                    .font_family(theme.fonts.mono.clone())
                                    .font_features(FontFeatures::disable_ligatures())
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(render_highlighted_text(
                                        display_id,
                                        &id_highlights,
                                        theme.accent_text,
                                        theme.fg_faint,
                                    )),
                            )
                        })
                        .when(row.is_current, |this| {
                            this.child(div().flex_shrink_0().child(
                                Chip::new(t!("overlay-models-chip-current")).tone(ChipTone::Green),
                            ))
                        })
                        .child(
                            div()
                                .id(("mpx-row-fav", ix))
                                .cursor_pointer()
                                .flex_shrink_0()
                                .p(theme.spacing.s2)
                                .rounded(theme.radii.xs)
                                .when(!row.is_favorite, |this| this.opacity(0.35))
                                .hover(|s| s.opacity(1.0).bg(theme.hover))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_favourite_route(&route_for_fav, next_fav, cx);
                                }))
                                .child(star_icon(
                                    row.is_favorite,
                                    if row.is_favorite {
                                        theme.yellow
                                    } else {
                                        theme.fg_faint
                                    },
                                    px(12.0),
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .when(show_provider_prefix && !density.show_id, |this| {
                            this.children(provider.map(|p| {
                                div()
                                    .flex_shrink_0()
                                    .max_w(px(120.0))
                                    .truncate()
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_faint)
                                    .child(p.display_name.clone())
                            }))
                        })
                        .when(!is_fusion, |this| {
                            this.child(
                                div()
                                    .size(px(7.0))
                                    .rounded_full()
                                    .bg(dot_color)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .child(prof.localized_name().to_lowercase()),
                            )
                        })
                        .when(show_kind_chip, |this| {
                            this.child(
                                div()
                                    .flex_shrink_0()
                                    .child(Chip::new(localized_kind_label(Some(row.model.kind)))),
                            )
                        })
                        .when(row.is_transport, |this| {
                            this.child(
                                div()
                                    .flex_shrink_0()
                                    .child(Chip::new(t!("overlay-models-chip-via-cli"))),
                            )
                        })
                        .when(is_fusion, |this| {
                            this.child(
                                div()
                                    .flex_shrink_0()
                                    .child(Chip::new("Fusion").tone(ChipTone::Accent)),
                            )
                        })
                        .when_some(price_opt, |this, price_str| {
                            this.child(
                                div()
                                    .size(px(3.0))
                                    .rounded_full()
                                    .bg(theme.fg_faint)
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_11)
                                    // A plan's `~` reference price is dimmer than a real one.
                                    .text_color(if plan_price {
                                        theme.fg_faint
                                    } else {
                                        theme.fg_dim
                                    })
                                    .child(price_str),
                            )
                        })
                        .when(row.model.supports_vision || row.is_zdr, |this| {
                            this.child(
                                div()
                                    .size(px(3.0))
                                    .rounded_full()
                                    .bg(theme.fg_faint)
                                    .flex_shrink_0(),
                            )
                        })
                        .when(row.model.supports_vision, |this| {
                            this.child(eye_icon(theme.fg_dim, px(13.0)))
                        })
                        .when(row.is_zdr, |this| {
                            this.child(shield_icon(theme.fg_dim, px(13.0)))
                        })
                        .children(promo),
                ),
        )
        .children(metric_cell)
        .child(
            div()
                .w(px(92.0))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(5.0))
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(ctx_color)
                        .child(ctx_text),
                )
                .when(!is_fusion_route(&row.model.route), |this| {
                    this.child(render_window_bar(
                        row.model.context_window,
                        context_tokens,
                        row.fits_context,
                        Some(px(92.0)),
                        theme,
                    ))
                }),
        )
}

/// The flame badge of a discount window the provider runs on `model`, in the
/// reader's time; `None` for a model without one.
pub(super) fn row_promo_badge(
    id: impl Into<gpui::ElementId>,
    model: &pled_harness_types::ModelInfo,
    cx: &gpui::App,
) -> Option<AnyElement> {
    let promo = model.promo.as_ref()?;
    let now = pled_harness_types::now_ms() as i64 / 1000;
    let view = crate::promo::view(promo, now, &chrono::Local);
    let text = view.row_text.clone();
    Some(crate::promo::badge(id, &view, text, cx))
}

pub(super) fn row_route_label(
    row: &FilteredModelRow,
    show_provider_prefix: bool,
) -> (String, Vec<Range<usize>>) {
    if show_provider_prefix {
        let safe = sanitize_highlight_ranges(&row.route_key, &row.id_highlights);
        return (row.route_key.clone(), safe);
    }
    let model = &row.model.route.model;
    let matches_prefix = row
        .route_key
        .strip_prefix(&row.model.route.provider)
        .and_then(|rest| rest.strip_prefix('/'))
        == Some(model.as_str());
    if !matches_prefix {
        return (model.clone(), Vec::new());
    }
    let prefix_len = row.model.route.provider.len() + 1;
    let shifted: Vec<Range<usize>> = row
        .id_highlights
        .iter()
        .filter_map(|r| {
            let start = r.start.saturating_sub(prefix_len);
            let end = r.end.saturating_sub(prefix_len);
            (start < end).then_some(start..end)
        })
        .collect();
    let safe = sanitize_highlight_ranges(model, &shifted);
    (model.clone(), safe)
}

fn render_row_metric(row: &FilteredModelRow, sort: ModelSort, theme: &Theme) -> Option<AnyElement> {
    let bm = row.benchmarks.as_ref();
    let (label, val_str, bar_pct, strong): (String, String, f32, bool) = match sort {
        ModelSort::Intelligence => {
            let v = effective_intelligence(&row.model, bm)?;
            let rounded = v.round();
            (
                t!("overlay-models-metric-intel"),
                format!("{rounded:.0}"),
                v,
                false,
            )
        }
        ModelSort::Speed => {
            let v = effective_speed(&row.model, bm)?;
            let text = if v >= 10.0 {
                let rounded = v.round();
                format!("{rounded:.0}")
            } else {
                format!("{v:.1}")
            };
            (
                t!("overlay-models-metric-tps"),
                text,
                (v / 3.0).min(100.0),
                false,
            )
        }
        ModelSort::Provider | ModelSort::Coding | ModelSort::Price => {
            if let Some(v) = bm.and_then(|b| b.coding_index).filter(|v| v.is_finite()) {
                let rounded = v.round();
                (
                    t!("overlay-models-metric-coding"),
                    format!("{rounded:.0}"),
                    v,
                    true,
                )
            } else {
                let v = effective_intelligence(&row.model, bm)?;
                let rounded = v.round();
                (
                    t!("overlay-models-metric-intel"),
                    format!("{rounded:.0}"),
                    v,
                    false,
                )
            }
        }
    };

    Some(
        div()
            .w(px(84.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(5.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(theme.spacing.s6)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(label),
                    )
                    .child(
                        div()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_13)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(val_str),
                    ),
            )
            .child(render_index_bar(bar_pct, strong, px(4.0), theme))
            .into_any_element(),
    )
}
