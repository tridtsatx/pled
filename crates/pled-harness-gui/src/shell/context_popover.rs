//! Anchored topbar context-meter popover backed by real `UsageTotals` and
//! optional loop-transport rate-limit windows.

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, FontWeight, Pixels, SharedString, div, px};
use pled_harness_app::state::stats::session_cost_display;
use pled_harness_i18n::t;
use pled_harness_types::{RateWindowInfo, UsageTotals};

use crate::format::format_tokens_compact;
use crate::rate_limits::render_rate_limit_rows_with_theme;
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonSize, ButtonVariant, Popover, PopoverAlign, PopoverSide};

use super::UiCallback;
use super::reset_panel::ResetPanelView;
use super::reset_popover_block::{ResetCallbacks, render_reset_block};

/// The subscription side of the popover: the provider's usage windows and, for a
/// ChatGPT login, its saved usage resets with the callbacks of the reset button.
pub struct SubscriptionPanel<'a> {
    pub rate_windows: &'a [RateWindowInfo],
    pub reset: Option<(ResetPanelView, ResetCallbacks)>,
}

/// Renders the anchored Context meter popover showing real `UsageTotals` and any
/// active loop-transport subscription rate-limit windows.
pub fn render_context_popover(
    anchor: Bounds<Pixels>,
    usage: &UsageTotals,
    model_label: Option<&str>,
    subscription: SubscriptionPanel<'_>,
    on_open_context: UiCallback,
    on_compact: UiCallback,
    on_close: UiCallback,
) -> AnyElement {
    let usage = usage.clone();
    let model = model_label
        .map(str::to_owned)
        .unwrap_or_else(|| t!("shell-context-no-model"));
    let SubscriptionPanel {
        rate_windows,
        reset,
    } = subscription;
    let rate_windows = rate_windows.to_vec();

    Popover::new("topbar-context-popover", anchor, move |_window, cx| {
        let theme = cx.theme();
        let pct = usage.context_percent();
        let high_usage = pct.is_some_and(|p| p >= 75);
        let used_text = format_tokens_compact(u64::from(usage.context_tokens));
        let window_text = usage
            .context_window
            .map(|w| format_tokens_compact(u64::from(w)))
            .unwrap_or_else(|| "—".to_owned());
        let cache_text = usage
            .cache_hit_percent()
            .map(|p| format!("{p:.0}%"))
            .unwrap_or_else(|| "—".to_owned());
        let cost_text = session_cost_display(
            usage.cost_usd,
            usage.estimated_api_cost_usd,
            usage.unpriced_requests,
            4,
        )
        .unwrap_or_else(|| "—".to_owned());

        let open_ctx = on_open_context.clone();
        let compact = on_compact.clone();

        div()
            .w(px(280.0))
            .p(theme.spacing.s8)
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(theme.spacing.s8)
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme.font_sizes.fs_12)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(t!("shell-context-popover-title")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_dim)
                            .child(model.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s4)
                    .child(kv_row(
                        t!("shell-context-window"),
                        match pct {
                            Some(p) => format!("{used_text} / {window_text} ({p}%)"),
                            None => format!("{used_text} / {window_text}"),
                        },
                        cx,
                    ))
                    .child(kv_row(
                        t!("shell-context-io"),
                        format!(
                            "{} / {}",
                            format_tokens_compact(usage.input),
                            format_tokens_compact(usage.output)
                        ),
                        cx,
                    ))
                    .child(kv_row(t!("shell-context-cache-hit"), cache_text, cx))
                    .child(kv_row(
                        t!("shell-context-turns-cost"),
                        format!("{} · {cost_text}", usage.turns),
                        cx,
                    )),
            )
            .when(!rate_windows.is_empty(), |this| {
                this.child(
                    div()
                        .pt(theme.spacing.s6)
                        .border_t(theme.borders.thin)
                        .border_color(theme.line)
                        .flex()
                        .flex_col()
                        .gap(theme.spacing.s4)
                        .child(
                            div()
                                .text_size(theme.font_sizes.fs_11)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.fg_dim)
                                .child(t!("shell-context-subscription-quota")),
                        )
                        .child(render_rate_limit_rows_with_theme(
                            &rate_windows,
                            true,
                            theme,
                        )),
                )
            })
            .when_some(reset.as_ref(), |this, (view, callbacks)| {
                this.child(render_reset_block(view, callbacks, cx))
            })
            .child(
                div()
                    .pt(theme.spacing.s6)
                    .border_t(theme.borders.thin)
                    .border_color(theme.line)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(theme.spacing.s6)
                    .child(
                        Button::new("ctx-pop-open-view", t!("shell-context-view-button"))
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, window, cx| open_ctx(window, cx)),
                    )
                    .child(
                        Button::new("ctx-pop-compact", t!("shell-context-compact-button"))
                            .variant(if high_usage {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Ghost
                            })
                            .size(ButtonSize::Sm)
                            .on_click(move |_, window, cx| compact(window, cx)),
                    ),
            )
    })
    .preferred_side(PopoverSide::Bottom)
    .preferred_align(PopoverAlign::End)
    .ignore_anchor_mouse_down_out(true)
    .on_close(move |window, cx| on_close(window, cx))
    .into_any_element()
}

pub(super) fn kv_row(label: impl Into<SharedString>, value: String, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s8)
        .min_w_0()
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_dim)
                .child(label.into()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_strong)
                .child(SharedString::from(value)),
        )
        .into_any_element()
}
