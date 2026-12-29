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

/// Renders the top bar: Row 1 search + count + toggle + refresh + close (never wraps),
/// Row 2 single-line horizontally scrollable kind tabs + filter pills.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_top_bar(
    search_input: gpui::Entity<crate::prompts::InlineInput>,
    view: ModelPickerView,
    match_count: usize,
    filters: &HashSet<ModelFilter>,
    kind_filter: Option<ModelKind>,
    available_kinds: &[ModelKind],
    context_tokens: u32,
    chip_strip_scroll: &gpui::ScrollHandle,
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
                .h(px(24.0))
                .px(theme.spacing.s8)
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

    let show_kind_tabs = available_kinds.len() > 1;
    let kind_tabs =
        show_kind_tabs.then(|| render_kind_tabs(kind_filter, available_kinds, theme, cx));

    let strip_row = chip_strip("mpx-filter-strip", true, chip_strip_scroll)
        .w_full()
        .items_center()
        .gap(theme.spacing.s6)
        .when_some(kind_tabs, |this, tabs| {
            this.children(tabs).child(
                div()
                    .flex_shrink_0()
                    .w(px(1.0))
                    .h(px(16.0))
                    .mx(theme.spacing.s2)
                    .bg(theme.line_strong),
            )
        })
        .children(filter_pills);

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
                .items_center()
                .gap(theme.spacing.s8)
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(96.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .child(search_icon(theme.fg_faint, px(16.0)))
                        .child(div().flex_1().min_w_0().child(search_input))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_faint)
                                .child(match_count.to_string()),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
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
        .child(strip_row)
        .into_any_element()
}

/// A row of chips that never shrinks below its content: it wraps onto more lines when
/// `compact` is false, and stays one line scrolled sideways (wheel included) when true.
pub(super) fn chip_strip(
    id: &'static str,
    compact: bool,
    scroll: &gpui::ScrollHandle,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .flex()
        .flex_row()
        .when(!compact, |d| d.flex_wrap())
        .when(compact, |d| {
            d.overflow_x_scroll().track_scroll(scroll).on_scroll(
                crate::widgets::scrollbar::scroll_x_with_wheel(scroll.clone()),
            )
        })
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

fn render_kind_tabs(
    kind_filter: Option<ModelKind>,
    available_kinds: &[ModelKind],
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> Vec<AnyElement> {
    KIND_TABS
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
                .flex_shrink_0()
                .h(px(24.0))
                .px(theme.spacing.s8)
                .flex()
                .items_center()
                .rounded(theme.radii.sm)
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
                .into_any_element()
        })
        .collect()
}

/// Renders the sort segmented bar above the virtualized list.
pub(super) fn render_sort_bar(
    sort: ModelSort,
    scroll: &gpui::ScrollHandle,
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
        .items_center()
        .justify_between()
        .gap(theme.spacing.s8)
        .px(theme.spacing.s8)
        .pt(theme.spacing.s4)
        .pb(theme.spacing.s8)
        .min_w_0()
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(t!("overlay-models-sort-heading")),
        )
        .child(
            div()
                .id("mpx-sort-scroll")
                .min_w_0()
                .overflow_x_scroll()
                .track_scroll(scroll)
                .on_scroll(crate::widgets::scrollbar::scroll_x_with_wheel(
                    scroll.clone(),
                ))
                .child(
                    SegmentedControl::new("mpx-sort", options, sort).on_change(cx.listener(
                        |this, next: &ModelSort, _window, cx| {
                            this.set_sort(*next, cx);
                        },
                    )),
                ),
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
