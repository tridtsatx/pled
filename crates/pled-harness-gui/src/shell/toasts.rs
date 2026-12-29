//! Dismissible floating toast/notice cards in the bottom-right corner of the workspace.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, BoxShadow, Context, FontWeight, MouseButton, deferred, div, point, px,
};
use pled_harness_i18n::t;
use pled_harness_types::ToastLevel;

use crate::app::{AppModel, is_model_unavailable_error};

use crate::icons::{alert_triangle_icon, check_icon, info_icon, x_icon};
use crate::theme::{ActiveTheme as _, ThemeMode, mix};
use crate::widgets::{Button, ButtonSize, ButtonVariant, ErrorText, format_error_text};

use super::root::Shell;

const TOAST_TIMER_SLACK: Duration = Duration::from_millis(20);
const TOAST_UNHOVER_GRACE: Duration = Duration::from_millis(1500);

/// Callbacks wired from [`Shell`] into the floating toast stack.
pub struct ToastActions {
    pub on_dismiss: super::UiArgCallback<usize>,
    pub on_choose_model: super::UiCallback,
    pub on_cancel_login: super::UiArgCallback<String>,
    pub on_hover: super::UiArgCallback<bool>,
}

impl Shell {
    pub(super) fn sync_toast_timer(&mut self, cx: &mut Context<Self>) {
        self.sync_toast_timer_with_floor(Duration::ZERO, cx);
    }

    /// Arms the auto-dismiss timer when toasts are visible without a running timer,
    /// or re-arms it when a newer toast expires sooner than the currently scheduled deadline.
    pub(super) fn ensure_toast_timer(&mut self, cx: &mut Context<Self>) {
        if self.app.read(cx).core.toasts.is_empty() || self.toast_hovered {
            return;
        }
        let Some(next) = self.app.read(cx).core.next_toast_expiry() else {
            return;
        };
        let needs_arm = match (self.toast_timer_task.is_some(), self.toast_timer_deadline) {
            (false, _) => true,
            (true, Some(scheduled)) => next < scheduled,
            (true, None) => true,
        };
        if needs_arm {
            self.sync_toast_timer(cx);
        }
    }

