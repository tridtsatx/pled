//! Right Activity rail container (docked, user-resizable width) plus the Changes
//! and Context mini cards; Plan, Agents, and Background cards live in [`super::rail_cards`].
//! Cards without protocol data stay hidden.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, FontWeight, Pixels, ScrollHandle, SharedString, div, px};
use pled_harness_app::state::wait::PendingWait;
use pled_harness_app::state::{FilesState, RailState};
use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;
use pled_harness_types::{AgentId, RateWindowInfo, UsageTotals};

use crate::format::format_tokens_compact;
use crate::rate_limits::render_rate_limit_rows_with_theme;
use crate::theme::ActiveTheme as _;
use crate::widgets::{Scrollbar, path_label};

use super::layout::{RailCardVisibility, RailCollapsed, RailDetail};
use super::rail_cards::{CardToggle, render_agents_card, render_background_card, render_plan_card};
use super::{UiArg2Callback, UiArgCallback, UiCallback};

#[cfg(test)]
#[path = "rail_tests.rs"]
mod rail_tests;

/// Callbacks wired from [`super::Shell`] into the rail overview.
pub struct RailActions {
    pub on_open_detail: UiArgCallback<RailDetail>,
    pub on_peek_agent: UiArgCallback<AgentId>,
    pub on_open_context: UiCallback,
    pub on_load_agents: UiCallback,
    /// A card header was clicked: the card id and whether it is open now.
    pub on_toggle_card: UiArg2Callback<&'static str, bool>,
}

/// Snapshot rendered inside the rail overview column.
pub struct RailModel<'a> {
    pub rail: &'a RailState,
    pub models: &'a [pled_harness_types::ModelInfo],
    /// The totals the Context card draws (`usage_meters::meter_usage`), not `rail.usage` raw.
    pub usage: UsageTotals,
    pub files: &'a FilesState,
    pub rate_limits: &'a [RateWindowInfo],
    pub provider_wait: Option<&'a PendingWait>,
    pub phase_elapsed_ms: u64,
    /// Elapsed time of the running turn (the main agent's clock); `None` when idle.
    pub turn_elapsed_ms: Option<u64>,
    pub turn_active: bool,
    pub active_detail: Option<&'a RailDetail>,
    pub width: Pixels,
    pub scroll_handle: ScrollHandle,
    pub peek_anchors: Rc<RefCell<HashMap<AgentId, Bounds<Pixels>>>>,
    /// The cards the user collapsed.
    pub collapsed: &'a RailCollapsed,
}

/// Renders the right rail overview column (Plan, Agents, Background, Changes, Context).
pub fn render_rail_overview(model: RailModel<'_>, actions: RailActions, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let vis =
        RailCardVisibility::from_state(model.rail, model.files, &model.usage, model.turn_active);
    let show_context_card = vis.context || !model.rate_limits.is_empty();
    let any_visible = vis.any_visible() || show_context_card;
    let now = now_ms();
    let toggle = CardToggle::new(model.collapsed, &actions.on_toggle_card);

    div()
        .id("shell-rail-overview")
        .w(model.width)
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .border_l(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.bg_side)
        .flex()
        .flex_col()
        .font_family(theme.fonts.ui.clone())
        .child(
            div()
                .h(theme.layout.topbar_h)
                .px(theme.spacing.s12)
                .border_b(theme.borders.thin)
                .border_color(theme.line)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(t!("shell-rail-title")),
                ),
        )
        .child(rail_scroll_view(
            "rail-overview-scroll",
            "rail-overview-vbar",
            &model.scroll_handle,
            div()
                .p(theme.spacing.s12)
                .flex()
                .flex_col()
                .gap(theme.spacing.s12)
                .when(!any_visible, |this| {
                    this.child(
                        div()
                            .p(theme.spacing.s12)
                            .text_size(theme.font_sizes.fs_12)
                            .text_color(theme.fg_faint)
                            .child(t!("shell-rail-empty")),
                    )
                })
                .when(vis.plan, |this| {
                    this.child(render_plan_card(model.rail, model.turn_active, &toggle, cx))
                })
                .when(vis.agents, |this| {
                    this.child(render_agents_card(
                        &toggle,
                        model.rail,
                        model.models,
                        model.provider_wait,
                        model.phase_elapsed_ms,
                        model.turn_elapsed_ms,
                        model.turn_active,
                        now,
                        model.active_detail,
                        model.peek_anchors.clone(),
                        actions.on_open_detail.clone(),
                        actions.on_peek_agent.clone(),
                        actions.on_load_agents.clone(),
                        cx,
                    ))
                })
                .when(vis.background, |this| {
                    this.child(render_background_card(
                        model.rail,
                        model.active_detail,
                        actions.on_open_detail.clone(),
                        &toggle,
                        cx,
                    ))
                })
                .when(vis.changes, |this| {
                    this.child(render_changes_card(
                        model.files,
                        model.active_detail,
                        actions.on_open_detail.clone(),
                        &toggle,
                        cx,
                    ))
                })
                .when(show_context_card, |this| {
                    this.child(render_context_mini_card(
                        &model.usage,
                        model.rate_limits,
                        actions.on_open_context.clone(),
                        &toggle,
                        cx,
                    ))
                }),
        ))
        .into_any_element()
}

