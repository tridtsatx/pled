//! Primary per-cell element renderers for [`super::TranscriptView`] (user message with no
//! left accent bar, notices, warn blocks, and background completions).

use gpui::prelude::*;
use gpui::{AnyElement, App, FontWeight, MouseButton, SharedString, Window, div, px};
use pled_harness_app::state::{BackgroundKind, BackgroundOutcome, BackgroundResult};
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;

use crate::app::is_model_unavailable_error;

use crate::icons::{
    alert_triangle_icon, check_icon, copy_icon, git_branch_icon, hierarchy_icon, terminal_icon,
    x_icon,
};
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonSize, ButtonVariant, Chip, ChipTone, ErrorText};

pub use super::cells_extra::single_line_label;
use super::tools::format_duration_ms;

/// Whether a user cell maps to a durable message that can be branched.
pub fn can_branch_user(cell_id: u64) -> bool {
    pled_harness_app::state::is_persisted_item_seq(cell_id)
}

/// Whether an assistant cell is completed and backed by a durable message.
pub fn can_branch_assistant(cell_id: u64, complete: bool) -> bool {
    complete && pled_harness_app::state::is_persisted_item_seq(cell_id)
}

/// Renders a subtle inline branching action button used in transcript message footers.
pub fn render_branch_button(
    id: (&'static str, u64),
    label: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let label = label.into();
    div()
        .id(id)
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(theme.spacing.s4)
        .px(theme.spacing.s4)
        .py(px(1.0))
        .rounded(theme.radii.sm)
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(theme.font_sizes.fs_11)
        .text_color(theme.fg_faint)
        .hover(|s| s.text_color(theme.fg).bg(theme.hover))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(git_branch_icon(theme.fg_faint, px(11.0)))
        .child(label)
        .into_any_element()
}

/// Renders a subtle inline copy button for completed assistant messages.
pub fn render_copy_button(
    id: (&'static str, u64),
    copied: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let fg = if copied { theme.green } else { theme.fg_faint };
    let label = if copied {
        t!("transcript-code-copied")
    } else {
        t!("transcript-code-copy")
    };
    let icon: AnyElement = if copied {
        check_icon(fg, px(11.0)).into_any_element()
    } else {
        copy_icon(fg, px(11.0)).into_any_element()
    };
    div()
        .id(id)
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(theme.spacing.s4)
        .px(theme.spacing.s4)
        .py(px(1.0))
        .rounded(theme.radii.sm)
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(theme.font_sizes.fs_11)
        .text_color(fg)
        .hover(|s| {
            s.text_color(if copied { theme.green } else { theme.fg })
                .bg(theme.hover)
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(icon)
        .child(label)
        .into_any_element()
}

/// Renders a user message block per mockup: surface background, no border, selectable
/// text, and `Turn N · time` metadata below. `images` is the preview row of the attached images and
/// `files` the chips of the attached files.
#[allow(clippy::too_many_arguments)]
pub fn render_user_cell(
    cell_id: u64,
    turn_number: usize,
    text: &str,
    body: Option<AnyElement>,
    ts_ms: u64,
    images: Option<AnyElement>,
    files: Option<AnyElement>,
    branch_controls: Option<AnyElement>,
    now_ms: u64,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let age = format_relative_ts(ts_ms, now_ms);
    let meta_label = if age.is_empty() {
        t!("transcript-turn", number = turn_number)
    } else {
        t!("transcript-turn-age", number = turn_number, age = age)
    };

    div()
        .id(("transcript-user", cell_id))
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .pt(theme.spacing.s12)
        .px(theme.spacing.s16)
        .pb(theme.spacing.s8)
        .rounded(theme.radii.md)
        .bg(theme.surface)
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .font_family(theme.fonts.ui.clone())
        .children(images)
        .children(files)
        .when(!text.is_empty(), |this| {
            this.child(body.unwrap_or_else(|| {
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(theme.font_sizes.fs_14)
                    .line_height(px(22.0))
                    .text_color(theme.fg_strong)
                    .child(text.to_owned())
                    .into_any_element()
            }))
        })
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .w_full()
                .min_w_0()
                .gap(theme.spacing.s8)
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(div().flex_shrink_0().child(meta_label))
                .children(branch_controls),
        )
        .into_any_element()
}

/// Renders an inline daemon or client notice row with selectable text, a dismiss button,
/// and an optional "Choose a model" action when the notice reports an unavailable or
/// unconfigured model.
#[allow(clippy::too_many_arguments)]
pub fn render_notice_cell(
    cell_id: u64,
    level: ToastLevel,
    text: &str,
    body: Option<AnyElement>,
    details: Option<&str>,
    details_expanded: bool,
    on_toggle_details: impl Fn(&mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    on_choose_model: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (bg, border, fg) = match level {
        ToastLevel::Info => (theme.surface, theme.line, theme.fg_dim),
        ToastLevel::Success => (theme.green_soft, theme.green.opacity(0.35), theme.green),
        ToastLevel::Warn => (theme.yellow_soft, theme.yellow.opacity(0.4), theme.yellow),
        ToastLevel::Error => (theme.red_soft, theme.red.opacity(0.4), theme.red),
    };
    let show_model_cta = matches!(level, ToastLevel::Error | ToastLevel::Warn)
        && is_model_unavailable_error(text, None);

    div()
        .id(("transcript-notice", cell_id))
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(border)
        .bg(bg)
        .font_family(theme.fonts.ui.clone())
        .text_size(theme.font_sizes.fs_12)
        .text_color(fg)
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(theme.spacing.s8)
                .when(matches!(level, ToastLevel::Warn | ToastLevel::Error), |d| {
                    d.child(div().pt(px(1.0)).child(alert_triangle_icon(fg, px(13.0))))
                })
                .child(div().flex_1().min_w_0().child(body.unwrap_or_else(|| {
                    ErrorText::new(("transcript-notice-text", cell_id), text)
                        .color(fg)
                        .text_size(theme.font_sizes.fs_12)
                        .into_any_element()
                })))
                .child(
                    div()
                        .id(("transcript-notice-close", cell_id))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(20.0))
                        .rounded(theme.radii.sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(move |_, window, cx| on_dismiss(window, cx))
                        .child(x_icon(theme.fg_dim, px(12.0))),
                ),
        )
        .when_some(details, |d, det| {
            let det_owned = det.to_owned();
            d.child(
                div()
                    .pl(px(21.0))
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s4)
                    .child(
                        div()
                            .id(("transcript-notice-details-btn", cell_id))
                            .cursor_pointer()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_dim)
                            .hover(|s| s.text_color(theme.fg))
                            .on_click(move |_, window, cx| on_toggle_details(window, cx))
                            .child(if details_expanded {
                                t!("transcript-notice-hide-details")
                            } else {
                                t!("transcript-notice-show-details")
                            }),
                    )
                    .when(details_expanded, |inner| {
                        inner.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .p(theme.spacing.s8)
                                .rounded(theme.radii.sm)
                                .bg(theme.surface_2)
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_dim)
                                .child(det_owned),
                        )
                    }),
            )
        })
        .when(show_model_cta, |d| {
            d.child(
                div().pl(px(21.0)).flex().flex_row().items_center().child(
                    Button::new(
                        ("transcript-notice-choose-model", cell_id),
                        t!("transcript-notice-choose-model"),
                    )
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| on_choose_model(window, cx)),
                ),
            )
        })
        .into_any_element()
}

