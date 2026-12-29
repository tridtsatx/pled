//! Passphrase prompt dialog for encrypted setup `.toml` files dropped into the window.

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    MouseButton, Render, Window, deferred, div, px,
};
use pled_harness_i18n::t;

use crate::icons::x_icon;
use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ErrorText, IconButton};

/// Outcome emitted by [`SetupPassphraseDialog`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupPassphraseEvent {
    Submit { armor: String, passphrase: String },
    Cancel,
}

/// Modal dialog asking for the passphrase of an age-encrypted setup `.toml` file.
pub struct SetupPassphraseDialog {
    armor: String,
    input: Entity<InlineInput>,
    error: Option<String>,
    busy: bool,
    focus_handle: FocusHandle,
}

impl EventEmitter<SetupPassphraseEvent> for SetupPassphraseDialog {}

impl Focusable for SetupPassphraseDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SetupPassphraseDialog {
    pub fn new(armor: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let weak_submit = cx.weak_entity();
        let weak_cancel = weak_submit.clone();
        let input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("shell-setup-passphrase-placeholder"),
                cx,
            )
            .masked(true)
            .on_submit(move |_, _window, cx| {
                if let Some(dialog) = weak_submit.upgrade() {
                    dialog.update(cx, |this, cx| this.submit(cx));
                }
            })
            .on_cancel(move |_window, cx| {
                if let Some(dialog) = weak_cancel.upgrade() {
                    dialog.update(cx, |_, cx| cx.emit(SetupPassphraseEvent::Cancel));
                }
            })
        });
        input.focus_handle(cx).focus(window, cx);
        Self {
            armor,
            input,
            error: None,
            busy: false,
            focus_handle,
        }
    }

    pub fn set_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(message);
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let passphrase = self.input.read(cx).text().to_owned();
        if passphrase.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.emit(SetupPassphraseEvent::Submit {
            armor: self.armor.clone(),
            passphrase,
        });
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            cx.emit(SetupPassphraseEvent::Cancel);
            cx.stop_propagation();
        }
    }
}

impl Render for SetupPassphraseDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        let busy = self.busy;
        deferred(
            div()
                .id(("setup-passphrase-scrim", entity_id))
                .track_focus(&self.focus_handle)
                .on_key_down(cx.listener(Self::handle_key_down))
                .absolute()
                .inset_0()
                .occlude()
                .bg(theme.scrim)
                .p(theme.spacing.s16)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.emit(SetupPassphraseEvent::Cancel)),
                )
                .child(
                    div()
                        .w_full()
                        .max_w(px(380.0))
                        .p(theme.spacing.s16)
                        .rounded(theme.radii.md)
                        .border(theme.borders.thin)
                        .border_color(theme.line_strong)
                        .bg(theme.surface)
                        .shadow(vec![theme.shadow_modal.clone()])
                        .flex()
                        .flex_col()
                        .gap(theme.spacing.s12)
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(theme.font_sizes.fs_14)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.fg_strong)
                                        .child(t!("shell-setup-passphrase-title")),
                                )
                                .child(
                                    IconButton::new(
                                        ("setup-passphrase-close", entity_id),
                                        x_icon(theme.fg_dim, px(14.0)),
                                    )
                                    .on_click(cx.listener(
                                        |_, _, _, cx| {
                                            cx.emit(SetupPassphraseEvent::Cancel);
                                        },
                                    )),
                                ),
                        )
                        .child(
                            div()
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg_dim)
                                .child(t!("shell-setup-passphrase-desc")),
                        )
                        .child(self.input.clone())
                        .when_some(self.error.clone(), |this, err| {
                            this.child(
                                ErrorText::new(("setup-passphrase-err", entity_id), &err)
                                    .color(theme.red)
                                    .text_size(theme.font_sizes.fs_12),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_end()
                                .gap(theme.spacing.s6)
                                .child(
                                    Button::new(
                                        ("setup-passphrase-cancel", entity_id),
                                        t!("shell-menu-cancel"),
                                    )
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(
                                        |_, _, _, cx| {
                                            cx.emit(SetupPassphraseEvent::Cancel);
                                        },
                                    )),
                                )
                                .child(
                                    Button::new(
                                        ("setup-passphrase-apply", entity_id),
                                        t!("shell-setup-passphrase-apply"),
                                    )
                                    .primary()
                                    .small()
                                    .disabled(busy)
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.submit(cx);
                                        },
                                    )),
                                ),
                        ),
                ),
        )
        .with_priority(15)
    }
}
