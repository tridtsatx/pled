//! Dismissible floating toast/notice cards in the bottom-right corner of the workspace.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, MouseButton, div, px};
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;

use crate::app::{AppModel, is_model_unavailable_error};

use crate::icons::x_icon;
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonSize, ButtonVariant, ErrorText, format_error_text};

use super::root::Shell;

/// Callbacks wired from [`Shell`] into the floating toast stack.
pub struct ToastActions {
    pub on_dismiss: super::UiArgCallback<usize>,
    pub on_choose_model: super::UiCallback,
    pub on_cancel_login: super::UiArgCallback<String>,
}

impl Shell {
    pub(super) fn render_toasts_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let w_dismiss = cx.weak_entity();
        let w_model = cx.weak_entity();
        let w_cancel = cx.weak_entity();
        render_toasts(
            self.app.read(cx),
            ToastActions {
                on_dismiss: Rc::new(move |idx, _, cx| {
                    if let Some(shell) = w_dismiss.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app.update(cx, |app, cx| {
                                app.dismiss_toast(idx, cx);
                            });
                        });
                    }
                }),
                on_choose_model: Rc::new(move |window, cx| {
                    if let Some(shell) = w_model.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.open_model_picker(None, window, cx);
                        });
                    }
                }),
                on_cancel_login: Rc::new(move |provider, _, cx| {
                    if let Some(shell) = w_cancel.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.app.update(cx, |app, cx| {
                                app.cancel_login(provider, cx);
                            });
                        });
                    }
                }),
            },
            cx,
        )
    }
}

