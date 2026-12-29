//! Settings › Shell › "Command line tool": the `pled` command for Terminal, installed from the
//! macOS app bundle. Shown only when running from a bundle; the same install and remove steps as
//! the first-launch card ([`crate::cli_install`]), off the UI thread.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, div};
use pled_harness_i18n::t;

use crate::cli_install::{self, CliStatus, Outcome, USER_PATH_LINE};
use crate::theme::Theme;
use crate::widgets::Button;

use super::settings::SettingsView;
use super::settings_network::card;
use super::settings_sections::section_heading;
use super::settings_update::hint;

/// Command-line page state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct CliPageState {
    /// The status scan was started by this view (once per view).
    pub(super) requested: bool,
    /// The binary in the app bundle; `None` when not running from one (the card is hidden).
    pub(super) bin: Option<PathBuf>,
    pub(super) status: Option<CliStatus>,
    pub(super) busy: bool,
    pub(super) message: Option<String>,
    /// The last system install did not happen: offer the no-password one.
    pub(super) offer_user: bool,
    /// The per-user link was made: show the `PATH` line.
    pub(super) show_path_line: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CliAction {
    Install,
    InstallUser,
    Remove,
}

impl SettingsView {
    /// Looks at the bundle and the links once per view, off the UI thread.
    pub(super) fn request_cli_status_once(&mut self, cx: &mut Context<Self>) {
        if self.cli.requested {
            return;
        }
        self.cli.requested = true;
        let Some(bin) = cli_install::current_bundle_binary() else {
            return;
        };
        self.cli.bin = Some(bin.clone());
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_spawn(async move { cli_install::status(&bin) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.cli.status = Some(status);
                cx.notify();
            });
        })
        .detach();
    }

    fn run_cli(&mut self, action: CliAction, cx: &mut Context<Self>) {
        let (Some(bin), false) = (self.cli.bin.clone(), self.cli.busy) else {
            return;
        };
        let links = match &self.cli.status {
            Some(CliStatus::Installed { links, .. }) => links.clone(),
            Some(CliStatus::Other(_) | CliStatus::Missing) | None => Vec::new(),
        };
        self.cli.busy = true;
        self.cli.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (outcome, status) = cx
                .background_spawn(async move {
                    let outcome = match action {
                        CliAction::Install => cli_install::install_system(&bin),
                        CliAction::InstallUser => cli_install::install_user(&bin),
                        CliAction::Remove => match cli_install::remove(&links) {
                            Ok(()) => Outcome::Done(PathBuf::new()),
                            Err(outcome) => outcome,
                        },
                    };
                    (outcome, cli_install::status(&bin))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let cli = &mut this.cli;
                cli.busy = false;
                cli.status = Some(status);
                cli.offer_user = action == CliAction::Install
                    && matches!(outcome, Outcome::Cancelled | Outcome::Failed(_));
                cli.show_path_line =
                    action == CliAction::InstallUser && matches!(outcome, Outcome::Done(_));
                cli.message = Some(match (action, outcome) {
                    (CliAction::Remove, Outcome::Done(_)) => t!("settings-cli-removed"),
                    (CliAction::InstallUser, Outcome::Done(path)) => {
                        t!("shell-cli-user-done", path = path.display().to_string())
                    }
                    (_, Outcome::Done(_)) => t!("shell-cli-done"),
                    (_, Outcome::Cancelled) => t!("shell-cli-cancelled"),
                    (_, Outcome::Failed(error)) => t!("shell-cli-failed", error = error),
                });
                cx.notify();
            });
        })
        .detach();
    }
}

/// The card, or nothing when this is not the macOS app bundle.
pub(super) fn render_cli_section(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let state = &view.cli;
    state.bin.as_ref()?;
    let status_line = match &state.status {
        None => t!("settings-cli-checking"),
        Some(CliStatus::Installed { at, .. }) => {
            t!(
                "settings-cli-state-installed",
                path = at.display().to_string()
            )
        }
        Some(CliStatus::Other(path)) => {
            t!(
                "settings-cli-state-other",
                path = path.display().to_string()
            )
        }
        Some(CliStatus::Missing) => t!("settings-cli-state-missing"),
    };
    let removable = matches!(
        &state.status,
        Some(CliStatus::Installed { links, .. }) if !links.is_empty()
    );
    let installable = matches!(&state.status, Some(CliStatus::Missing));
    let idle = !state.busy;
    Some(
        card(theme)
            .child(section_heading(&t!("settings-cli-heading"), theme))
            .child(hint(status_line, theme))
            .when_some(state.message.clone(), |this, text| {
                this.child(
                    div()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg_strong)
                        .child(text),
                )
            })
            .when(state.show_path_line, |this| {
                this.child(
                    div()
                        .w_full()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(USER_PATH_LINE),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(theme.spacing.s6)
                    .when(installable, |row| {
                        row.child(
                            Button::new("settings-cli-install", t!("settings-cli-button-install"))
                                .primary()
                                .small()
                                .disabled(!idle)
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.run_cli(CliAction::Install, cx);
                                })),
                        )
                    })
                    .when(installable && state.offer_user, |row| {
                        row.child(
                            Button::new("settings-cli-install-user", t!("shell-cli-install-user"))
                                .small()
                                .disabled(!idle)
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.run_cli(CliAction::InstallUser, cx);
                                })),
                        )
                    })
                    .when(state.show_path_line, |row| {
                        row.child(
                            Button::new("settings-cli-copy-line", t!("shell-cli-copy-line"))
                                .small()
                                .on_click(cx.listener(|_, _, _window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        USER_PATH_LINE.to_owned(),
                                    ));
                                })),
                        )
                    })
                    .when(removable, |row| {
                        row.child(
                            Button::new("settings-cli-remove", t!("settings-cli-button-remove"))
                                .small()
                                .disabled(!idle)
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.run_cli(CliAction::Remove, cx);
                                })),
                        )
                    }),
            )
            .into_any_element(),
    )
}
