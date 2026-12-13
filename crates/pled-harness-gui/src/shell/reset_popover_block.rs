//! Drawing and wiring of the "Saved resets" block in the Context popover.
//! What it shows and the arm / confirm / cancel steps live in `reset_panel`.

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, div};
use pled_harness_app::action::Action;
use pled_harness_i18n::t;
use pled_harness_types::Request;

use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonSize, ButtonVariant};

use super::UiCallback;
use super::context_popover::kv_row;
use super::reset_panel::{ResetPanelView, arm, cancel, confirm};
use super::root::Shell;

/// Arm / confirm / cancel handlers of the popover's reset button.
#[derive(Clone)]
pub struct ResetCallbacks {
    pub on_arm: UiCallback,
    pub on_confirm: UiCallback,
    pub on_cancel: UiCallback,
}

pub(super) fn render_reset_block(
    view: &ResetPanelView,
    callbacks: &ResetCallbacks,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (arm_cb, confirm_cb, cancel_cb) = (
        callbacks.on_arm.clone(),
        callbacks.on_confirm.clone(),
        callbacks.on_cancel.clone(),
    );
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
                .child(t!("shell-context-reset-title")),
        )
        .child(kv_row(
            t!("shell-context-reset-available"),
            view.value_text(),
            cx,
        ))
        .when(view.can_spend() && !view.armed, |this| {
            this.child(
                Button::new("ctx-pop-reset", t!("shell-context-reset-button"))
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| arm_cb(window, cx)),
            )
        })
        .when(view.armed, |this| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_strong)
                    .child(t!("shell-context-reset-confirm-prompt")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(theme.spacing.s6)
                    .child(
                        Button::new("ctx-pop-reset-confirm", t!("shell-context-reset-button"))
                            .variant(ButtonVariant::Primary)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, window, cx| confirm_cb(window, cx)),
                    )
                    .child(
                        Button::new("ctx-pop-reset-cancel", t!("shell-context-reset-cancel"))
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, window, cx| cancel_cb(window, cx)),
                    ),
            )
        })
        .into_any_element()
}

impl Shell {
    /// The panel for the active model's provider, `None` without saved resets.
    pub(super) fn reset_panel_view(&self, cx: &App) -> Option<ResetPanelView> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let credits = self.app.read(cx).core.active_reset_credits();
        ResetPanelView::new(credits, now, self.reset_confirm_armed)
    }

    pub(super) fn reset_callbacks(&self, cx: &mut Context<Self>) -> ResetCallbacks {
        let (w_arm, w_confirm, w_cancel) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        ResetCallbacks {
            on_arm: std::rc::Rc::new(move |_, cx| {
                if let Some(shell) = w_arm.upgrade() {
                    shell.update(cx, |this, cx| this.arm_reset(cx));
                }
            }),
            on_confirm: std::rc::Rc::new(move |_, cx| {
                if let Some(shell) = w_confirm.upgrade() {
                    shell.update(cx, |this, cx| this.confirm_reset(cx));
                }
            }),
            on_cancel: std::rc::Rc::new(move |_, cx| {
                if let Some(shell) = w_cancel.upgrade() {
                    shell.update(cx, |this, cx| {
                        this.reset_confirm_armed = cancel();
                        cx.notify();
                    });
                }
            }),
        }
    }

    fn available_resets(&self, cx: &App) -> u32 {
        self.app
            .read(cx)
            .core
            .active_reset_credits()
            .map_or(0, |c| c.available)
    }

    fn arm_reset(&mut self, cx: &mut Context<Self>) {
        self.reset_confirm_armed = arm(self.reset_confirm_armed, self.available_resets(cx));
        cx.notify();
    }

    fn confirm_reset(&mut self, cx: &mut Context<Self>) {
        let (send, next) = confirm(self.reset_confirm_armed, self.available_resets(cx));
        self.reset_confirm_armed = next;
        if send {
            let provider = self
                .app
                .read(cx)
                .core
                .active_reset_credits()
                .map(|c| c.provider.clone());
            if let Some(provider) = provider {
                self.app.update(cx, |app, cx| {
                    app.dispatch_ui_action(
                        Action::Send(Request::RedeemResetCredit { provider }),
                        cx,
                    );
                });
            }
        }
        cx.notify();
    }
}
