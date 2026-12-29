//! Settings › Providers › "Share setup…": export the API keys of signed-in API-key
//! providers (and optionally the default model/effort) as a `pled-setup.toml` for
//! someone else — saved to a file or copied, optionally passphrase-encrypted. The
//! receiver runs `pled setup <file|https-url>`. Format and encryption live in
//! `pled-harness-setup`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Entity, FontWeight, Window, div, px};
use pled_harness_i18n::t;
use pled_harness_setup::{CreateOptions, Defaults, MIN_PASSPHRASE_CHARS, UiPrefs};
use pled_harness_types::{AuthState, ProviderAuthInfo};

use crate::prompts::InlineInput;
use crate::theme::Theme;
use crate::widgets::{Button, ErrorText, Switch};

use super::settings::SettingsView;
use super::settings_dynamic::{DynamicRowTarget, SettingsFocusTarget, decorate_focus_target_flush};

#[cfg(test)]
#[path = "settings_share_setup_tests.rs"]
mod settings_share_setup_tests;

/// The dialog's state; closed by default.
#[derive(Default)]
pub(super) struct ShareSetupState {
    pub(super) open: bool,
    selected: BTreeSet<String>,
    /// Current default route/effort, read when the dialog opened (`None`: no route set).
    defaults: Option<Defaults>,
    include_defaults: bool,
    include_beginner_mode: bool,
    passphrase: Option<Entity<InlineInput>>,
    /// Mirrors "passphrase field non-empty" so typing re-renders only on a flip.
    has_passphrase: bool,
    busy: bool,
    status: Option<Result<String, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShareTarget {
    File,
    Clipboard,
}

/// `(id, display name)` of the providers whose key can be shared: API-key catalog
/// providers with a stored, working account.
pub(super) fn shareable_rows(providers: &[ProviderAuthInfo]) -> Vec<(String, String)> {
    providers
        .iter()
        .filter(|p| {
            p.state == AuthState::Configured
                && p.active.is_some()
                && pled_harness_setup::shareable_provider(&p.id).is_some_and(|d| d.id == p.id)
        })
        .map(|p| (p.id.clone(), p.display_name.clone()))
        .collect()
}

/// The export to run, or the message explaining why it cannot start.
pub(super) fn share_request(
    selected: &[String],
    defaults: Option<&Defaults>,
    include_beginner_mode: bool,
    passphrase: &str,
) -> Result<(CreateOptions, Option<String>), String> {
    if selected.is_empty() && defaults.is_none() && !include_beginner_mode {
        return Err(t!("settings-share-err-no-provider"));
    }
    if !passphrase.is_empty() && passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(t!(
            "settings-share-err-passphrase-short",
            min = MIN_PASSPHRASE_CHARS
        ));
    }
    let options = CreateOptions {
        providers: selected.to_vec(),
        defaults: defaults.cloned(),
        ui: include_beginner_mode.then_some(UiPrefs {
            theme: None,
            show_thinking: None,
            beginner_mode: Some(true),
        }),
        ..CreateOptions::default()
    };
    Ok((
        options,
        (!passphrase.is_empty()).then(|| passphrase.to_owned()),
    ))
}

