//! The first screen: pair this phone with the computer that shows a pairing code.

use gpui::{Autocapitalize, Context, Entity, Window, div, prelude::*, px};

use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;

use crate::app::Root;
use crate::pairing::{self, PairIssue};

use super::text_field::{FieldConfig, TextField, field};
use super::theme;
use super::widgets::{Tone, button, label};

/// The device name the computer lists the phone under, until the user types another.
const DEFAULT_DEVICE_NAME: &str = "Android";

pub struct PairForm {
    scan_label: gpui::SharedString,
    pub code: Entity<TextField>,
    pub name: Entity<TextField>,
    pub busy: bool,
    pub error: Option<String>,
}

impl PairForm {
    pub fn new(scan_label: String, cx: &mut Context<Root>) -> Self {
        let name = field(
            FieldConfig {
                placeholder: DEFAULT_DEVICE_NAME,
                wrap: false,
                max_lines: 1,
                newlines: false,
                autocorrect: false,
                capitalize: Autocapitalize::Words,
            },
            cx,
        );
        Self {
            scan_label: scan_label.into(),
            code: field(
                FieldConfig {
                    placeholder: "pled://pair/1/…",
                    wrap: true,
                    max_lines: 4,
                    newlines: false,
                    autocorrect: false,
                    capitalize: Autocapitalize::None,
                },
                cx,
            ),
            name,
            busy: false,
            error: None,
        }
    }
}

impl Root {
    fn scan_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pair.busy = true;
        self.pair.error = None;
        let result = self.net.phone.scan();
        cx.spawn_in(window, async move |this, cx| {
            let code = result.await.ok().flatten();
            let _ = this.update_in(cx, |root, window, cx| {
                root.pair.busy = false;
                match code {
                    Some(code) if !code.is_empty() => {
                        // Do not mirror a scanned one-time secret into the keyboard.
                        root.start_pair(pairing::parse(&code, (now_ms() / 1000) as i64), cx);
                    }
                    Some(_) => {}
                    None => {
                        root.pair.error = Some(root.net.phone.pairing_error(PairIssue::Camera));
                        root.pair
                            .code
                            .update(cx, |field, cx| field.focus(window, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn paste_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pasted = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        let pasted = pasted.trim();
        if pasted.is_empty() {
            self.pair.error = Some(t!("tui-paste-clipboard-empty"));
        } else {
            self.pair.error = None;
            self.pair
                .code
                .update(cx, |code, cx| code.set_text(pasted, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn pair_now(&mut self, cx: &mut Context<Self>) {
        if self.pair.busy {
            return;
        }
        let code = self.pair.code.read(cx).text().trim();
        if code.is_empty() {
            self.pair.error = Some(t!("shell-remote-error-empty-code"));
            cx.notify();
            return;
        }
        self.start_pair(pairing::parse(code, (now_ms() / 1000) as i64), cx);
    }

    fn start_pair(
        &mut self,
        code: Result<pled_harness_remote_client::PairingCode, PairIssue>,
        cx: &mut Context<Self>,
    ) {
        let code = match code {
            Ok(code) => code,
            Err(issue) => {
                self.pair.error = Some(self.net.phone.pairing_error(issue));
                cx.notify();
                return;
            }
        };
        let name = self.pair.name.read(cx).text().trim().to_string();
        let name = if name.is_empty() {
            DEFAULT_DEVICE_NAME.to_string()
        } else {
            name
        };
        self.pair.busy = true;
        self.pair.error = None;
        self.net.pair(self.state_dir.clone(), code, name);
        cx.notify();
    }

    pub(crate) fn render_pair(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let busy = self.pair.busy;
        div()
            .id("pair")
            .size_full()
            .overflow_y_scroll()
            .px(px(theme::GUTTER))
            .py(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(28.))
                            .text_color(theme::strong())
                            .child("Pled Remote"),
                    )
                    .child(
                        div()
                            .text_color(theme::dim())
                            .child(t!("shell-remote-pair-instructions")),
                    ),
            )
            .child(
                button(
                    "pair-scan",
                    self.pair.scan_label.clone(),
                    Tone::Secondary,
                    !busy,
                )
                .when(!busy, |scan| {
                    scan.on_click(cx.listener(|this, _, window, cx| {
                        this.scan_code(window, cx);
                    }))
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label(t!("shell-remote-label-code")))
                    .child(self.pair.code.clone())
                    .child(
                        button(
                            "pair-paste",
                            t!("shell-shortcut-paste-plain"),
                            Tone::Secondary,
                            !busy,
                        )
                        .self_start()
                        .when(!busy, |paste| {
                            paste.on_click(
                                cx.listener(|this, _, window, cx| this.paste_code(window, cx)),
                            )
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(label(t!("settings-remote-device-name-placeholder")))
                    .child(self.pair.name.clone()),
            )
            .children(self.pair.error.clone().map(|error| {
                div()
                    .text_size(px(14.))
                    .text_color(theme::red())
                    .child(error)
            }))
            .child(
                button(
                    "pair-go",
                    if busy {
                        t!("shell-remote-button-pairing")
                    } else {
                        t!("shell-remote-button-pair")
                    },
                    Tone::Primary,
                    !busy,
                )
                .h(px(48.))
                .when(!busy, |pair| {
                    pair.on_click(cx.listener(|this, _, _, cx| this.pair_now(cx)))
                }),
            )
    }
}
