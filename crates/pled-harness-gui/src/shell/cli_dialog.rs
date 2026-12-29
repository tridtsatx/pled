//! The calm, dismissible card offered once on the first launch of the macOS app: install the
//! `pled` command for Terminal. It carries the whole flow (offer, the password prompt, the
//! per-user fallback), so a cancelled prompt is answered right where it happened.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    MouseButton, Render, Window, deferred, div, px,
};
use pled_harness_i18n::t;

use crate::cli_install::{self, Outcome, USER_PATH_LINE};
use crate::icons::{terminal_icon, x_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonVariant, IconButton};

/// Key context assigned to [`CliDialog`].
pub const CLI_DIALOG_KEY_CONTEXT: &str = "CliDialog";

/// The dialog was closed (any way: Not now, OK, Esc, the close button, a click outside).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliDialogEvent {
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Phase {
    Offer,
    Working,
    Installed,
    InstalledUser(PathBuf),
    Cancelled,
    Failed(String),
}

/// The phase an install ended in; `user` is the per-user fallback.
fn phase_after(user: bool, outcome: Outcome) -> Phase {
    match outcome {
        Outcome::Done(path) if user => Phase::InstalledUser(path),
        Outcome::Done(_) => Phase::Installed,
        Outcome::Cancelled => Phase::Cancelled,
        Outcome::Failed(error) => Phase::Failed(error),
    }
}

pub struct CliDialog {
    /// The binary inside the app bundle that the link points at.
    bin: PathBuf,
    phase: Phase,
    focus_handle: FocusHandle,
}

impl EventEmitter<CliDialogEvent> for CliDialog {}

impl Focusable for CliDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl CliDialog {
    /// `take_focus`: the dialog focuses itself (not when the host app owns focus).
    pub fn new(
        bin: PathBuf,
        take_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        if take_focus {
            focus_handle.focus(window, cx);
        }
        Self {
            bin,
            phase: Phase::Offer,
            focus_handle,
        }
    }

    /// Closing is refused while the password prompt is out: its answer has nowhere to go.
    fn close(&mut self, cx: &mut Context<Self>) {
        if self.phase != Phase::Working {
            cx.emit(CliDialogEvent::Close);
        }
    }

    /// Runs the install off the UI thread (the password prompt blocks until answered).
    fn install(&mut self, user: bool, cx: &mut Context<Self>) {
        if self.phase == Phase::Working {
            return;
        }
        self.phase = Phase::Working;
        cx.notify();
        let bin = self.bin.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    if user {
                        cli_install::install_user(&bin)
                    } else {
                        cli_install::install_system(&bin)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.phase = phase_after(user, outcome);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn can_close_on_escape(&self) -> bool {
        !matches!(self.phase, Phase::Working)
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
            "escape" => {
                self.close(cx);
                cx.stop_propagation();
            }
            "enter" => {
                match self.phase {
                    Phase::Offer => self.install(false, cx),
                    Phase::Installed
                    | Phase::InstalledUser(_)
                    | Phase::Cancelled
                    | Phase::Failed(_) => self.close(cx),
                    Phase::Working => {}
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

impl Render for CliDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let text = |s: String| {
            div()
                .text_size(theme.font_sizes.fs_13)
                .line_height(px(19.0))
                .text_color(theme.fg)
                .child(s)
        };
        let dim = |s: String| {
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(s)
        };

        let working = self.phase == Phase::Working;
        let body = match &self.phase {
            Phase::Offer => div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s8)
                .child(text(t!("shell-cli-offer")))
                .child(dim(t!("shell-cli-hint-settings"))),
            Phase::Working => div().child(text(t!("shell-cli-working"))),
            Phase::Installed => div().child(text(t!("shell-cli-done"))),
            Phase::InstalledUser(path) => div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s8)
                .child(text(t!(
                    "shell-cli-user-done",
                    path = path.display().to_string()
                )))
                .child(
                    div()
                        .px(theme.spacing.s8)
                        .py(theme.spacing.s6)
                        .rounded(theme.radii.sm)
                        .border(theme.borders.thin)
                        .border_color(theme.line)
                        .bg(theme.surface_2)
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg)
                        .child(USER_PATH_LINE),
                ),
            Phase::Cancelled => div().child(text(t!("shell-cli-cancelled"))),
            Phase::Failed(error) => {
                div().child(text(t!("shell-cli-failed", error = error.clone())))
            }
        };

        let footer = div()
            .px(theme.spacing.s16)
            .py(theme.spacing.s12)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(theme.spacing.s8);
        let footer = match &self.phase {
            Phase::Offer => footer
                .child(
                    Button::new("cli-not-now", t!("shell-cli-not-now"))
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(|this, _, _window, cx| this.close(cx))),
                )
                .child(
                    Button::new("cli-install", t!("shell-cli-install"))
                        .primary()
                        .on_click(cx.listener(|this, _, _window, cx| this.install(false, cx))),
                ),
            Phase::Working => {
                footer.child(Button::new("cli-working", t!("shell-cli-working")).disabled(true))
            }
            Phase::Cancelled | Phase::Failed(_) => footer
                .child(
                    Button::new("cli-close", t!("shell-cli-ok"))
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(|this, _, _window, cx| this.close(cx))),
                )
                .child(
                    Button::new("cli-install-user", t!("shell-cli-install-user"))
                        .primary()
                        .on_click(cx.listener(|this, _, _window, cx| this.install(true, cx))),
                ),
            Phase::InstalledUser(_) => footer
                .child(
                    Button::new("cli-copy-line", t!("shell-cli-copy-line"))
                        .variant(ButtonVariant::Secondary)
                        .on_click(cx.listener(|_, _, _window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                USER_PATH_LINE.to_owned(),
                            ));
                        })),
                )
                .child(
                    Button::new("cli-ok", t!("shell-cli-ok"))
                        .primary()
                        .on_click(cx.listener(|this, _, _window, cx| this.close(cx))),
                ),
            Phase::Installed => footer.child(
                Button::new("cli-ok", t!("shell-cli-ok"))
                    .primary()
                    .on_click(cx.listener(|this, _, _window, cx| this.close(cx))),
            ),
        };

        let modal = div()
            .id(("cli-dialog", cx.entity_id()))
            .key_context(CLI_DIALOG_KEY_CONTEXT)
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
                            .child(terminal_icon(theme.fg_dim, px(15.0)))
                            .child(
                                div()
                                    .text_size(theme.font_sizes.fs_14)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_strong)
                                    .child(t!("shell-cli-title")),
                            ),
                    )
                    .child(
                        IconButton::new("cli-dialog-close", x_icon(theme.fg_dim, px(13.0)))
                            .small()
                            .disabled(working)
                            .on_click(cx.listener(|this, _, _window, cx| this.close(cx))),
                    ),
            )
            .child(div().p(theme.spacing.s16).child(body))
            .child(footer);

        deferred(
            div()
                .id("cli-dialog-scrim")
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
                    cx.listener(|this, _, _window, cx| this.close(cx)),
                )
                .child(modal),
        )
        .with_priority(20)
    }
}

#[cfg(test)]
#[path = "cli_dialog_tests.rs"]
mod cli_dialog_tests;
