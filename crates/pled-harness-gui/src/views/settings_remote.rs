//! Settings › Remote: the relay link, "Pair a device" with its QR code and pasteable
//! code, and the paired devices (rename, revoke). The enable switch and the relay URL
//! are ordinary registry rows above.

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, ClipboardItem, Context, Entity, Focusable, FontWeight, Window, black,
    canvas, div, fill, point, px, size, white,
};
use pled_harness_app::qr::{QUIET_ZONE, QrMatrix};
use pled_harness_i18n::t;
use pled_harness_types::{REMOTE_DEVICE_NAME_MAX_CHARS, RemotePairing};

use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::Button;

use super::settings::SettingsView;
use super::settings_logic::SettingsAction;
use super::settings_network::{card, list_row};
use super::settings_remote_logic::{
    PairButton, PairStep, device_detail, expiry_line, link_line, not_loaded, offer_open,
    pair_button, pair_hint, pair_step,
};
use super::settings_sections::section_heading;

/// Side of the QR code on screen.
const QR_SIDE: f32 = 232.0;

/// Remote page UI state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct RemotePageState {
    /// `Request::RemoteStatus` was sent by this view (once per view).
    status_requested: bool,
    pub(super) rename: Option<RenameForm>,
    /// The device whose Revoke button was pressed once: the next press confirms.
    revoke_armed: Option<String>,
    /// The QR of the open offer, encoded once per code (`None` inside: it does not fit).
    qr: Option<(String, Option<QrMatrix>)>,
    copied: bool,
    /// "Pair a device" was pressed and waits for the relay link before it opens the offer.
    pair_when_linked: bool,
    /// Why the last such wait ended without an offer (shown in the error colour).
    pair_error: Option<String>,
}

pub(super) struct RenameForm {
    device: String,
    input: Entity<InlineInput>,
}

impl RemotePageState {
    /// Keeps the cached QR in step with the offer the app holds.
    pub(super) fn sync(&mut self, pairing: Option<&RemotePairing>) {
        if pairing.is_some() {
            self.pair_error = None;
        }
        match (pairing, &self.qr) {
            (None, _) => {
                self.qr = None;
                self.copied = false;
            }
            (Some(offer), Some((code, _))) if *code == offer.code => {}
            (Some(offer), _) => {
                self.qr = Some((offer.code.clone(), QrMatrix::encode(&offer.code)));
                self.copied = false;
            }
        }
    }
}

impl SettingsView {
    /// Asks the daemon for the remote status when none has arrived yet.
    pub(super) fn request_remote_status_once(&mut self, cx: &mut Context<Self>) {
        if self.remote.status_requested || self.input.remote_status.is_some() {
            return;
        }
        self.remote.status_requested = true;
        self.emit_action(SettingsAction::RemoteRefresh, cx);
    }

    /// "Pair a device": turns Remote control on when it is off, then opens the offer as
    /// soon as the relay link is up (see [`Self::advance_pairing`]).
    fn pair_pressed(&mut self, cx: &mut Context<Self>) {
        let Some(status) = self.input.remote_status.as_deref() else {
            return;
        };
        let was_off = !status.enabled;
        self.remote.pair_when_linked = true;
        self.remote.pair_error = None;
        if was_off {
            // The same write as the switch above; the daemon picks it up and reports back.
            self.commit_value(
                "remote.enabled",
                pled_harness_config::toml::Value::Boolean(true),
                cx,
            );
        }
        self.advance_pairing(cx);
        cx.notify();
    }

    /// Moves a waiting pairing on with the daemon's latest report.
    pub(super) fn advance_pairing(&mut self, cx: &mut Context<Self>) {
        if !self.remote.pair_when_linked {
            return;
        }
        let Some(status) = self.input.remote_status.as_deref() else {
            return;
        };
        // The window's own switch leads the daemon's report; either one on counts.
        match pair_step(self.config.remote.enabled || status.enabled, status) {
            PairStep::Wait => {}
            PairStep::Start => {
                self.remote.pair_when_linked = false;
                self.emit_action(SettingsAction::RemoteStartPairing, cx);
            }
            PairStep::Fail(message) => {
                self.remote.pair_when_linked = false;
                self.remote.pair_error = Some(message);
            }
            PairStep::Abandon => self.remote.pair_when_linked = false,
        }
    }

