//! Rendering helpers for the model picker's top bar, sort strip, and footer.

use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, SharedString, div, px, transparent_black};
use pled_harness_app::model_catalog::KIND_TABS;
use pled_harness_i18n::t;
use pled_harness_types::ModelKind;

use crate::icons::{check_icon, refresh_icon, search_icon, x_icon};
use crate::theme::Theme;
use crate::widgets::{IconButton, Kbd, KbdGroup, SegmentedControl, SegmentedOption};

use super::kind_sections::localized_kind_label;
use super::picker::ModelPicker;
use super::types::{ModelFilter, ModelPickerView, ModelSort};

/// Renders the top bar containing search input, result count, filter pills, refresh, and close.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_top_bar(
    search_input: gpui::Entity<crate::prompts::InlineInput>,
    view: ModelPickerView,
    match_count: usize,
    filters: &HashSet<ModelFilter>,
    kind_filter: Option<ModelKind>,
    available_kinds: &[ModelKind],
    context_tokens: u32,
    compact: bool,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let filter_pills: Vec<_> = ModelFilter::ALL
        .iter()
        .copied()
        .enumerate()
        .map(|(ix, filter)| {
            let active = filters.contains(&filter);
            let label = filter.label(context_tokens);
            let border = if active {
                theme.accent_line
            } else {
                theme.line_strong
            };
            let bg = if active {
                theme.accent_soft
            } else {
                transparent_black()
            };
            let fg = if active {
                theme.accent_text
            } else {
                theme.fg_dim
            };
            div()
                .id(("mpx-filter", ix))
                .cursor_pointer()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s4)
                .h(px(26.0))
                .px(theme.spacing.s12)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(border)
                .bg(bg)
                .text_size(theme.font_sizes.fs_12)
                .text_color(fg)
                .when(!active, |this| {
                    this.hover(|s| s.text_color(theme.fg).border_color(theme.fg_faint))
                })
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.toggle_filter(filter, cx);
                }))
                .when(active, |this| {
                    this.child(check_icon(theme.accent_text, px(12.0)))
                })
                .child(label)
        })
        .collect();

    // Roomy: pills sit in the search row and wrap; compact: they get their own one-line
    // strip under it that scrolls sideways.
    let pills = chip_strip("mpx-filter-strip", compact)
        .items_center()
        .gap(theme.spacing.s6)
        .children(filter_pills);
    let (inline_pills, strip_pills) = if compact {
        (None, Some(pills))
    } else {
        (Some(pills), None)
    };

    let show_kind_tabs = !compact && available_kinds.len() > 1;
    let kind_row = show_kind_tabs.then(|| render_kind_row(kind_filter, available_kinds, theme, cx));

    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .px(theme.spacing.s16)
        .py(theme.spacing.s12)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s12)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(260.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .child(search_icon(theme.fg_faint, px(16.0)))
                        .child(div().flex_1().min_w_0().child(search_input))
                        .child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_faint)
                                .child(match_count.to_string()),
                        ),
                )
                .children(inline_pills)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s4)
                        .child(render_view_toggle(view, cx))
                        .child(
                            IconButton::new(
                                "mpx-refresh-btn",
                                refresh_icon(theme.fg_dim, px(13.0)),
                            )
                            .small()
                            .on_click(cx.listener(
                                |this, _, _window, cx| {
                                    this.emit_refresh(cx);
                                },
                            )),
                        )
                        .child(
                            IconButton::new("mpx-close-btn", x_icon(theme.fg_dim, px(13.0)))
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close(window, cx);
                                })),
                        ),
                ),
        )
        .children(strip_pills)
        .children(kind_row)
        .into_any_element()
}

/// A row of chips that never shrinks below its content: it wraps onto more lines when
/// `compact` is false, and stays one line scrolled sideways (wheel included) when true.
pub(super) fn chip_strip(id: &'static str, compact: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .flex()
        .flex_row()
        .when(!compact, |d| d.flex_wrap())
        .when(compact, |d| d.overflow_x_scroll())
}

