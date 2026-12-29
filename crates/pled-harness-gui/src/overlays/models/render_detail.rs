//! Detail pane rendering for the currently highlighted model in [`super::ModelPicker`].

use gpui::prelude::*;
use gpui::{AnyElement, FontFeatures, FontWeight, KeyDownEvent, ScrollHandle, div, px};
use pled_harness_app::model_catalog::strip_efforts;
use pled_harness_i18n::t;
use pled_harness_types::{Effort, ModelKind, RateWindowInfo};

use crate::icons::{arrow_left_icon, brand_icon, star_icon};
use crate::rate_limits::render_rate_limit_rows_with_theme;
use crate::theme::Theme;
use crate::widgets::{Button, EffortSlider, Scrollbar};

use super::format::{
    clamp_effort_for_model, effort_description, effort_levels_for_model, localized_effort_name,
};
use super::logic::{FilteredModelRow, ProviderEntry};
use super::picker::ModelPicker;
use super::render_benchmarks::render_benchmarks_card;
use super::render_detail_stats::{
    render_capabilities_section, render_profile_section, render_stats_section,
};
use super::types::ModelUseFor;

/// Renders the right-hand detail pane (header, optional AA benchmarks, effort slider,
/// Use-for selector, stats grid, profile summary, capability chips, and primary Use button).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_detail_pane(
    row: Option<&FilteredModelRow>,
    fusion_panel: Option<AnyElement>,
    provider: Option<&ProviderEntry>,
    rate_windows: Option<&[RateWindowInfo]>,
    effort: Effort,
    use_for: ModelUseFor,
    context_tokens: u32,
    detail_scroll: &ScrollHandle,
    detail_width: gpui::Pixels,
    narrow_back: bool,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let Some(row) = row else {
        let empty = div()
            .when(narrow_back, |d| d.flex_1().w_full())
            .when(!narrow_back, |d| {
                d.w(detail_width)
                    .flex_shrink_0()
                    .border_l(theme.borders.thin)
                    .border_color(theme.line)
            });
        return empty
            .flex()
            .items_center()
            .justify_center()
            .p(theme.spacing.s16)
            .bg(theme.bg_side)
            .text_size(theme.font_sizes.fs_13)
            .text_color(theme.fg_dim)
            .child(t!("overlay-models-detail-empty"))
            .into_any_element();
    };

    let header = render_detail_header(row, provider, theme, cx);
    let rate_limits_card = rate_windows
        .filter(|w| !w.is_empty())
        .map(|w| render_rate_limits_card(w, theme));
    let benchmarks_card = row
        .benchmarks
        .as_ref()
        .map(|bm| render_benchmarks_card(bm, theme));
    // The Fusion entry is two models, not one: its selectors replace the per-model
    // sections (effort belongs to the lead after the switch) and its own button applies.
    let fusion = fusion_panel.is_some();
    let sections: Vec<AnyElement> = if fusion {
        Vec::new()
    } else if matches!(
        row.model.kind,
        ModelKind::Stt | ModelKind::Image | ModelKind::Video
    ) {
        vec![
            render_use_for_section(row, use_for, theme, cx),
            render_capabilities_section(row, theme),
        ]
    } else {
        vec![
            render_effort_section(row, effort, theme, cx),
            render_use_for_section(row, use_for, theme, cx),
            render_stats_section(row, context_tokens, theme),
            render_profile_section(row.profile, row.model.tier_estimated, theme, cx),
            render_capabilities_section(row, theme),
        ]
    };
    let pretty_name = &row.pretty_name;
    let use_label = t!("overlay-models-detail-use-model", model = pretty_name);

    let back_bar = narrow_back.then(|| {
        div()
            .flex_shrink_0()
            .px(theme.spacing.s12)
            .py(theme.spacing.s8)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .child(
                div()
                    .id("mpx-detail-back-btn")
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s6)
                    .px(theme.spacing.s8)
                    .py(theme.spacing.s4)
                    .rounded(theme.radii.sm)
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .hover(|s| s.bg(theme.hover).text_color(theme.fg_strong))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.detail_open_narrow = false;
                        cx.notify();
                    }))
                    .child(arrow_left_icon(theme.fg_dim, px(13.0)))
                    .child(t!("overlay-models-detail-back")),
            )
    });

    div()
        .when(narrow_back, |d| d.flex_1().w_full())
        .when(!narrow_back, |d| {
            d.w(detail_width)
                .flex_shrink_0()
                .border_l(theme.borders.thin)
                .border_color(theme.line)
        })
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_hidden()
        .bg(theme.bg_side)
        .children(back_bar)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("mpx-detail-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(detail_scroll)
                        // The sections sit in a plain block child, not in a flex column of
                        // the scroller: a flex column would shrink them to fit the pane
                        // (the absolutely placed effort slider then paints over its
                        // neighbours) instead of letting the pane scroll.
                        .child(
                            div()
                                .p(theme.spacing.s12)
                                .pb(theme.spacing.s12)
                                .flex()
                                .flex_col()
                                .gap(theme.spacing.s8)
                                .child(header)
                                .children(rate_limits_card)
                                .children(benchmarks_card)
                                .children(fusion_panel)
                                .children(sections),
                        ),
                )
                .child(Scrollbar::vertical(
                    "mpx-detail-scrollbar",
                    detail_scroll.clone(),
                )),
        )
        .when(!fusion, |this| {
            this.child(
                div()
                    .flex_shrink_0()
                    .px(theme.spacing.s16)
                    .py(theme.spacing.s12)
                    .border_t(theme.borders.thin)
                    .border_color(theme.line)
                    .child(
                        Button::new("mpx-use-btn", use_label)
                            .primary()
                            .full_width(true)
                            .kbd("Enter")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_selected(window, cx);
                            })),
                    ),
            )
        })
        .into_any_element()
}