/// Renders non-blocking, dismissible trailing toasts in the bottom-right corner of the workspace.
///
/// Every toast carries an explicit close button, closes on `Esc` when topmost, and clears on the
/// next user action (no idle timers). Model-unavailable errors also offer a "Choose a model" CTA.
pub fn render_toasts(app: &AppModel, actions: ToastActions, cx: &App) -> Option<AnyElement> {
    if app.core.toasts.is_empty() {
        return None;
    }
    let theme = cx.theme().clone();
    let visible: Vec<(usize, _)> = app
        .core
        .toasts
        .iter()
        .enumerate()
        .rev()
        .take(3)
        .map(|(idx, toast)| (idx, toast.clone()))
        .collect();

    let on_dismiss = actions.on_dismiss;
    let on_choose_model = actions.on_choose_model;
    let on_cancel_login = actions.on_cancel_login;

    Some(
        div()
            .id("shell-toasts")
            .occlude()
            .absolute()
            .bottom(theme.spacing.s16)
            .right(theme.spacing.s16)
            .w(theme.components.toast.width)
            .flex()
            .flex_col()
            .gap(theme.spacing.s6)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .children(visible.into_iter().map(|(idx, toast)| {
                let (border, fg) = match toast.level {
                    ToastLevel::Info => (theme.line_strong, theme.fg),
                    ToastLevel::Success => (theme.green.opacity(0.5), theme.green),
                    ToastLevel::Warn => (theme.yellow.opacity(0.55), theme.yellow),
                    ToastLevel::Error => (theme.red.opacity(0.55), theme.red),
                };
                let count_label = toast.count_label();
                let show_model_cta = matches!(toast.level, ToastLevel::Error | ToastLevel::Warn)
                    && is_model_unavailable_error(&toast.title, toast.detail.as_deref());
                let is_err_or_warn = matches!(toast.level, ToastLevel::Error | ToastLevel::Warn);
                let turn_failed_str = t!("shell-toast-turn-failed");
                let is_turn_failed = toast.title.trim().eq_ignore_ascii_case("turn failed")
                    || toast.title.trim() == turn_failed_str;
                let combined_turn_err = if is_err_or_warn && is_turn_failed {
                    toast
                        .detail
                        .as_deref()
                        .map(str::trim)
                        .filter(|d| !d.is_empty())
                        .map(|d| t!("shell-toast-turn-failed-detail", detail = d))
                } else {
                    None
                };
                let (title_el, detail_to_render): (AnyElement, Option<String>) =
                    if let Some(combined) = combined_turn_err {
                        (
                            ErrorText::new(("shell-toast-title", idx), &combined)
                                .color(fg)
                                .detail_color(theme.fg_dim)
                                .text_size(theme.font_sizes.fs_12)
                                .into_any_element(),
                            None,
                        )
                    } else if is_err_or_warn && toast.detail.is_none() {
                        let raw_title = if is_turn_failed {
                            &turn_failed_str
                        } else {
                            &toast.title
                        };
                        (
                            ErrorText::new(("shell-toast-title", idx), raw_title)
                                .color(fg)
                                .detail_color(theme.fg_dim)
                                .text_size(theme.font_sizes.fs_12)
                                .into_any_element(),
                            None,
                        )
                    } else {
                        let title = if is_turn_failed {
                            turn_failed_str
                        } else {
                            toast.title
                        };
                        let title_display = if is_err_or_warn {
                            format_error_text(&title).summary
                        } else {
                            title
                        };
                        (
                            div()
                                .text_size(theme.font_sizes.fs_12)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(title_display)
                                .into_any_element(),
                            toast.detail,
                        )
                    };
                let dismiss_cb = on_dismiss.clone();
                let dismiss_for_model = on_dismiss.clone();
                let dismiss_for_cancel = on_dismiss.clone();
                let choose_model_cb = on_choose_model.clone();
                let cancel_login_cb = on_cancel_login.clone();
                let cancel_provider = toast.cancel_login_provider.clone();

                div()
                    .id(("shell-toast", idx))
                    .p(theme.components.toast.padding)
                    .rounded(theme.components.toast.radius)
                    .border(theme.components.toast.border_width)
                    .border_color(border)
                    .bg(theme.components.toast.bg)
                    .shadow(vec![theme.shadow_pop.clone()])
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s4)
                    .font_family(theme.fonts.ui.clone())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap(theme.spacing.s6)
                            .child(div().flex_1().min_w_0().child(title_el))
                            .when_some(count_label, |row, label| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(theme.font_sizes.fs_11)
                                        .text_color(theme.fg_dim)
                                        .child(label),
                                )
                            })
                            .child(
                                div()
                                    .id(("shell-toast-close", idx))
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
                                    .on_click(move |_, window, cx| {
                                        dismiss_cb(idx, window, cx);
                                    })
                                    .child(x_icon(theme.fg_dim, px(12.0))),
                            ),
                    )
                    .when_some(detail_to_render, |d, detail| {
                        d.child(
                            ErrorText::new(("shell-toast-detail", idx), &detail)
                                .color(theme.fg_dim)
                                .detail_color(theme.fg_dim)
                                .text_size(theme.font_sizes.fs_11),
                        )
                    })
                    .when_some(cancel_provider, |d, provider| {
                        d.child(
                            div()
                                .pt(theme.spacing.s4)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(theme.spacing.s6)
                                .child(
                                    Button::new(
                                        ("shell-toast-cancel-login", idx),
                                        t!("shell-toast-cancel"),
                                    )
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(
                                        move |_, window, cx| {
                                            dismiss_for_cancel(idx, window, cx);
                                            cancel_login_cb(provider.clone(), window, cx);
                                        },
                                    ),
                                ),
                        )
                    })
                    .when(show_model_cta, |d| {
                        d.child(
                            div()
                                .pt(theme.spacing.s4)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(theme.spacing.s6)
                                .child(
                                    Button::new(
                                        ("shell-toast-choose-model", idx),
                                        t!("shell-toast-choose-model"),
                                    )
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(
                                        move |_, window, cx| {
                                            dismiss_for_model(idx, window, cx);
                                            choose_model_cb(window, cx);
                                        },
                                    ),
                                ),
                        )
                    })
            }))
            .into_any_element(),
    )
}
