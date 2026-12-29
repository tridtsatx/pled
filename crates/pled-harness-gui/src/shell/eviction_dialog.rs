//! One-time modal dialog shown when `Event::TransportEvicted` pauses an idle
//! loop-transport CLI subprocess to stay within the live-process cap.

use gpui::prelude::*;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    Render, Window, deferred, div, px,
};
use pled_harness_i18n::t;

use crate::app::{EvictionNotice, format_eviction_message};

use crate::icons::{alert_triangle_icon, check_icon, x_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonVariant, IconButton};

/// Key context assigned to [`EvictionDialog`].
pub const EVICTION_DIALOG_KEY_CONTEXT: &str = "EvictionDialog";

/// Outcome emitted when the user closes [`EvictionDialog`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvictionDialogEvent {
    Dismiss {
        dont_show_again: bool,
        open_settings: bool,
    },
}

/// Square, dense GPUI modal dialog explaining LRU loop-transport eviction.
pub struct EvictionDialog {
    notice: EvictionNotice,
    dont_show_again: bool,
    focus_handle: FocusHandle,
}

impl EventEmitter<EvictionDialogEvent> for EvictionDialog {}

impl Focusable for EvictionDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EvictionDialog {
    /// `take_focus`: the dialog focuses itself (not when the host app owns focus).
    pub fn new(
        notice: EvictionNotice,
        take_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        if take_focus {
            focus_handle.focus(window, cx);
        }
        Self {
            notice,
            dont_show_again: false,
            focus_handle,
        }
    }

    pub fn dismiss(&self, open_settings: bool, cx: &mut Context<Self>) {
        cx.emit(EvictionDialogEvent::Dismiss {
            dont_show_again: self.dont_show_again,
            open_settings,
        });
    }

    fn toggle_dont_show(&mut self, cx: &mut Context<Self>) {
        self.dont_show_again = !self.dont_show_again;
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        if ks.modifiers.modified() {
            return;
        }
        match ks.key.as_str() {
            "escape" | "enter" => {
                self.dismiss(false, cx);
                cx.stop_propagation();
            }
            "space" | " " => {
                self.toggle_dont_show(cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

impl Render for EvictionDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let message = format_eviction_message(&self.notice.provider, self.notice.cap);
        let checked = self.dont_show_again;

        let checkbox = div()
            .id("eviction-dont-show-checkbox")
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .py(theme.spacing.s2)
            .on_click(cx.listener(|this, _, _window, cx| {
                this.toggle_dont_show(cx);
            }))
            .child(
                div()
                    .size(px(14.0))
                    .rounded(theme.radii.xs)
                    .border(theme.borders.thin)
                    .border_color(if checked {
                        theme.accent_line
                    } else {
                        theme.line_strong
                    })
                    .bg(if checked {
                        theme.accent
                    } else {
                        theme.surface_2
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |d| d.child(check_icon(theme.on_accent, px(10.0)))),
            )
            .child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("shell-eviction-dont-show")),
            );

        let modal = div()
            .id(("eviction-dialog", cx.entity_id()))
            .key_context(EVICTION_DIALOG_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w_full()
            .max_w(px(440.0))
            .bg(theme.raised)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .rounded(theme.radii.lg)
            .shadow(vec![theme.shadow_modal.clone()])
            .overflow_hidden()
            .flex()
            .flex_col()
            .font_family(theme.fonts.ui.clone())
            .child(
                div()
                    .px(theme.spacing.s16)
                    .py(theme.spacing.s12)
                    .border_b(theme.borders.thin)
                    .border_color(theme.line)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(theme.spacing.s8)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s8)
                            .child(alert_triangle_icon(theme.yellow, px(15.0)))
                            .child(
                                div()
                                    .text_size(theme.font_sizes.fs_14)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_strong)
                                    .child(t!("shell-eviction-title")),
                            ),
                    )
                    .child(
                        IconButton::new("eviction-dialog-close", x_icon(theme.fg_dim, px(13.0)))
                            .small()
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.dismiss(false, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .p(theme.spacing.s16)
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s12)
                    .child(
                        div()
                            .text_size(theme.font_sizes.fs_13)
                            .line_height(px(19.0))
                            .text_color(theme.fg)
                            .child(message),
                    )
                    .child(checkbox),
            )
            .child(
                div()
                    .px(theme.spacing.s16)
                    .py(theme.spacing.s12)
                    .border_t(theme.borders.thin)
                    .border_color(theme.line)
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(theme.spacing.s8)
                    .child(
                        Button::new("eviction-open-settings", t!("shell-eviction-open-settings"))
                            .variant(ButtonVariant::Secondary)
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.dismiss(true, cx);
                            })),
                    )
                    .child(
                        Button::new("eviction-ok", t!("shell-eviction-ok"))
                            .primary()
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.dismiss(false, cx);
                            })),
                    ),
            );

        deferred(
            div()
                .id("eviction-dialog-scrim")
                .occlude()
                .absolute()
                .inset_0()
                .bg(theme.scrim)
                .flex()
                .flex_row()
                .justify_center()
                .items_start()
                .pt(px(96.0))
                .px(theme.spacing.s16)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _window, cx| {
                        this.dismiss(false, cx);
                    }),
                )
                .child(modal),
        )
        .with_priority(20)
    }
}
