//! Settings › Sandbox top section: a degraded-OS-layer warning, the project
//! file's consent prompt (Approve / Deny), the approval with Revoke, and the
//! resolve warnings. The registry rows below it are the generic ones.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, px};
use pled_harness_i18n::t;

use crate::icons::{alert_triangle_icon, shield_icon};
use crate::theme::Theme;
use crate::widgets::Button;

use super::settings::SettingsView;
use super::settings_logic::SettingsAction;
use super::settings_network::card;
use super::settings_sandbox_logic::{ConsentModel, page_model};
use super::settings_sections::section_heading;

/// Sandbox page UI state kept on [`SettingsView`].
#[derive(Default)]
pub(super) struct SandboxPageState {
    /// `Request::SandboxStatus` was sent by this view (once per view).
    status_requested: bool,
    /// The project file content (sha) whose prompt was denied here.
    denied: Option<String>,
}

impl SettingsView {
    /// Opening Settings can follow a project-file change since attach.
    pub(super) fn request_sandbox_status_once(&mut self, cx: &mut Context<Self>) {
        if self.sandbox.status_requested {
            return;
        }
        self.sandbox.status_requested = true;
        self.emit_action(SettingsAction::SandboxRefresh, cx);
    }
}

fn notice_box(theme: &Theme, icon: impl IntoElement, body: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(theme.spacing.s8)
        .p(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.line_strong)
        .bg(theme.surface_2)
        .child(icon)
        .child(div().flex_1().min_w_0().child(body))
}

fn text(theme: &Theme, line: String) -> gpui::Div {
    div()
        .text_size(theme.font_sizes.fs_12)
        .text_color(theme.fg)
        .child(line)
}

fn consent_card(
    consent: &ConsentModel,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let approve_sha = consent.sha256.clone();
    let deny_sha = consent.sha256.clone();
    let lists = consent.lists.iter().enumerate().map(|(index, list)| {
        div()
            .flex()
            .flex_col()
            .child(section_heading(&list.title, theme))
            .child(
                div()
                    .id(("sandbox-grants", index))
                    .w_full()
                    .min_w_0()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .font_family(theme.fonts.mono.clone())
                            .whitespace_nowrap()
                            .children(list.rows.iter().map(|row| text(theme, row.clone()))),
                    ),
            )
    });
    card(theme)
        .child(section_heading(&t!("settings-sandbox-project"), theme))
        .child(
            div()
                .text_size(theme.font_sizes.fs_13)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(t!("sandbox-pending", file = &consent.file)),
        )
        .child(text(
            theme,
            t!("settings-sandbox-scope", project = &consent.project),
        ))
        .children(lists)
        .child(
            div()
                .flex()
                .flex_row()
                .gap(theme.spacing.s8)
                .child(
                    Button::new("settings-sandbox-approve", t!("settings-sandbox-approve"))
                        .small()
                        .primary()
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.emit_action(
                                SettingsAction::SandboxApprove {
                                    sha256: approve_sha.clone(),
                                },
                                cx,
                            );
                        })),
                )
                .child(
                    Button::new("settings-sandbox-deny", t!("settings-sandbox-deny"))
                        .small()
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.sandbox.denied = Some(deny_sha.clone());
                            cx.notify();
                        })),
                ),
        )
        .into_any_element()
}

/// The section above the registry rows.
pub(super) fn render_sandbox_status(
    view: &SettingsView,
    theme: &Theme,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let Some(status) = view.input.sandbox_status.as_deref() else {
        return card(theme)
            .child(section_heading(&t!("settings-sandbox-session"), theme))
            .child(text(theme, t!("settings-sandbox-waiting")))
            .into_any_element();
    };
    let dismissed = view
        .sandbox
        .denied
        .as_deref()
        .or(view.input.sandbox_dismissed.as_deref());
    let model = page_model(status, dismissed);
    let mut col = div().flex().flex_col().gap(theme.spacing.s12);
    col = col.child(
        card(theme)
            .child(section_heading(&t!("settings-sandbox-session"), theme))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(shield_icon(theme.fg_dim, px(14.0)))
                    .child(text(theme, model.summary.clone())),
            )
            .when_some(model.degraded.clone(), |this, line| {
                this.child(notice_box(
                    theme,
                    alert_triangle_icon(theme.yellow, px(14.0)),
                    text(theme, line),
                ))
            }),
    );
    // Limit notices belong before the decision, not below the Approve button.
    if !model.warnings.is_empty() {
        col = col.child(
            card(theme)
                .child(section_heading(&t!("settings-sandbox-warnings"), theme))
                .children(model.warnings.iter().map(|line| text(theme, line.clone()))),
        );
    }
    if let Some(consent) = &model.consent {
        col = col.child(consent_card(consent, theme, cx));
    }
    if model.approved {
        col = col.child(
            card(theme).child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s12)
                    .child(
                        div()
                            .flex_1()
                            .child(text(theme, t!("settings-sandbox-approved"))),
                    )
                    .child(
                        Button::new("settings-sandbox-revoke", t!("settings-sandbox-revoke"))
                            .small()
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.emit_action(SettingsAction::SandboxRevoke, cx);
                            })),
                    ),
            ),
        );
    }
    col.into_any_element()
}
