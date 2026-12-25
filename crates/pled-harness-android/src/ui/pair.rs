//! The first screen: pair this phone with Termux, Shizuku, or a remote PC.
//!
//! Deep links (`pled://pair/...`) are ALWAYS confirmation-gated: they display a confirmation card
//! and NEVER trigger pairing automatically.

use gpui::{Autocapitalize, Context, Entity, Window, div, prelude::*, px};

use pled_harness_i18n::t;
use pled_harness_types::time::now_ms;

use crate::app::{Root, Screen};
use crate::hosts::{LOCAL_SHIZUKU_ID, LOCAL_TERMUX_ID, next_remote_host_id};
use crate::pairing::{self, PairIssue};

use super::text_field::{FieldConfig, TextField, field};
use super::theme;
use super::widgets::{Tone, button, card, label};

/// The device name the computer lists the phone under, until the user types another.
const DEFAULT_DEVICE_NAME: &str = "Android";

pub struct PairForm {
    scan_label: gpui::SharedString,
    pub code: Entity<TextField>,
    pub name: Entity<TextField>,
    /// Target host directory ID for the next pairing attempt.
    pub target_host_id: Option<String>,
    /// Validated `pled://pair/...` link received via OS deep link, waiting for explicit tap.
    pub pending_link: Option<String>,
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
            target_host_id: None,
            pending_link: None,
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
            self.pair.error = Some(t!("app-paste-clipboard-empty"));
        } else {
            self.pair.error = None;
            self.pair
                .code
                .update(cx, |code, cx| code.set_text(pasted, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn confirm_pending_deep_link(&mut self, cx: &mut Context<Self>) {
        if self.pair.busy {
            return;
        }
        let Some(code) = self.pair.pending_link.take() else {
            return;
        };
        self.start_pair(pairing::parse(&code, (now_ms() / 1000) as i64), cx);
    }

    pub(crate) fn pair_now(&mut self, cx: &mut Context<Self>) {
        if self.pair.busy {
            return;
        }
        if self.pair.pending_link.is_some() {
            self.confirm_pending_deep_link(cx);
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

    pub(crate) fn start_pair(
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
        let target_id = self
            .pair
            .target_host_id
            .take()
            .unwrap_or_else(|| self.infer_pair_target_id(&code));
        self.active_host_id = target_id.clone();

        let name = self.pair.name.read(cx).text().trim().to_string();
        let name = if name.is_empty() {
            DEFAULT_DEVICE_NAME.to_string()
        } else {
            name
        };
        self.pair.busy = true;
        self.pair.error = None;
        self.pair.pending_link = None;
        let target_dir = crate::hosts::host_dir(&self.state_dir, &target_id);
        self.net.pair(target_dir, code, name);
        cx.notify();
    }

    fn infer_pair_target_id(&self, code: &pled_harness_remote_client::PairingCode) -> String {
        if code.relay_url.starts_with("tcp://")
            && (self.active_host_id == LOCAL_TERMUX_ID || self.active_host_id == LOCAL_SHIZUKU_ID)
        {
            return self.active_host_id.clone();
        }
        next_remote_host_id(&self.state_dir)
    }

    pub(crate) fn render_pair(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let busy = self.pair.busy;
        let can_back = !self.hosts.is_empty();
        let target_label = match self.pair.target_host_id.as_deref() {
            Some(LOCAL_TERMUX_ID) => "Termux".to_string(),
            Some(LOCAL_SHIZUKU_ID) => "Shizuku".to_string(),
            Some(other) => other.to_string(),
            None => "host".to_string(),
        };
        let pending_link = self.pair.pending_link.is_some();

        div()
            .id("pair")
            .size_full()
            .overflow_y_scroll()
            .px(px(theme::GUTTER))
            .py(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .when(can_back, |col| {
                col.child(
                    button("pair-back", "‹ Back to hosts", Tone::Quiet, !busy)
                        .self_start()
                        .when(!busy, |back| {
                            back.on_click(cx.listener(|this, _, _, cx| {
                                this.pair.pending_link = None;
                                this.pair.target_host_id = None;
                                this.pair.error = None;
                                this.screen = Screen::Sessions;
                                cx.notify();
                            }))
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(28.))
                            .text_color(theme::strong())
                            .child("Pled"),
                    )
                    .child(
                        div()
                            .text_color(theme::dim())
                            .child(t!("shell-remote-pair-instructions")),
                    ),
            )
            .when(pending_link, |col| {
                col.child(
                    card()
                        .border_color(theme::cyan())
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .text_color(theme::strong())
                                .child(format!("Pairing link received for {target_label}")),
                        )
                        .child(
                            div()
                                .text_size(px(theme::SMALL_SIZE))
                                .text_color(theme::dim())
                                .child(
                                    "For your security, pairing links never connect automatically. \
                                     Tap Confirm & Pair only if you generated this link yourself.",
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .child(
                                    button("pair-link-dismiss", "Dismiss", Tone::Secondary, !busy)
                                        .flex_1()
                                        .when(!busy, |btn| {
                                            btn.on_click(cx.listener(|this, _, _, cx| {
                                                this.pair.pending_link = None;
                                                cx.notify();
                                            }))
                                        }),
                                )
                                .child(
                                    button(
                                        "pair-link-confirm",
                                        "Confirm & Pair",
                                        Tone::Primary,
                                        !busy,
                                    )
                                    .flex_1()
                                    .when(!busy, |btn| {
                                        btn.on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_pending_deep_link(cx);
                                        }))
                                    }),
                                ),
                        ),
                )
            })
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