fn render_detail_header(
    row: &FilteredModelRow,
    provider: Option<&ProviderEntry>,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let route_for_fav = row.model.route.clone();
    let next_fav = !row.is_favorite;
    let subtitle = build_provider_subtitle(row, provider);

    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(theme.spacing.s8)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_family(theme.fonts.ui.clone())
                        .text_size(theme.font_sizes.fs_20)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .truncate()
                        .child(row.pretty_name.clone()),
                )
                .child(
                    div()
                        .mt(theme.spacing.s2)
                        .font_family(theme.fonts.mono.clone())
                        .font_features(FontFeatures::disable_ligatures())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .truncate()
                        .child(row.route_key.clone()),
                )
                .child(
                    div()
                        .mt(theme.spacing.s2)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s6)
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .children(
                            provider
                                .and_then(|p| p.icon)
                                .map(|key| brand_icon(key, theme.fg_dim, px(13.0))),
                        )
                        .child(div().min_w_0().truncate().child(subtitle)),
                ),
        )
        .child(
            div()
                .id("mpx-detail-fav-btn")
                .flex_shrink_0()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .size(theme.layout.row_h)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(if row.is_favorite {
                    theme.accent_line
                } else {
                    theme.line
                })
                .bg(if row.is_favorite {
                    theme.accent_soft
                } else {
                    theme.surface
                })
                .hover(|s| s.bg(theme.hover))
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.toggle_favourite_route(&route_for_fav, next_fav, cx);
                }))
                .child(star_icon(
                    row.is_favorite,
                    if row.is_favorite {
                        theme.yellow
                    } else {
                        theme.fg_dim
                    },
                    px(15.0),
                )),
        )
        .into_any_element()
}

fn render_rate_limits_card(windows: &[RateWindowInfo], theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s12)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_dim)
                .child(t!("overlay-models-detail-subscription-quota")),
        )
        .child(render_rate_limit_rows_with_theme(windows, false, theme))
        .into_any_element()
}

fn build_provider_subtitle(row: &FilteredModelRow, provider: Option<&ProviderEntry>) -> String {
    let fallback;
    let auth_text = match provider {
        Some(p) => p.auth_label.as_str(),
        None => {
            fallback = t!("overlay-models-auth-configured");
            fallback.as_str()
        }
    };
    let provider_name = &row.provider_name;
    if row.is_recent {
        t!(
            "overlay-models-detail-provider-subtitle-recent",
            provider = provider_name,
            auth = auth_text
        )
    } else {
        format!("{provider_name} · {auth_text}")
    }
}

