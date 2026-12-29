//! Stats, profile summary, and capability chips sections for the model picker detail pane.

use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, div, px};
use pled_harness_i18n::t;

use crate::format::{format_context_window_label, format_tokens_compact};
use crate::icons::{alert_triangle_icon, arrow_right_icon, eye_icon, mic_icon, shield_icon};
use crate::theme::Theme;
use crate::widgets::{Chip, ChipTone};

use super::format::{format_context_window, format_price_detail, profile_summary};
use super::kind_sections::localized_kind_label;
use super::logic::FilteredModelRow;
use super::picker::ModelPicker;
use super::render_row::render_window_bar;
use pled_harness_types::ModelTier;

pub(super) fn render_stats_section(
    row: &FilteredModelRow,
    context_tokens: u32,
    theme: &Theme,
) -> AnyElement {
    let ctx_str = format_context_window(row.model.context_window);
    let max_out_str = format_context_window_label(row.model.max_output);
    let price_str = format_price_detail(&row.model, row.is_local);
    let price_str = price_str
        .strip_suffix(" per M")
        .unwrap_or(&price_str)
        .to_owned();
    // A plan model's price is the API price of the same model, marked `~` by
    // `format_price_detail` (explained in the interface docs, not in the UI).
    let price_label = t!("overlay-models-stats-price");

    let used_label = (context_tokens > 0).then(|| {
        let used = format_tokens_compact(u64::from(context_tokens));
        t!("overlay-models-stats-context-in-use", used = used)
    });

    let overflow_warning = (!row.fits_context).then(|| {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(theme.spacing.s6)
            .text_size(theme.font_sizes.fs_12)
            .text_color(theme.red)
            .child(
                div()
                    .pt(theme.spacing.s2)
                    .child(alert_triangle_icon(theme.red, px(14.0))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t!("overlay-models-stats-context-overflow")),
            )
    });

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s4)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(t!("overlay-models-stats-context-window")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .gap(theme.spacing.s8)
                        .child(
                            div()
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_16)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if row.fits_context {
                                    theme.fg_strong
                                } else {
                                    theme.red
                                })
                                .child(ctx_str),
                        )
                        .when_some(used_label, |this, used| {
                            this.child(
                                div()
                                    .font_family(theme.fonts.mono.clone())
                                    .text_size(theme.font_sizes.fs_12)
                                    .text_color(theme.fg_dim)
                                    .child(used),
                            )
                        }),
                )
                .child(render_window_bar(
                    row.model.context_window,
                    context_tokens,
                    row.fits_context,
                    None,
                    theme,
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(theme.spacing.s12)
                .child(div().flex_shrink_0().child(render_big_stat(
                    t!("overlay-models-stats-max-output"),
                    max_out_str,
                    theme,
                )))
                .when(row.model.pricing.is_some() || row.is_local, |this| {
                    this.child(div().flex_1().min_w_0().child(render_big_stat(
                        price_label,
                        price_str,
                        theme,
                    )))
                }),
        )
        .children(
            plan_quota_text(&row.model)
                .map(|quota| render_big_stat(t!("overlay-models-stats-plan-usage"), quota, theme)),
        )
        .children(overflow_warning)
        .into_any_element()
}

fn render_big_stat(label: String, value: String, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s2)
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(label),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_14)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .truncate()
                .child(value),
        )
        .into_any_element()
}

pub(super) fn render_profile_section(
    tier: Option<ModelTier>,
    estimated: bool,
    theme: &Theme,
    cx: &mut gpui::Context<ModelPicker>,
) -> AnyElement {
    let summary = profile_summary(tier);
    let profile_name = summary.localized_name();
    let profile_summary_text = summary.localized_summary();
    let chip_tone = match tier {
        Some(ModelTier::Frontier) => ChipTone::Accent,
        Some(ModelTier::Standard | ModelTier::Flash | ModelTier::Nano) | None => ChipTone::Neutral,
    };

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s6)
        .p(theme.spacing.s12)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_w_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .child(Chip::new(profile_name.to_lowercase()).tone(chip_tone)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(if estimated {
                            t!(
                                "overlay-models-profile-heading-estimated",
                                name = &profile_name
                            )
                        } else {
                            t!("overlay-models-profile-heading", name = &profile_name)
                        }),
                )
                .child(
                    div()
                        .id("mpx-edit-profile-link")
                        .flex_shrink_0()
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(theme.spacing.s4)
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.accent_text)
                        .hover(|s| s.underline())
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.emit_edit_profiles(cx);
                        }))
                        .child(t!("overlay-models-profile-edit"))
                        .child(arrow_right_icon(theme.accent_text, px(12.0))),
                ),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(if estimated {
                    t!(
                        "overlay-models-profile-summary-estimated",
                        summary = &profile_summary_text
                    )
                } else {
                    profile_summary_text
                }),
        )
        .into_any_element()
}

pub(super) fn render_capabilities_section(row: &FilteredModelRow, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(theme.spacing.s6)
        .child(Chip::new(localized_kind_label(Some(row.model.kind))).tone(ChipTone::Strong))
        .when(row.is_transport, |this| {
            this.child(Chip::new(t!("overlay-models-chip-via-cli")))
        })
        .when(row.model.supports_reasoning, |this| {
            this.child(Chip::new(t!("overlay-models-chip-reasoning")))
        })
        .when(row.model.supports_vision, |this| {
            this.child(
                Chip::new(t!("overlay-models-chip-vision"))
                    .leading(eye_icon(theme.fg_dim, px(12.0))),
            )
        })
        .when(row.model.supports_audio, |this| {
            this.child(
                Chip::new(t!("overlay-models-chip-audio"))
                    .leading(mic_icon(theme.fg_dim, px(12.0))),
            )
        })
        .when(row.model.supports_realtime_stt, |this| {
            this.child(Chip::new(t!("overlay-models-chip-live-stt")).tone(ChipTone::Accent))
        })
        .when(row.is_zdr, |this| {
            this.child(
                Chip::new("zdr")
                    .tone(ChipTone::Cyan)
                    .leading(shield_icon(theme.cyan, px(12.0))),
            )
        })
        .when(row.model.privacy.trains_on_data, |this| {
            this.child(Chip::new(t!("overlay-models-chip-trains-on-data")).tone(ChipTone::Red))
        })
        .when(row.model.privacy.limited_regions, |this| {
            this.child(Chip::new(t!("overlay-models-chip-limited-regions")).tone(ChipTone::Yellow))
        })
        .into_any_element()
}

/// The plans' monthly usage of a model (`Go 100/mo · Go+ 200 · Teams 105`), `None`
/// when the catalog states none.
pub(super) fn plan_quota_text(model: &pled_harness_types::ModelInfo) -> Option<String> {
    let usage = &model.privacy.plan_usage;
    if usage.is_empty() {
        return None;
    }
    let label = |plan: &str| match plan {
        "go" => "Go".to_owned(),
        "go-plus" => "Go+".to_owned(),
        "go-teams" => "Teams".to_owned(),
        other => other.to_owned(),
    };
    let mut parts: Vec<String> = Vec::with_capacity(usage.len());
    // The base plan names the unit once; the others are bare numbers.
    for (plan, amount) in usage {
        if plan == "go" {
            parts.insert(
                0,
                t!(
                    "overlay-models-stats-plan-per-month",
                    plan = label(plan),
                    amount = *amount
                ),
            );
        } else {
            parts.push(format!("{} {amount}", label(plan)));
        }
    }
    Some(parts.join(" · "))
}