/// Renders a multi-line client warning block (e.g. older daemon build notice) with an explicit close button.
pub fn render_warn_block_cell(
    cell_id: u64,
    text: &str,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let mut lines = text.lines();
    let head = lines.next().unwrap_or(text).to_owned();
    let rest: Vec<String> = lines.map(ToOwned::to_owned).collect();

    div()
        .id(("transcript-warn-block", cell_id))
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.yellow.opacity(0.4))
        .bg(theme.yellow_soft)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .min_w_0()
                .gap(theme.spacing.s8)
                .child(alert_triangle_icon(theme.yellow, px(13.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme.fonts.ui.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.yellow)
                        .child(head),
                )
                .child(
                    div()
                        .id(("transcript-warn-block-close", cell_id))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(20.0))
                        .rounded(theme.radii.sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(move |_, window, cx| on_dismiss(window, cx))
                        .child(x_icon(theme.fg_dim, px(12.0))),
                ),
        )
        .when(!rest.is_empty(), |this| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .pl(px(21.0))
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s2)
                    .children(rest.into_iter().map(|line| {
                        div()
                            .w_full()
                            .min_w_0()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_dim)
                            .child(line)
                    })),
            )
        })
        .into_any_element()
}

/// Renders a finished background job or subagent completion line.
pub fn render_background_result_cell(
    cell_id: u64,
    result: &BackgroundResult,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (tone, icon_el): (ChipTone, AnyElement) = match result.outcome {
        BackgroundOutcome::Completed => (
            ChipTone::Green,
            check_icon(theme.green, px(13.0)).into_any_element(),
        ),
        BackgroundOutcome::Failed => (
            ChipTone::Red,
            x_icon(theme.red, px(13.0)).into_any_element(),
        ),
        BackgroundOutcome::Killed => (
            ChipTone::Yellow,
            x_icon(theme.yellow, px(13.0)).into_any_element(),
        ),
    };
    let kind_icon: AnyElement = match result.kind {
        BackgroundKind::Task => terminal_icon(theme.fg_dim, px(13.0)).into_any_element(),
        BackgroundKind::Agent => hierarchy_icon(theme.fg_dim, px(13.0)).into_any_element(),
    };
    let outcome_label = match (result.outcome, result.exit_code) {
        (BackgroundOutcome::Completed, _) => t!("transcript-task-done"),
        (BackgroundOutcome::Failed, Some(code)) => t!("transcript-task-exit", code = code),
        (BackgroundOutcome::Failed, None) => t!("transcript-task-failed"),
        (BackgroundOutcome::Killed, _) => t!("transcript-task-killed"),
    };

    div()
        .id(("transcript-bg-result", cell_id))
        .w_full()
        .flex_shrink_0()
        .h(theme.layout.row_h)
        .overflow_hidden()
        .px(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s8)
        .child(div().flex_shrink_0().flex().items_center().child(icon_el))
        .child(div().flex_shrink_0().flex().items_center().child(kind_icon))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg)
                .child(single_line_label(&result.label)),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(Chip::new(outcome_label).tone(tone).mono(true)),
        )
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(format_duration_ms(result.duration_ms)),
        )
        .into_any_element()
}

/// Formats a Unix-ms timestamp into a compact relative age (`just now`, `4m ago`, `2h ago`).
pub fn format_relative_ts(ts_ms: u64, now_ms: u64) -> String {
    if ts_ms == 0 {
        return String::new();
    }
    let delta_secs = now_ms.saturating_sub(ts_ms) / 1000;
    if delta_secs < 10 {
        t!("transcript-time-just-now")
    } else if delta_secs < 60 {
        t!("transcript-time-seconds-ago", count = delta_secs)
    } else if delta_secs < 3600 {
        t!("transcript-time-minutes-ago", count = delta_secs / 60)
    } else if delta_secs < 86_400 {
        t!("transcript-time-hours-ago", count = delta_secs / 3600)
    } else {
        t!("transcript-time-days-ago", count = delta_secs / 86_400)
    }
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod cells_tests;
