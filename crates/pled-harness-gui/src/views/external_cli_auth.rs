//! Classification and shared UI rendering for `external_cli` loop-transport
//! provider rows in Settings › Providers and FirstRun onboarding Step 1.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, ClipboardItem, Context, FontWeight, Window, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{AuthState, ProviderAuthInfo};

use crate::icons::{check_icon, copy_icon, provider_icon};
use crate::theme::Theme;
use crate::widgets::{Button, Chip, ChipTone};

use super::first_run::{FirstRunEvent, FirstRunView};
use super::settings::SettingsView;
use super::settings_logic::SettingsAction;

/// Display model derived from a [`ProviderAuthInfo`] with `auth_kind == "external_cli"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalCliRowPresentation {
    pub via_label: String,
    pub status_text: String,
    pub hint_command: Option<String>,
    pub is_configured: bool,
    pub is_attention: bool,
    /// The provider's brand icon key (`pled_harness_types::brand::icon_key`), as an API provider's row.
    pub icon: Option<&'static str>,
}

/// Returns the detail label (`"via Claude Code CLI"`, `"via agy CLI"`) for an
/// external CLI loop-transport provider, in the UI language.
pub fn external_cli_via_label(provider_id: &str) -> String {
    match provider_id.trim().to_ascii_lowercase().as_str() {
        "claude-sub" | "claude-code" => t!("settings-external-cli-via-claude-code"),
        "antigravity" | "agy" => t!("settings-external-cli-via-agy"),
        _ => t!("settings-external-cli-via-generic"),
    }
}

/// The English form of [`external_cli_via_label`]: the daemon's `detail` may repeat it, and
/// must still be recognised as "no real detail" when the UI language is not English.
fn external_cli_via_label_english(provider_id: &str) -> &'static str {
    match provider_id.trim().to_ascii_lowercase().as_str() {
        "claude-sub" | "claude-code" => "via Claude Code CLI",
        "antigravity" | "agy" => "via agy CLI",
        _ => "via external CLI",
    }
}

/// Default login command fallback when daemon `reason` is empty.
pub fn external_cli_default_login_hint(provider_id: &str) -> String {
    match provider_id.trim().to_ascii_lowercase().as_str() {
        "claude-sub" | "claude-code" => "claude auth login".to_owned(),
        "antigravity" | "agy" => "agy login".to_owned(),
        _ => t!("settings-external-cli-login-hint-generic"),
    }
}

/// Default install hint fallback when daemon `detail` is empty.
pub fn external_cli_default_install_hint(provider_id: &str) -> String {
    match provider_id.trim().to_ascii_lowercase().as_str() {
        "claude-sub" | "claude-code" => t!("settings-external-cli-install-hint-claude"),
        "antigravity" | "agy" => t!("settings-external-cli-install-hint-agy"),
        _ => t!("settings-external-cli-install-hint-generic"),
    }
}

/// Classifies an `external_cli` [`ProviderAuthInfo`] into status text, `"via ... CLI"`
/// detail label, and optional monospace login/install command hint.
pub fn classify_external_cli_row(info: &ProviderAuthInfo) -> ExternalCliRowPresentation {
    let via_label = external_cli_via_label(&info.id);
    let via_english = external_cli_via_label_english(&info.id);
    let detail = info.detail.trim();
    let detail_is_generic = detail.is_empty() || detail == via_label || detail == via_english;
    let icon = pled_harness_types::brand::icon_key(&info.id, None);

    match &info.state {
        AuthState::Configured => {
            let status_text = if detail_is_generic {
                t!("settings-external-cli-status-signed-in")
            } else {
                detail.to_owned()
            };
            ExternalCliRowPresentation {
                via_label,
                status_text,
                hint_command: None,
                is_configured: true,
                is_attention: false,
                icon,
            }
        }
        AuthState::NeedsAttention { reason } => {
            let status_text = if detail_is_generic {
                t!("settings-external-cli-status-not-signed-in")
            } else {
                detail.to_owned()
            };
            let hint = if reason.trim().is_empty() {
                external_cli_default_login_hint(&info.id)
            } else {
                reason.trim().to_owned()
            };
            ExternalCliRowPresentation {
                via_label,
                status_text,
                hint_command: Some(hint),
                is_configured: false,
                is_attention: true,
                icon,
            }
        }
        AuthState::NotConfigured => {
            let (status_text, hint) = if let Some((left, right)) = detail.split_once(" — ") {
                let left = left.trim();
                let right = right.trim();
                (
                    if left.is_empty() {
                        t!("settings-external-cli-status-not-installed")
                    } else {
                        left.to_owned()
                    },
                    if right.is_empty() {
                        external_cli_default_install_hint(&info.id)
                    } else {
                        right.to_owned()
                    },
                )
            } else if detail_is_generic {
                (
                    t!("settings-external-cli-status-not-installed"),
                    external_cli_default_install_hint(&info.id),
                )
            } else {
                (
                    t!("settings-external-cli-status-not-installed"),
                    detail.to_owned(),
                )
            };
            ExternalCliRowPresentation {
                via_label,
                status_text,
                hint_command: Some(hint),
                is_configured: false,
                is_attention: false,
                icon,
            }
        }
    }
}