fn render_effort_section(
    row: &FilteredModelRow,
    desired_effort: Effort,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let supported = strip_efforts(&row.model);
    let clamped = clamp_effort_for_model(&row.model, desired_effort);

    let (Some(active_effort), false) = (clamped, supported.is_empty()) else {
        return div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .py(theme.spacing.s4)
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_dim)
                    .child(t!("overlay-models-detail-effort")),
            )
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(t!("overlay-models-detail-effort-not-configurable")),
            )
            .into_any_element();
    };

    let selected_ix = supported
        .iter()
        .position(|e| *e == active_effort)
        .unwrap_or(0);
    let levels = effort_levels_for_model(&row.model);
    let supported_for_cb = supported.clone();
    let weak = cx.weak_entity();

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(t!("overlay-models-detail-effort")),
                )
                .child(
                    div()
                        .font_family(theme.fonts.ui.clone())
                        .text_size(theme.font_sizes.fs_14)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(localized_effort_name(active_effort)),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(t!("overlay-models-detail-effort-scale")),
                ),
        )
        .child(
            EffortSlider::new("mpx-effort-slider", levels, selected_ix)
                .disabled(supported.len() <= 1)
                .on_change(move |next_ix, _window, cx| {
                    if let Some(&effort) = supported_for_cb.get(next_ix)
                        && let Some(entity) = weak.upgrade()
                    {
                        entity.update(cx, |this, cx| this.set_effort(effort, cx));
                    }
                }),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(effort_description(active_effort)),
        )
        .into_any_element()
}

fn render_use_for_section(
    row: &FilteredModelRow,
    use_for: ModelUseFor,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let allowed = ModelUseFor::for_model(&row.model);
    let active = if allowed.contains(&use_for) {
        use_for
    } else {
        allowed[0]
    };
    let selected_index = allowed.iter().position(|slot| *slot == active).unwrap_or(0);
    let focus_shadow = theme.focus_ring_shadow();

    let buttons = allowed.iter().copied().enumerate().map(|(ix, slot)| {
        let is_selected = slot == active;
        let (bg, border, fg, weight) = if is_selected {
            (
                theme.raised,
                theme.accent_line,
                theme.fg_strong,
                FontWeight::SEMIBOLD,
            )
        } else {
            (theme.surface, theme.line, theme.fg_dim, FontWeight::NORMAL)
        };

        div()
            .id(("mpx-use-for-opt", ix))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .h(theme.components.tab.height)
            .px(theme.spacing.s8)
            .rounded(theme.components.tab.radius)
            .border(theme.borders.thin)
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .text_size(theme.components.tab.font_size)
            .font_weight(weight)
            .whitespace_nowrap()
            .focusable()
            .cursor_pointer()
            .when(!is_selected, |el| {
                el.hover(|s| s.bg(theme.hover).text_color(theme.fg))
            })
            .focus_visible(|s| s.shadow(vec![focus_shadow.clone()]))
            .on_click(cx.listener(move |this, _, _window, cx| {
                if !is_selected {
                    this.set_use_for(slot, cx);
                }
            }))
            .child(slot.label())
    });

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_dim)
                .child(t!("overlay-models-detail-use-for")),
        )
        .child(
            div()
                .id("mpx-use-for")
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(theme.spacing.s4)
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _window, cx| {
                    if allowed.is_empty() {
                        return;
                    }
                    let next = match event.keystroke.key.as_str() {
                        "left" => selected_index.checked_sub(1).unwrap_or(allowed.len() - 1),
                        "right" => (selected_index + 1) % allowed.len(),
                        "home" => 0,
                        "end" => allowed.len() - 1,
                        _ => return,
                    };
                    if next != selected_index {
                        cx.stop_propagation();
                        this.set_use_for(allowed[next], cx);
                    }
                }))
                .children(buttons),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(active.hint()),
        )
        .into_any_element()
}
