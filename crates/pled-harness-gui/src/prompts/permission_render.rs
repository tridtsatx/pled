//! Stateless render helpers for [`PermissionCard`](super::permission::PermissionCard).

use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{ExplainLevel, PermissionDecision, PermissionRequest};

use crate::icons::{alert_triangle_icon, check_icon, pencil_icon, shield_icon, x_icon};
use crate::theme::Theme;
use crate::widgets::{ButtonVariant, Chip, ChipTone, Diff};

use super::logic::{ExplainState, PermissionBody, PermissionOptionSpec, RiskTone};

pub(super) fn header_icon(tone: RiskTone, edit: bool, theme: &Theme) -> AnyElement {
    match (tone, edit) {
        (RiskTone::Dangerous, _) => alert_triangle_icon(theme.red, px(16.0)).into_any_element(),
        (_, true) => pencil_icon(theme.yellow, px(16.0)).into_any_element(),
        (RiskTone::Safe, false) => shield_icon(theme.green, px(16.0)).into_any_element(),
        (RiskTone::Caution, false) => shield_icon(theme.yellow, px(16.0)).into_any_element(),
    }
}

pub(super) fn render_permission_body(
    request: &PermissionRequest,
    body: PermissionBody,
    theme: &Theme,
) -> AnyElement {
    match body {
        PermissionBody::Edit { path, patch } => div()
            .pt(theme.spacing.s12)
            .px(theme.spacing.s12)
            .child(
                Diff::from_unified(format!("perm-diff-{}", request.id), patch)
                    .file_path(path)
                    .max_height(px(200.0)),
            )
            .into_any_element(),
        PermissionBody::Command {
            command,
            risk_summary,
        } => div()
            .flex()
            .flex_col()
            .gap(theme.spacing.s8)
            .pt(theme.spacing.s12)
            .px(theme.spacing.s12)
            .child(
                div()
                    .w_full()
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .rounded(theme.radii.sm)
                    .border(theme.borders.thin)
                    .border_color(theme.line)
                    .bg(theme.bg_side)
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_13)
                    .line_height(px(19.0))
                    .child(
                        div()
                            .id(gpui::SharedString::from(format!(
                                "perm-cmd-scroll-{}",
                                request.id.as_str()
                            )))
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(theme.spacing.s6)
                            .overflow_x_scroll()
                            .child(div().flex_shrink_0().text_color(theme.fg_faint).child("$"))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(theme.fg_strong)
                                    .child(command),
                            ),
                    ),
            )
            .when_some(risk_summary, |this, summary| {
                this.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_13)
                        .text_color(theme.fg)
                        .child(summary),
                )
            })
            .into_any_element(),
    }
}

pub(super) fn render_explain_box(explain: &ExplainState, theme: &Theme) -> Option<AnyElement> {
    match explain {
        ExplainState::Idle => None,
        ExplainState::Requested => Some(
            div()
                .mx(theme.spacing.s12)
                .mt(theme.spacing.s8)
                .px(theme.spacing.s12)
                .py(theme.spacing.s8)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.bg_side)
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(t!("overlay-permission-explain-requested"))
                .into_any_element(),
        ),
        ExplainState::Done { text, level } => {
            let level_chip = level.map(|lvl| {
                let (label, chip_tone) = explain_level_badge(lvl);
                Chip::new(label).tone(chip_tone)
            });
            Some(
                div()
                    .mx(theme.spacing.s12)
                    .mt(theme.spacing.s8)
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s8)
                    .rounded(theme.radii.sm)
                    .border(theme.borders.thin)
                    .border_color(theme.line)
                    .bg(theme.bg_side)
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s6)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(theme.spacing.s6)
                            .child(
                                div()
                                    .text_size(theme.font_sizes.fs_11)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.fg_dim)
                                    .child(t!("overlay-permission-explain-heading")),
                            )
                            .children(level_chip),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_12)
                            .line_height(px(18.0))
                            .text_color(theme.fg)
                            .child(text.clone()),
                    )
                    .into_any_element(),
            )
        }
    }
}

pub(super) fn button_variant_for_option(
    tone: RiskTone,
    opt: &PermissionOptionSpec,
) -> ButtonVariant {
    if tone == RiskTone::Dangerous {
        return match opt.decision {
            PermissionDecision::Deny => ButtonVariant::Secondary,
            PermissionDecision::AllowOnce
            | PermissionDecision::AllowSession
            | PermissionDecision::AllowProject => ButtonVariant::Danger,
        };
    }
    if opt.is_default {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Secondary
    }
}

pub(super) fn render_resolved_permission(
    request: &PermissionRequest,
    decision: PermissionDecision,
    reason: Option<&str>,
    theme: &Theme,
) -> AnyElement {
    let (icon, label) = match decision {
        PermissionDecision::AllowOnce => (
            check_icon(theme.green, px(14.0)).into_any_element(),
            t!("overlay-permission-resolved-allow-once"),
        ),
        PermissionDecision::AllowSession => (
            check_icon(theme.green, px(14.0)).into_any_element(),
            t!("overlay-permission-resolved-allow-session"),
        ),
        PermissionDecision::AllowProject => (
            check_icon(theme.green, px(14.0)).into_any_element(),
            t!("overlay-permission-resolved-allow-project"),
        ),
        PermissionDecision::Deny => (
            x_icon(theme.red, px(14.0)).into_any_element(),
            t!("overlay-permission-resolved-deny"),
        ),
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s8)
        .min_h(theme.layout.row_h)
        .px(theme.spacing.s12)
        .py(theme.spacing.s4)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .text_size(theme.font_sizes.fs_13)
        .child(icon)
        .child(div().text_color(theme.fg).child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_strong)
                .child(request.title.clone()),
        )
        .when_some(reason, |this, note| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("overlay-permission-resolved-note", note = note)),
            )
        })
        .into_any_element()
}

fn explain_level_badge(level: ExplainLevel) -> (String, ChipTone) {
    match level {
        ExplainLevel::None => (
            t!("overlay-permission-explain-level-none"),
            ChipTone::Neutral,
        ),
        ExplainLevel::Low => (t!("overlay-permission-explain-level-low"), ChipTone::Green),
        ExplainLevel::Medium => (
            t!("overlay-permission-explain-level-medium"),
            ChipTone::Yellow,
        ),
        ExplainLevel::High => (t!("overlay-permission-explain-level-high"), ChipTone::Red),
        ExplainLevel::Catastrophic => (
            t!("overlay-permission-explain-level-catastrophic"),
            ChipTone::Red,
        ),
    }
}
