//! Settings › Privacy: the anonymous usage stats card — what is sent, the id and the page
//! that shows (and deletes) everything under it, "New id" and "Delete my data". The switch
//! itself is an ordinary registry row above (`telemetry.enabled`).

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, div};
use pled_harness_i18n::{key, t, tr};
use pled_harness_types::TelemetryStatus;

use crate::theme::Theme;
use crate::widgets::Button;

use super::settings::SettingsView;
use super::settings_logic::SettingsAction;
use super::settings_network::card;
use super::settings_privacy_logic::{has_id, id_line, last_sent_line};
use super::settings_remote_logic::not_loaded;
use super::settings_sections::section_heading;
use super::settings_update::{hint, line};

/// Message keys for the "What is sent" telemetry fields list (matching `TELEMETRY_FIELDS`).
const PRIVACY_FIELD_KEYS: [&str; 8] = [
    key!("settings-privacy-field-models"),
    key!("settings-privacy-field-tools"),
    key!("settings-privacy-field-bash"),
    key!("settings-privacy-field-errors"),
    key!("settings-privacy-field-crashes"),
    key!("settings-privacy-field-system"),
    key!("settings-privacy-field-version"),
    key!("settings-privacy-field-frontends"),
];

/// Privacy page UI state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct PrivacyPageState {
    /// `Request::TelemetryStatus` was sent by this view (once per view).
    status_requested: bool,
    /// The "What is sent" list is open.
    pub(super) what_open: bool,
    /// "Delete my data" was pressed once: the next press confirms.
    delete_armed: bool,
    /// "New id" was pressed once while the server still holds data of the old one.
    new_id_armed: bool,
    copied: Option<Copied>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Copied {
    Id,
    Page,
}

impl SettingsView {
    /// Asks the daemon for the telemetry status when none has arrived yet.
    pub(super) fn request_telemetry_status_once(&mut self, cx: &mut Context<Self>) {
        if self.privacy.status_requested || self.input.telemetry_status.is_some() {
            return;
        }
        self.privacy.status_requested = true;
        self.emit_action(SettingsAction::TelemetryRefresh, cx);
    }
}

fn copy_button(
    id: &'static str,
    kind: Copied,
    text: String,
    copied: Option<Copied>,
    cx: &mut Context<SettingsView>,
) -> Button {
    let label = match (kind, copied == Some(kind)) {
        (Copied::Id, false) => t!("settings-privacy-button-copy-id"),
        (Copied::Id, true) => t!("settings-privacy-button-copied-id"),
        (Copied::Page, false) => t!("settings-privacy-button-copy-page"),
        (Copied::Page, true) => t!("settings-privacy-button-copied-page"),
    };
    Button::new(id, label)
        .small()
        .on_click(cx.listener(move |this, _, _window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            this.privacy.copied = Some(kind);
            cx.notify();
        }))
}

fn account_rows(
    view: &SettingsView,
    status: &TelemetryStatus,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> gpui::Div {
    let now = chrono::Utc::now().timestamp();
    let copied = view.privacy.copied;
    let mut rows = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(line(
            &t!("settings-privacy-label-id"),
            id_line(status),
            theme,
        ))
        .when_some(status.page_url.clone(), |rows, url| {
            rows.child(line(&t!("settings-privacy-label-page"), url, theme))
        })
        .child(hint(last_sent_line(status, now), theme));
    let mut buttons = div().flex().flex_row().flex_wrap().gap(theme.spacing.s6);
    if let Some(id) = status.id.clone() {
        buttons = buttons.child(copy_button(
            "settings-privacy-copy-id",
            Copied::Id,
            id,
            copied,
            cx,
        ));
    }
    if let Some(url) = status.page_url.clone() {
        let open = url.clone();
        buttons = buttons
            .child(copy_button(
                "settings-privacy-copy-page",
                Copied::Page,
                url,
                copied,
                cx,
            ))
            .child(
                Button::new(
                    "settings-privacy-open",
                    t!("settings-privacy-button-open-page"),
                )
                .small()
                .on_click(cx.listener(move |_this, _, _window, cx| cx.open_url(&open))),
            );
    }
    rows = rows.child(buttons);
    rows
}

fn danger_rows(
    view: &SettingsView,
    status: &TelemetryStatus,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> gpui::Div {
    let delete_armed = view.privacy.delete_armed;
    let holds_data = status.last_sent.is_some();
    let new_id_armed = view.privacy.new_id_armed && holds_data;
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(hint(t!("settings-privacy-danger-hint"), theme))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(theme.spacing.s6)
                .child(
                    Button::new(
                        "settings-privacy-delete",
                        if delete_armed {
                            t!("settings-privacy-confirm-delete")
                        } else {
                            t!("settings-privacy-button-delete")
                        },
                    )
                    .small()
                    .disabled(!has_id(status))
                    .on_click(cx.listener(|this, _, _window, cx| {
                        if this.privacy.delete_armed {
                            this.privacy.delete_armed = false;
                            this.emit_action(SettingsAction::TelemetryDeleteData, cx);
                        } else {
                            this.privacy.delete_armed = true;
                        }
                        cx.notify();
                    })),
                )
                .child(
                    Button::new(
                        "settings-privacy-new-id",
                        if new_id_armed {
                            t!("settings-privacy-confirm-new-id")
                        } else {
                            t!("settings-privacy-button-new-id")
                        },
                    )
                    .small()
                    .disabled(!status.enabled)
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        let holds = this
                            .input
                            .telemetry_status
                            .as_deref()
                            .is_some_and(|s| s.last_sent.is_some());
                        if holds && !this.privacy.new_id_armed {
                            this.privacy.new_id_armed = true;
                        } else {
                            this.privacy.new_id_armed = false;
                            this.emit_action(SettingsAction::TelemetryNewId, cx);
                        }
                        cx.notify();
                    })),
                ),
        )
}

/// The anonymous usage stats card.
pub(super) fn render_privacy_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let what_open = view.privacy.what_open;
    let mut card = card(theme)
        .child(section_heading(
            &t!("settings-privacy-about-heading"),
            theme,
        ))
        .child(hint(t!("settings-privacy-blurb"), theme))
        .child(
            div().flex().flex_row().child(
                Button::new(
                    "settings-privacy-what",
                    if what_open {
                        t!("settings-privacy-button-hide-what")
                    } else {
                        t!("settings-privacy-button-show-what")
                    },
                )
                .small()
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.privacy.what_open = !this.privacy.what_open;
                    cx.notify();
                })),
            ),
        );
    if what_open {
        card = card.child(
            div().flex().flex_col().gap(theme.spacing.s4).children(
                PRIVACY_FIELD_KEYS
                    .iter()
                    .map(|field_key| hint(format!("•  {}", tr(field_key)), theme)),
            ),
        );
    }
    match view.input.telemetry_status.as_deref() {
        None => card.child(hint(not_loaded(), theme)),
        Some(status) => card
            .child(section_heading(&t!("settings-privacy-id-heading"), theme))
            .child(account_rows(view, status, theme, cx))
            .child(danger_rows(view, status, theme, cx)),
    }
    .into_any_element()
}