impl SettingsView {
    pub(super) fn open_share_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_share_setup(window, cx);
        let defaults = pled_harness_setup::current_defaults(&self.input.paths, &self.config);
        let defaults = defaults.model.is_some().then_some(defaults);
        let weak_change = cx.weak_entity();
        let weak_cancel = weak_change.clone();
        let passphrase = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("settings-share-passphrase-placeholder"),
                cx,
            )
            .masked(true)
            .on_change(move |text, _window, cx| {
                let filled = !text.is_empty();
                if let Some(view) = weak_change.upgrade() {
                    view.update(cx, |this, cx| {
                        if this.share_setup.has_passphrase != filled {
                            this.share_setup.has_passphrase = filled;
                            cx.notify();
                        }
                    });
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(view) = weak_cancel.upgrade() {
                    view.update(cx, |this, cx| {
                        this.close_share_setup(window, cx);
                        this.restore_focus(window, cx);
                    });
                }
            })
        });
        self.share_setup = ShareSetupState {
            open: true,
            selected: shareable_rows(&self.input.providers)
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
            include_defaults: defaults.is_some(),
            include_beginner_mode: self.config.ui.beginner_mode,
            defaults,
            passphrase: Some(passphrase),
            ..ShareSetupState::default()
        };
        self.pending_scroll_target =
            Some(SettingsFocusTarget::Dynamic(DynamicRowTarget::ShareSetup));
        cx.notify();
    }

    /// Closes the dialog and wipes the passphrase field.
    pub(super) fn close_share_setup(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(input) = self.share_setup.passphrase.take() {
            input.update(cx, |input, cx| input.clear(window, cx));
        }
        self.share_setup = ShareSetupState::default();
        cx.notify();
    }

    fn toggle_share_provider(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let selected = &mut self.share_setup.selected;
        if on {
            selected.insert(id.to_owned());
        } else {
            selected.remove(id);
        }
        self.share_setup.status = None;
        cx.notify();
    }

    fn export_share_setup(&mut self, target: ShareTarget, cx: &mut Context<Self>) {
        let state = &self.share_setup;
        if state.busy {
            return;
        }
        let selected: Vec<String> = state.selected.iter().cloned().collect();
        let defaults = state.defaults.as_ref().filter(|_| state.include_defaults);
        let typed = state
            .passphrase
            .as_ref()
            .map(|input| input.read(cx).text().to_owned())
            .unwrap_or_default();
        let (options, passphrase) =
            match share_request(&selected, defaults, state.include_beginner_mode, &typed) {
                Ok(request) => request,
                Err(message) => {
                    self.share_setup.status = Some(Err(message));
                    cx.notify();
                    return;
                }
            };
        self.share_setup.busy = true;
        self.share_setup.status = None;
        cx.notify();

        let paths = self.input.paths.clone();
        let destination = match target {
            ShareTarget::File => {
                let dir = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
                Some(cx.prompt_for_new_path(&dir, Some(pled_harness_setup::DEFAULT_FILE_NAME)))
            }
            ShareTarget::Clipboard => None,
        };
        cx.spawn(async move |this, cx| {
            let path = match destination {
                None => None,
                Some(picked) => match picked.await {
                    Ok(Ok(Some(path))) => Some(path),
                    // Dialog dismissed: nothing to report.
                    Ok(Ok(None)) | Err(_) => {
                        let _ = this.update(cx, |this, cx| {
                            this.share_setup.busy = false;
                            cx.notify();
                        });
                        return;
                    }
                    Ok(Err(err)) => {
                        let _ = this.update(cx, |this, cx| {
                            this.share_setup.busy = false;
                            this.share_setup.status = Some(Err(t!(
                                "settings-share-err-save-dialog",
                                err = err.to_string()
                            )));
                            cx.notify();
                        });
                        return;
                    }
                },
            };
            let encrypted = passphrase.is_some();
            let write_to = path.clone();
            // Reads auth.json and runs scrypt: off the UI thread.
            let built = cx
                .background_spawn(async move {
                    let text =
                        pled_harness_setup::create_text(&paths, &options, passphrase.as_deref())?;
                    if let Some(path) = &write_to {
                        pled_harness_setup::write_private(path, &text, true)?;
                    }
                    Ok::<_, pled_harness_setup::SetupError>(text)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let status = match (built, &path) {
                    (Ok(_), Some(path)) => {
                        let path = path.display().to_string();
                        Ok(if encrypted {
                            t!("settings-share-status-saved-encrypted", path = path)
                        } else {
                            t!("settings-share-status-saved-plain", path = path)
                        })
                    }
                    (Ok(text), None) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        Ok(if encrypted {
                            t!("settings-share-status-copied-encrypted")
                        } else {
                            t!("settings-share-status-copied-plain")
                        })
                    }
                    (Err(err), _) => Err(err.to_string()),
                };
                this.share_setup.busy = false;
                this.share_setup.status = Some(status);
                cx.notify();
            });
        })
        .detach();
    }
}