    fn sync_toast_timer_with_floor(&mut self, min_delay: Duration, cx: &mut Context<Self>) {
        if self.app.read(cx).core.toasts.is_empty() {
            self.toast_hovered = false;
            self.toast_timer_deadline = None;
            self.toast_timer_task = None;
            return;
        }
        if self.toast_hovered {
            self.toast_timer_deadline = None;
            self.toast_timer_task = None;
            return;
        }
        let Some(deadline) = self.app.read(cx).core.next_toast_expiry() else {
            self.toast_timer_deadline = None;
            self.toast_timer_task = None;
            return;
        };
        let delay = deadline
            .saturating_duration_since(Instant::now())
            .saturating_add(TOAST_TIMER_SLACK)
            .max(min_delay);
        self.toast_timer_deadline = Some(deadline);
        self.toast_timer_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |shell, cx| shell.on_toast_timer(cx));
        }));
    }

    pub(super) fn set_toast_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.toast_hovered == hovered {
            return;
        }
        self.toast_hovered = hovered;
        if hovered {
            self.toast_timer_deadline = None;
            self.toast_timer_task = None;
        } else {
            self.sync_toast_timer_with_floor(TOAST_UNHOVER_GRACE, cx);
        }
    }

    fn on_toast_timer(&mut self, cx: &mut Context<Self>) {
        self.toast_timer_deadline = None;
        self.toast_timer_task = None;
        if self.toast_hovered {
            return;
        }
        let now = Instant::now();
        self.app.update(cx, |app, cx| {
            app.expire_toasts(now, cx);
        });
        cx.notify();
        if self.toast_timer_task.is_none() {
            self.sync_toast_timer(cx);
        }
    }

    pub(super) fn render_toasts_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let w_dismiss = cx.weak_entity();
        let w_model = cx.weak_entity();
        let w_cancel = cx.weak_entity();
        let w_hover = cx.weak_entity();
        render_toasts(
            self.app.read(cx),
            ToastActions {
                on_dismiss: Rc::new(move |idx, _, cx| {
                    if let Some(shell) = w_dismiss.upgrade() {
                        shell.update(cx, |this, cx| {
                            let empty = this.app.update(cx, |app, cx| {
                                app.dismiss_toast(idx, cx);
                                app.core.toasts.is_empty()
                            });
                            if empty {
                                this.toast_hovered = false;
                                this.toast_timer_deadline = None;
                                this.toast_timer_task = None;
                            } else {
                                this.sync_toast_timer(cx);
                            }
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
                on_hover: Rc::new(move |hovered, _, cx| {
                    if let Some(shell) = w_hover.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.set_toast_hovered(hovered, cx);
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
/// Every toast carries an explicit close button, closes on `Esc` when topmost, auto-dismisses
/// (6 s for info/success, 10 s for warn/error, paused while hovered; in-flight login toasts stay
/// until login completes or is cancelled; no idle timer when none are queued), and clears on the
/// next user action. Model-unavailable errors also offer a "Choose a model" CTA.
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
    let on_hover = actions.on_hover;

    let ambient_shadow = BoxShadow {
        color: crate::theme::rgba_u8(
            0,
            0,
            0,
            if matches!(theme.mode, ThemeMode::Dark) {
                0.22
            } else {
                0.08
            },
        ),
        offset: point(px(0.0), px(2.0)),
        blur_radius: px(6.0),
        spread_radius: px(0.0),
        inset: false,
    };

    let stack = div()
        .id("shell-toasts")
        .occlude()
        .absolute()
        .bottom(theme.spacing.s16)
        .right(theme.spacing.s16)
        .flex()
        .flex_col()
        .items_end()
        .gap(theme.spacing.s8)
        .on_hover(move |hovered, window, cx| {
            on_hover(*hovered, window, cx);
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .children(visible.into_iter().map(|(idx, toast)| {
            let (accent, badge_bg) = match toast.level {
                ToastLevel::Info => (theme.cyan, theme.cyan_soft),
                ToastLevel::Success => (theme.green, theme.green_soft),
                ToastLevel::Warn => (theme.yellow, theme.yellow_soft),
                ToastLevel::Error => (theme.red, theme.red_soft),
            };
            let border = mix(theme.line_strong, accent, 0.28);
            let badge_icon: AnyElement = match toast.level {
                ToastLevel::Info => info_icon(accent, px(12.0)).into_any_element(),
                ToastLevel::Success => check_icon(accent, px(12.0)).into_any_element(),
                ToastLevel::Warn | ToastLevel::Error => {
                    alert_triangle_icon(accent, px(12.0)).into_any_element()
                }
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
            let uses_error_text_title =
                combined_turn_err.is_some() || (is_err_or_warn && toast.detail.is_none());
            let toast_id = toast.id as usize;
            let (title_el, detail_to_render): (AnyElement, Option<String>) =
                if let Some(combined) = combined_turn_err {
                    (
                        ErrorText::new(("shell-toast-title", toast_id), &combined)
                            .color(theme.fg_strong)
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
                        ErrorText::new(("shell-toast-title", toast_id), raw_title)
                            .color(theme.fg_strong)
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
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.fg_strong)
                            .child(title_display)
                            .into_any_element(),
                        toast.detail,
                    )
                };
            let cancel_provider = toast.cancel_login_provider.clone();
            let has_body_extras =
                detail_to_render.is_some() || cancel_provider.is_some() || show_model_cta;
            let body_dismissable = !has_body_extras && !uses_error_text_title;

            let dismiss_cb = on_dismiss.clone();
            let body_dismiss_cb = on_dismiss.clone();
            let dismiss_for_model = on_dismiss.clone();
            let dismiss_for_cancel = on_dismiss.clone();
            let choose_model_cb = on_choose_model.clone();
            let cancel_login_cb = on_cancel_login.clone();

            div()
                .id(("shell-toast", toast_id))
                .min_w(px(220.0))
                .max_w(theme.components.toast.width)
                .px(theme.spacing.s12)
                .py(theme.components.toast.padding)
                .rounded(theme.components.toast.radius)
                .border(theme.components.toast.border_width)
                .border_color(border)
                .bg(theme.components.toast.bg)
                .shadow(vec![ambient_shadow.clone(), theme.shadow_pop.clone()])
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .font_family(theme.fonts.ui.clone())
                .when(body_dismissable, |card| {
                    card.cursor_pointer().on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        body_dismiss_cb(idx, window, cx);
                    })
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .when(!has_body_extras, |row| row.items_center())
                        .when(has_body_extras, |row| row.items_start())
                        .justify_between()
                        .gap(theme.spacing.s8)
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(22.0))
                                .rounded(theme.radii.sm)
                                .bg(badge_bg)
                                .child(badge_icon),
                        )
                        .child(div().flex_1().min_w_0().child(title_el))
                        .when_some(count_label, |row, label| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .px(theme.spacing.s6)
                                    .py(px(1.0))
                                    .rounded(theme.radii.sm)
                                    .bg(theme.surface_2)
                                    .border(theme.borders.thin)
                                    .border_color(theme.line)
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_11)
                                    .text_color(theme.fg_dim)
                                    .child(label),
                            )
                        })
                        .child(
                            div()
                                .id(("shell-toast-close", toast_id))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(22.0))
                                .rounded(theme.radii.sm)
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.hover))
                                .active(|s| s.bg(theme.sel))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    dismiss_cb(idx, window, cx);
                                })
                                .child(x_icon(theme.fg_dim, px(12.0))),
                        ),
                )
                .when_some(detail_to_render, |d, detail| {
                    d.child(
                        div().pl(px(30.0)).w_full().min_w_0().child(
                            ErrorText::new(("shell-toast-detail", toast_id), &detail)
                                .color(theme.fg_dim)
                                .detail_color(theme.fg_dim)
                                .text_size(theme.font_sizes.fs_11),
                        ),
                    )
                })
                .when_some(cancel_provider, |d, provider| {
                    d.child(
                        div()
                            .pl(px(30.0))
                            .pt(theme.spacing.s4)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .child(
                                Button::new(
                                    ("shell-toast-cancel-login", toast_id),
                                    t!("shell-toast-cancel"),
                                )
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .on_click(move |_, window, cx| {
                                    dismiss_for_cancel(idx, window, cx);
                                    cancel_login_cb(provider.clone(), window, cx);
                                }),
                            ),
                    )
                })
                .when(show_model_cta, |d| {
                    d.child(
                        div()
                            .pl(px(30.0))
                            .pt(theme.spacing.s4)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .child(
                                Button::new(
                                    ("shell-toast-choose-model", toast_id),
                                    t!("shell-toast-choose-model"),
                                )
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .on_click(move |_, window, cx| {
                                    dismiss_for_model(idx, window, cx);
                                    choose_model_cb(window, cx);
                                }),
                            ),
                    )
                })
        }));

    Some(deferred(stack).with_priority(5).into_any_element())
}

#[cfg(test)]
#[path = "toasts_tests.rs"]
mod tests;