/// The Simple | Advanced switch of the picker header.
pub(super) fn render_view_toggle(
    view: ModelPickerView,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let options = ModelPickerView::ALL
        .iter()
        .copied()
        .map(|v| SegmentedOption::new(v, v.label()))
        .collect();
    SegmentedControl::new("mpx-view", options, view)
        .on_change(cx.listener(|this, next: &ModelPickerView, window, cx| {
            this.set_view(*next, window, cx);
        }))
        .into_any_element()
}

fn render_kind_row(
    kind_filter: Option<ModelKind>,
    available_kinds: &[ModelKind],
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let tabs: Vec<_> = KIND_TABS
        .iter()
        .copied()
        .filter(|tab| {
            tab.is_none()
                || *tab == kind_filter
                || tab.is_some_and(|k| available_kinds.contains(&k))
        })
        .enumerate()
        .map(|(ix, tab)| {
            let active = tab == kind_filter;
            div()
                .id(("mpx-kind", ix))
                .cursor_pointer()
                .h(px(22.0))
                .px(theme.spacing.s8)
                .flex()
                .items_center()
                .rounded(theme.radii.xs)
                .bg(if active {
                    theme.accent
                } else {
                    transparent_black()
                })
                .text_size(theme.font_sizes.fs_11)
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    theme.on_accent
                } else {
                    theme.fg_dim
                })
                .when(!active, |this| {
                    this.hover(|s| s.bg(theme.hover).text_color(theme.fg))
                })
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.set_kind(tab, cx);
                }))
                .child(localized_kind_label(tab))
        })
        .collect();

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s4)
        .w_full()
        .pt(theme.spacing.s4)
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .pr(theme.spacing.s4)
                .child(t!("overlay-models-kind-heading")),
        )
        .children(tabs)
        .into_any_element()
}

/// Renders the sort segmented bar above the virtualized list.
pub(super) fn render_sort_bar(
    sort: ModelSort,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let options = ModelSort::ALL
        .iter()
        .copied()
        .map(|s| SegmentedOption::new(s, s.label()))
        .collect();

    div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x(theme.spacing.s8)
        .gap_y(theme.spacing.s4)
        .px(theme.spacing.s8)
        .pt(theme.spacing.s4)
        .pb(theme.spacing.s8)
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(t!("overlay-models-sort-heading")),
        )
        .child(
            SegmentedControl::new("mpx-sort", options, sort).on_change(cx.listener(
                |this, next: &ModelSort, _window, cx| {
                    this.set_sort(*next, cx);
                },
            )),
        )
        .into_any_element()
}

/// Renders the bottom shortcut legend bar.
/// `fusion`: the Fusion row is highlighted, so Tab and the arrows drive its selectors.
pub(super) fn render_keyboard_footer(
    view: ModelPickerView,
    fusion: bool,
    theme: &Theme,
) -> AnyElement {
    let item = |keys: Vec<&'static str>, label: String| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s4)
            .child(if keys.len() == 1 {
                Kbd::new(SharedString::new_static(keys[0])).into_any_element()
            } else {
                KbdGroup::new(keys).into_any_element()
            })
            .child(div().text_color(theme.fg_faint).child(label))
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(theme.spacing.s16)
        .gap_y(theme.spacing.s6)
        .min_h(px(40.0))
        .px(theme.spacing.s16)
        .py(theme.spacing.s6)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .text_size(theme.font_sizes.fs_11)
        .child(item(vec!["↑↓"], t!("overlay-models-kbd-move")))
        .when(fusion, |this| {
            this.child(item(vec!["Tab"], t!("overlay-models-kbd-fusion-roles")))
        })
        .when(!fusion && view == ModelPickerView::Advanced, |this| {
            this.child(item(vec!["Tab"], t!("overlay-models-kbd-scope")))
        })
        .child(item(
            vec!["←→"],
            match (fusion, view) {
                (true, _) => t!("overlay-models-kbd-pick-model"),
                (false, ModelPickerView::Simple) => t!("overlay-models-kbd-effort-or-group"),
                (false, ModelPickerView::Advanced) => t!("overlay-models-kbd-effort"),
            },
        ))
        .child(item(vec!["Alt", "F"], t!("overlay-models-kbd-favourite")))
        .child(item(vec!["Enter"], t!("overlay-models-kbd-apply")))
        .child(item(vec!["Esc"], t!("overlay-models-kbd-close")))
        .into_any_element()
}