pub(super) fn render_share_setup_dialog(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> Option<AnyElement> {
    let state = &view.share_setup;
    if !state.open {
        return None;
    }
    let passphrase = state.passphrase.clone()?;
    let rows = shareable_rows(&view.input.providers);
    let nothing_chosen =
        state.selected.is_empty() && !state.include_defaults && !state.include_beginner_mode;
    let busy = state.busy;

    let provider_switches: Vec<AnyElement> = rows
        .into_iter()
        .enumerate()
        .map(|(ix, (id, name))| {
            let weak = cx.weak_entity();
            Switch::new(("share-setup-provider", ix), state.selected.contains(&id))
                .label(name)
                .disabled(busy)
                .on_change(move |on, _window, cx| {
                    if let Some(view) = weak.upgrade() {
                        view.update(cx, |this, cx| this.toggle_share_provider(&id, on, cx));
                    }
                })
                .into_any_element()
        })
        .collect();
    let no_providers = provider_switches.is_empty();

    let defaults_switch = state.defaults.as_ref().map(|defaults| {
        let model = defaults.model.as_deref().unwrap_or_default();
        let label = match defaults.effort {
            Some(effort) => t!(
                "settings-share-include-defaults-effort",
                model = model,
                effort = effort.to_string()
            ),
            None => t!("settings-share-include-defaults", model = model),
        };
        let weak = cx.weak_entity();
        Switch::new("share-setup-defaults", state.include_defaults)
            .label(label)
            .disabled(busy)
            .on_change(move |on, _window, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| {
                        this.share_setup.include_defaults = on;
                        this.share_setup.status = None;
                        cx.notify();
                    });
                }
            })
    });

    let beginner_switch = {
        let weak = cx.weak_entity();
        Switch::new("share-setup-beginner", state.include_beginner_mode)
            .label(t!("settings-share-include-beginner"))
            .disabled(busy)
            .on_change(move |on, _window, cx| {
                if let Some(view) = weak.upgrade() {
                    view.update(cx, |this, cx| {
                        this.share_setup.include_beginner_mode = on;
                        this.share_setup.status = None;
                        cx.notify();
                    });
                }
            })
    };

    let (hint, hint_color) = if state.has_passphrase {
        (t!("settings-share-hint-encrypted"), theme.fg_dim)
    } else {
        (t!("settings-share-hint-plain"), theme.yellow)
    };
    let small_text = |text: String, color: gpui::Hsla| {
        div()
            .text_size(theme.font_sizes.fs_11)
            .text_color(color)
            .child(text)
    };

    let card = div()
        .w_full()
        .mt(theme.spacing.s6)
        .p(theme.spacing.s12)
        .border(theme.borders.thin)
        .border_color(theme.line_strong)
        .rounded(theme.radii.md)
        .bg(theme.surface)
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(t!("settings-share-title")),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(super::settings_row::render_inline_code_text(
                    &t!("settings-share-intro"),
                    theme,
                )),
        )
        .when(no_providers, |this| {
            this.child(small_text(t!("settings-share-no-providers"), theme.fg_dim))
        })
        .children(provider_switches)
        .children(defaults_switch)
        .child(beginner_switch)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(small_text(
                    t!("settings-share-passphrase-label"),
                    theme.fg_dim,
                ))
                .child(passphrase),
        )
        .child(small_text(hint, hint_color))
        .when_some(state.status.clone(), |this, status| match status {
            Ok(message) => this.child(small_text(message, theme.fg_dim)),
            Err(message) => this.child(
                ErrorText::new("settings-share-setup-err", &message)
                    .color(theme.red)
                    .text_size(theme.font_sizes.fs_11),
            ),
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s6)
                .pt(theme.spacing.s4)
                .child(
                    Button::new(
                        "settings-share-setup-save",
                        if busy {
                            t!("settings-share-button-working")
                        } else {
                            t!("settings-share-button-save")
                        },
                    )
                    .primary()
                    .small()
                    .disabled(busy || nothing_chosen)
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.export_share_setup(ShareTarget::File, cx);
                    })),
                )
                .child(
                    Button::new(
                        "settings-share-setup-copy",
                        t!("settings-share-button-copy"),
                    )
                    .small()
                    .disabled(busy || nothing_chosen)
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.export_share_setup(ShareTarget::Clipboard, cx);
                    })),
                )
                .child(
                    Button::new(
                        "settings-share-setup-cancel",
                        t!("settings-share-button-close"),
                    )
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_share_setup(window, cx);
                        this.restore_focus(window, cx);
                    })),
                ),
        )
        .into_any_element();

    Some(decorate_focus_target_flush(
        card,
        SettingsFocusTarget::Dynamic(DynamicRowTarget::ShareSetup),
        view,
        theme,
        cx,
    ))
}