/// A rail column's scrolling part: fills the height left (`flex_1`), scrolls `body`
/// vertically and draws the bar. The overview and every detail view use it.
///
/// `body` sits in a block viewport, so it keeps its content height and overflows.
/// Laid out as flex items of the viewport itself, clipping children (`Card`,
/// `CodeBlock`: `overflow_hidden` drops their automatic minimum height to zero)
/// shrank to fit instead: cut-off rows, squeezed collapsed headers, and nothing
/// left to scroll.
pub(super) fn rail_scroll_view(
    id: &'static str,
    bar_id: &'static str,
    handle: &ScrollHandle,
    body: gpui::Div,
) -> gpui::Div {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(body.w_full().min_w_0()),
        )
        .child(Scrollbar::vertical(bar_id, handle.clone()))
}

fn render_changes_card(
    files: &FilesState,
    active_detail: Option<&RailDetail>,
    on_open_detail: UiArgCallback<RailDetail>,
    toggle: &CardToggle<'_>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let changed: Vec<_> = files
        .rows
        .iter()
        .filter(|r| r.kinds.has_edit() || r.kinds.has_write() || r.has_diff)
        .collect();
    let count = format!("{}", changed.len());

    toggle
        .card("rail-card-changes", t!("shell-rail-card-changes"))
        .count(count)
        .body_padding(theme.spacing.s6)
        .child(div().flex().flex_col().gap(theme.spacing.s2).children(
            changed.into_iter().take(40).map(|row| {
                let path = row.path.clone();
                let selected =
                    matches!(active_detail, Some(RailDetail::FileDiff(p)) if p == &row.path);
                let on_open = on_open_detail.clone();
                div()
                    .id(SharedString::from(format!("rail-change-{path}")))
                    .h(px(24.0))
                    .px(theme.spacing.s6)
                    .rounded(theme.radii.sm)
                    .bg(if selected {
                        theme.sel
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(if selected { theme.sel } else { theme.hover }))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        on_open(RailDetail::FileDiff(path.clone()), window, cx);
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(theme.spacing.s6)
                    .child(
                        path_label(&row.path, theme.fg_dim, theme.fg)
                            .flex_1()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11),
                    )
                    .when(row.has_diff, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_shrink_0()
                                .gap(theme.spacing.s4)
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .child(
                                    div()
                                        .text_color(theme.green)
                                        .child(format!("+{}", row.added)),
                                )
                                .child(
                                    div()
                                        .text_color(theme.red)
                                        .child(format!("-{}", row.removed)),
                                ),
                        )
                    })
            }),
        ))
        .into_any_element()
}

fn render_context_mini_card(
    usage: &UsageTotals,
    rate_limits: &[RateWindowInfo],
    on_open_context: UiCallback,
    toggle: &CardToggle<'_>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let pct = usage.context_percent().unwrap_or(0);
    let used = format_tokens_compact(u64::from(usage.context_tokens));
    let win = usage
        .context_window
        .map(|w| format_tokens_compact(u64::from(w)))
        .unwrap_or_else(|| "—".to_owned());
    let cache = usage
        .cache_hit_percent()
        .map(|h| t!("shell-rail-cache-percent", pct = format!("{h:.0}")))
        .unwrap_or_else(|| t!("shell-rail-no-cache"));

    let bar_color = if pct >= 85 {
        theme.red
    } else if pct >= 65 {
        theme.yellow
    } else {
        theme.accent
    };

    toggle
        .card("rail-card-context", t!("shell-rail-card-context"))
        .count(format!("{pct}%"))
        .body_padding(theme.spacing.s8)
        .child(
            div()
                .id("rail-context-open-btn")
                .cursor_pointer()
                .flex()
                .flex_col()
                .gap(theme.spacing.s6)
                .on_click(move |_, window, cx| on_open_context(window, cx))
                .child(
                    div()
                        .w_full()
                        .h(px(6.0))
                        .rounded(theme.radii.xs)
                        .bg(theme.surface_2)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative((f32::from(pct) / 100.0).clamp(0.02, 1.0)))
                                .bg(bar_color),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .child(div().text_color(theme.fg).child(format!("{used} / {win}")))
                        .child(div().text_color(theme.fg_dim).child(cache)),
                )
                .when(!rate_limits.is_empty(), |this| {
                    this.child(
                        div()
                            .pt(theme.spacing.s6)
                            .border_t(theme.borders.thin)
                            .border_color(theme.line)
                            .child(render_rate_limit_rows_with_theme(rate_limits, true, theme)),
                    )
                }),
        )
        .into_any_element()
}