    fn begin_rename(
        &mut self,
        device: String,
        current: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak_submit = cx.weak_entity();
        let weak_cancel = weak_submit.clone();
        let input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("settings-remote-device-name-placeholder"),
                cx,
            )
            .max_chars(REMOTE_DEVICE_NAME_MAX_CHARS)
            .on_submit(move |_text, _window, cx| {
                if let Some(view) = weak_submit.upgrade() {
                    view.update(cx, |this, cx| this.submit_rename(cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(view) = weak_cancel.upgrade() {
                    view.update(cx, |this, cx| {
                        this.remote.rename = None;
                        this.restore_focus(window, cx);
                        cx.notify();
                    });
                }
            })
        });
        input.update(cx, |input, cx| input.set_text(current, window, cx));
        input.focus_handle(cx).focus(window, cx);
        self.remote.rename = Some(RenameForm { device, input });
        cx.notify();
    }

    fn submit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.remote.rename.take() else {
            return;
        };
        let name = form.input.read(cx).text().trim().to_owned();
        if !name.is_empty() {
            self.emit_action(
                SettingsAction::RemoteRename {
                    device: form.device,
                    name,
                },
                cx,
            );
        }
        cx.notify();
    }

    fn revoke(&mut self, device: &str, cx: &mut Context<Self>) {
        if self.remote.revoke_armed.as_deref() == Some(device) {
            self.remote.revoke_armed = None;
            self.emit_action(
                SettingsAction::RemoteRevoke {
                    device: device.to_owned(),
                },
                cx,
            );
        } else {
            self.remote.revoke_armed = Some(device.to_owned());
        }
        cx.notify();
    }
}

/// The QR code: dark modules (merged into runs per row) on a white field with its
/// quiet zone, the module size a whole number of pixels so the edges stay crisp.
fn qr_element(matrix: QrMatrix) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let modules = matrix.size();
            let total = modules + 2 * QUIET_ZONE;
            let side = f32::from(bounds.size.width.min(bounds.size.height));
            let module = (side / total as f32).floor().max(1.0);
            let span = module * total as f32;
            let origin = point(
                bounds.origin.x + (bounds.size.width - px(span)) * 0.5,
                bounds.origin.y + (bounds.size.height - px(span)) * 0.5,
            );
            window.paint_quad(fill(Bounds::new(origin, size(px(span), px(span))), white()));
            for y in 0..modules {
                let mut x = 0;
                while x < modules {
                    if !matrix.is_dark(x, y) {
                        x += 1;
                        continue;
                    }
                    let start = x;
                    while x < modules && matrix.is_dark(x, y) {
                        x += 1;
                    }
                    let run = Bounds::new(
                        point(
                            origin.x + px(module * (QUIET_ZONE + start) as f32),
                            origin.y + px(module * (QUIET_ZONE + y) as f32),
                        ),
                        size(px(module * (x - start) as f32), px(module)),
                    );
                    window.paint_quad(fill(run, black()));
                }
            }
        },
    )
    .size(px(QR_SIDE))
}

fn hint(text: String, theme: &Theme) -> gpui::Div {
    div()
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .child(text)
}

