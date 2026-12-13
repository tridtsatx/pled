//! Settings › Updates: the running and the newest version, "Check now" and "Update now".
//! The two switches (check, install automatically) are ordinary registry rows above.

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, FontWeight, div};
use pled_harness_i18n::t;
use pled_harness_types::UpdateStatus;

use crate::theme::Theme;
use crate::widgets::Button;

use super::settings::SettingsView;
use super::settings_logic::SettingsAction;
use super::settings_network::card;
use super::settings_remote_logic::not_loaded;
use super::settings_sections::section_heading;
use super::settings_update_logic::{
    busy, can_install, checked_line, latest_line, manual_hint, phase_line, running_line,
};

/// Updates page UI state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct UpdatePageState {
    /// `Request::UpdateStatus` was sent by this view (once per view).
    status_requested: bool,
    copied: bool,
}

impl SettingsView {
    /// Asks the daemon for the update status when none has arrived yet.
    pub(super) fn request_update_status_once(&mut self, cx: &mut Context<Self>) {
        if self.update.status_requested || self.input.update_status.is_some() {
            return;
        }
        self.update.status_requested = true;
        self.emit_action(SettingsAction::UpdateRefresh, cx);
    }
}

pub(super) fn line(label: &str, value: String, theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .gap(theme.spacing.s12)
        .text_size(theme.font_sizes.fs_13)
        .child(
            div()
                .w(gpui::px(96.0))
                .flex_shrink_0()
                .text_color(theme.fg_dim)
                .child(label.to_owned()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(value),
        )
}

pub(super) fn hint(text: String, theme: &Theme) -> gpui::Div {
    div()
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg_dim)
        .child(text)
}

fn release_rows(status: &UpdateStatus, theme: &Theme) -> gpui::Div {
    let now = chrono::Utc::now().timestamp();
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .child(line(
            &t!("settings-update-label-running"),
            running_line(status),
            theme,
        ))
        .child(line(
            &t!("settings-update-label-latest"),
            latest_line(status),
            theme,
        ))
        .child(hint(checked_line(status, now), theme))
        .when_some(phase_line(status), |this, text| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_13)
                    .text_color(theme.fg_strong)
                    .child(text),
            )
        })
}

/// The release card.
pub(super) fn render_update_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let Some(status) = view.input.update_status.as_deref() else {
        return card(theme)
            .child(section_heading(&t!("settings-update-heading"), theme))
            .child(hint(not_loaded(), theme))
            .into_any_element();
    };
    let working = busy(status);
    let install = can_install(status);
    let copied = view.update.copied;
    card(theme)
        .child(section_heading(&t!("settings-update-heading"), theme))
        .child(release_rows(status, theme))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(theme.spacing.s6)
                .child(
                    Button::new("settings-update-check", t!("settings-update-button-check"))
                        .small()
                        .disabled(working)
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.emit_action(SettingsAction::UpdateCheck, cx);
                        })),
                )
                .when(install, |row| {
                    row.child(
                        Button::new(
                            "settings-update-install",
                            t!("settings-update-button-install"),
                        )
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.emit_action(SettingsAction::UpdateInstall, cx);
                        })),
                    )
                }),
        )
        .when_some(manual_hint(status), |this, text| {
            let this = this.child(hint(text, theme));
            let Some(command) = status.source.command() else {
                return this;
            };
            this.child(
                div()
                    .w_full()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(command),
            )
            .child(
                div().flex().flex_row().child(
                    Button::new(
                        "settings-update-copy",
                        if copied {
                            t!("settings-update-button-copied")
                        } else {
                            t!("settings-update-button-copy-command")
                        },
                    )
                    .small()
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
                        this.update.copied = true;
                        cx.notify();
                    })),
                ),
            )
        })
        .into_any_element()
}