/// Renders one `external_cli` provider card in Settings › Providers.
pub(super) fn render_settings_external_cli_card(
    ix: usize,
    info: &ProviderAuthInfo,
    copied_id: Option<&str>,
    framed: bool,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let pres = classify_external_cli_row(info);
    let copy_id = info.id.clone();
    let is_copied = copied_id == Some(info.id.as_str());
    let hint_box = pres.hint_command.as_ref().map(|hint| {
        let hint_for_copy = hint.clone();
        render_hint_command_box(
            ("settings-ext-copy", ix),
            hint.clone(),
            is_copied,
            cx.listener(move |this, _, _window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(hint_for_copy.clone()));
                this.copied_cli_provider = Some(copy_id.clone());
                cx.notify();
            }),
            theme,
        )
    });

    render_external_cli_card(
        ("settings-ext-check", ix),
        &info.display_name,
        &pres,
        hint_box,
        framed,
        cx.listener(|this, _, _window, cx| {
            this.copied_cli_provider = None;
            this.emit_action(SettingsAction::CheckProviderAuth, cx);
        }),
        theme,
    )
}

/// Renders the `external_cli` provider rows inside onboarding Step 1.
pub(super) fn render_first_run_external_cli_list(
    providers: &[ProviderAuthInfo],
    copied_id: Option<&str>,
    theme: &Theme,
    cx: &mut Context<FirstRunView>,
) -> Option<AnyElement> {
    if providers.is_empty() {
        return None;
    }
    let rows: Vec<AnyElement> = providers
        .iter()
        .enumerate()
        .map(|(ix, info)| {
            let pres = classify_external_cli_row(info);
            let copy_id = info.id.clone();
            let is_copied = copied_id == Some(info.id.as_str());
            let hint_box = pres.hint_command.as_ref().map(|hint| {
                let hint_for_copy = hint.clone();
                render_hint_command_box(
                    ("fr-ext-copy", ix),
                    hint.clone(),
                    is_copied,
                    cx.listener(move |this, _, _window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(hint_for_copy.clone()));
                        this.copied_cli_provider = Some(copy_id.clone());
                        cx.notify();
                    }),
                    theme,
                )
            });

            render_external_cli_card(
                ("fr-ext-check", ix),
                &info.display_name,
                &pres,
                hint_box,
                true,
                cx.listener(|this, _, _window, cx| {
                    this.copied_cli_provider = None;
                    cx.emit(FirstRunEvent::CheckProviderAuth);
                    cx.notify();
                }),
                theme,
            )
        })
        .collect();

    Some(
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s4)
            .children(rows)
            .into_any_element(),
    )
}

fn render_external_cli_card(
    check_btn_id: (&'static str, usize),
    display_name: &str,
    pres: &ExternalCliRowPresentation,
    hint_box: Option<AnyElement>,
    framed: bool,
    on_check: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    theme: &Theme,
) -> AnyElement {
    let dot_color = if pres.is_configured {
        theme.green
    } else if pres.is_attention {
        theme.yellow
    } else {
        theme.fg_faint
    };

    let check_btn = Button::new(check_btn_id, t!("settings-external-cli-button-check-again"))
        .ghost()
        .small()
        .on_click(on_check);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .min_h(px(52.0))
        .py(theme.spacing.s8)
        .when(framed, |card| {
            card.px(theme.spacing.s12)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .rounded(theme.radii.md)
                .bg(theme.surface)
        })
        .when(!framed, |card| {
            card.pl(px(34.0))
                .pr(theme.spacing.s12)
                .border_t(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.bg_side)
        })
        .child(
            div()
                .min_h(px(36.0))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s12)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .flex_1()
                        .min_w(px(200.0))
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .bg(dot_color)
                                .flex_shrink_0(),
                        )
                        .when(framed, |r| {
                            r.child(provider_icon(pres.icon, theme.fg_dim, px(15.0)))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(theme.font_sizes.fs_13)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.fg_strong)
                                        .truncate()
                                        .child(display_name.to_owned()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(theme.spacing.s6)
                                        .min_w_0()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_shrink_1()
                                                .text_size(theme.font_sizes.fs_12)
                                                .text_color(if pres.is_attention {
                                                    theme.yellow
                                                } else {
                                                    theme.fg_dim
                                                })
                                                .child(pres.status_text.clone()),
                                        )
                                        .child(
                                            Chip::new(pres.via_label.clone())
                                                .tone(ChipTone::Neutral),
                                        ),
                                ),
                        ),
                )
                .child(div().flex_shrink_0().child(check_btn)),
        )
        .children(hint_box)
        .into_any_element()
}

fn render_hint_command_box(
    copy_btn_id: (&'static str, usize),
    hint: String,
    is_copied: bool,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    theme: &Theme,
) -> AnyElement {
    let icon = if is_copied {
        check_icon(theme.green, px(12.0)).into_any_element()
    } else {
        copy_icon(theme.fg_dim, px(12.0)).into_any_element()
    };
    let label = if is_copied {
        t!("settings-external-cli-button-copied")
    } else {
        t!("settings-external-cli-button-copy")
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s8)
        .px(theme.spacing.s8)
        .py(theme.spacing.s4)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface_2)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg)
                .child(hint),
        )
        .child(
            Button::new(copy_btn_id, label)
                .ghost()
                .small()
                .leading_icon(icon)
                .on_click(on_copy),
        )
        .into_any_element()
}