/// The relay link, the pairing offer and the device list.
pub(super) fn render_remote_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let status = view.input.remote_status.as_deref();
    let now = chrono::Utc::now().timestamp();
    let enabled = status.is_some_and(|status| status.enabled);
    let pair_state = pair_button(status, view.remote.pair_when_linked);
    let offer = offer_open(view.input.remote_pairing.as_deref(), status, now);

    let link = status.map_or_else(not_loaded, link_line);
    let pair_card = card(theme)
        .child(section_heading(&t!("settings-remote-pair-title"), theme))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s12)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_13)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .truncate()
                        .child(link),
                )
                .when(offer.is_none(), |this| {
                    this.child(
                        Button::new("settings-remote-pair", t!("settings-remote-button-pair"))
                            .primary()
                            .small()
                            .disabled(pair_state != PairButton::Ready)
                            .on_click(cx.listener(|this, _, _window, cx| this.pair_pressed(cx))),
                    )
                }),
        )
        .when(status.is_some() && offer.is_none(), |this| {
            this.child(hint(
                pair_hint(enabled, view.remote.pair_when_linked),
                theme,
            ))
        })
        .when_some(view.remote.pair_error.clone(), |this, error| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.red)
                    .child(error),
            )
        })
        .when_some(offer, |this, offer| {
            let code = offer.code.clone();
            let copied = view.remote.copied;
            let qr = view
                .remote
                .qr
                .as_ref()
                .and_then(|(_, matrix)| matrix.clone());
            this.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(theme.spacing.s16)
                    .items_start()
                    .when_some(qr, |row, matrix| row.child(qr_element(matrix)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(theme.spacing.s8)
                            .child(hint(t!("settings-remote-offer-hint"), theme))
                            .child(hint(expiry_line(offer.expires_at, now), theme))
                            .child(
                                // The whole code, wrapped: it is what a user reads out or retypes.
                                div()
                                    .w_full()
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_12)
                                    .text_color(theme.fg_dim)
                                    .child(code.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(theme.spacing.s6)
                                    .child(
                                        Button::new(
                                            "settings-remote-copy",
                                            if copied {
                                                t!("settings-remote-button-copied")
                                            } else {
                                                t!("settings-remote-button-copy")
                                            },
                                        )
                                        .small()
                                        .on_click(
                                            cx.listener(move |this, _, _window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    code.clone(),
                                                ));
                                                this.remote.copied = true;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        Button::new(
                                            "settings-remote-cancel",
                                            t!("settings-remote-button-cancel"),
                                        )
                                        .ghost()
                                        .small()
                                        .on_click(
                                            cx.listener(|this, _, _window, cx| {
                                                this.emit_action(
                                                    SettingsAction::RemoteCancelPairing,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            )
        });

    let devices = status
        .map(|status| status.devices.as_slice())
        .unwrap_or_default();
    let rows = devices.iter().enumerate().map(|(ix, device)| {
        let id = device.id.clone();
        let renaming = view
            .remote
            .rename
            .as_ref()
            .filter(|form| form.device == device.id);
        let armed = view.remote.revoke_armed.as_deref() == Some(device.id.as_str());
        let name_cell = match renaming {
            Some(form) => div().flex_1().min_w_0().child(form.input.clone()),
            None => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_color(theme.fg_strong)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(device.name.clone()),
                )
                .child(hint(
                    device_detail(device.connected, device.paired_at, device.last_seen, now),
                    theme,
                )),
        };
        let rename_id = id.clone();
        let rename_name = device.name.clone();
        let revoke_id = id.clone();
        list_row(theme)
            .child(
                div()
                    .size(px(8.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(if device.connected {
                        theme.green
                    } else {
                        theme.line_strong
                    }),
            )
            .child(name_cell)
            .child(if renaming.is_some() {
                Button::new(
                    ("settings-remote-rename-save", ix),
                    t!("settings-remote-button-save"),
                )
                .primary()
                .small()
                .on_click(cx.listener(|this, _, _window, cx| this.submit_rename(cx)))
            } else {
                Button::new(
                    ("settings-remote-rename", ix),
                    t!("settings-remote-button-rename"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin_rename(rename_id.clone(), &rename_name, window, cx);
                }))
            })
            .child(
                Button::new(
                    ("settings-remote-revoke", ix),
                    if armed {
                        t!("settings-remote-button-revoke-confirm")
                    } else {
                        t!("settings-remote-button-revoke")
                    },
                )
                .small()
                .when(armed, Button::danger)
                .when(!armed, Button::ghost)
                .on_click(cx.listener(move |this, _, _window, cx| this.revoke(&revoke_id, cx))),
            )
    });

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s24)
        .child(pair_card)
        .child(
            card(theme)
                .child(section_heading(&t!("settings-remote-devices-title"), theme))
                .when(devices.is_empty(), |this| {
                    this.child(hint(t!("settings-remote-devices-empty"), theme))
                })
                .child(div().flex().flex_col().children(rows))
                .when(!devices.is_empty(), |this| {
                    this.child(hint(t!("settings-remote-revoke-hint"), theme))
                }),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "settings_remote_tests.rs"]
mod settings_remote_tests;
