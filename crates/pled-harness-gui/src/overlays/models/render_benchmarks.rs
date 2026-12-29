//! Artificial Analysis benchmarks card rendered inside the model picker detail pane.

use gpui::prelude::*;
use gpui::{AnyElement, FontWeight, div, px};
use pled_harness_i18n::t;

use crate::theme::Theme;

use super::format::{format_blended_price, format_source_attribution, format_tps, format_ttft};
use super::render_row::render_index_bar;
use super::types::ModelBenchmarks;

/// Renders the Artificial Analysis benchmarks card when `bm` is present.
pub(super) fn render_benchmarks_card(bm: &ModelBenchmarks, theme: &Theme) -> AnyElement {
    let source = format_source_attribution(bm.source_date.as_deref());
    let ranks = bm.ranks.unwrap_or_default();

    let rows: [(String, Option<f32>, Option<u32>, bool); 3] = [
        (
            t!("overlay-models-bench-coding"),
            bm.coding_index,
            ranks.coding,
            true,
        ),
        (
            t!("overlay-models-bench-intelligence"),
            bm.intelligence_index,
            ranks.intelligence,
            false,
        ),
        (
            t!("overlay-models-bench-agentic"),
            bm.agentic_index,
            ranks.agentic,
            false,
        ),
    ];

    let has_stats = bm.output_tps.is_some() || bm.ttft_s.is_some() || bm.blended_price.is_some();
    let stats_row = has_stats.then(|| {
        let speed_text = bm
            .output_tps
            .map(format_tps)
            .unwrap_or_else(|| "—".to_string());
        let ttft_text = bm
            .ttft_s
            .map(format_ttft)
            .unwrap_or_else(|| "—".to_string());
        let blended_text = bm
            .blended_price
            .map(format_blended_price)
            .unwrap_or_else(|| "—".to_string());

        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(theme.spacing.s8)
            .mt(theme.spacing.s4)
            .pt(theme.spacing.s8)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .child(div().flex_1().min_w_0().child(render_mini_stat(
                t!("overlay-models-bench-output-speed"),
                speed_text,
                theme,
            )))
            .child(div().flex_1().min_w_0().child(render_mini_stat(
                t!("overlay-models-bench-first-token"),
                ttft_text,
                theme,
            )))
            .child(div().flex_1().min_w_0().child(render_mini_stat(
                t!("overlay-models-bench-blended-price"),
                blended_text,
                theme,
            )))
    });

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
                .items_baseline()
                .justify_between()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_12)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_dim)
                        .child(t!("overlay-models-bench-title")),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .truncate()
                        .child(source),
                ),
        )
        .children(rows.into_iter().filter_map(|(label, score, rank, strong)| {
            let val = score.filter(|v| v.is_finite())?;
            let rounded = val.round();
            let rank_text = rank.map(|r| format!("#{r}")).unwrap_or_default();
            Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .text_size(theme.font_sizes.fs_12)
                    .child(
                        div()
                            .w(px(116.0))
                            .flex_shrink_0()
                            .truncate()
                            .text_color(if strong {
                                theme.fg_strong
                            } else {
                                theme.fg_dim
                            })
                            .font_weight(if strong {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .child(label),
                    )
                    .child(div().flex_1().min_w_0().child(render_index_bar(
                        val,
                        strong,
                        px(6.0),
                        theme,
                    )))
                    .child(
                        div()
                            .w(px(28.0))
                            .flex_shrink_0()
                            .text_right()
                            .font_family(theme.fonts.mono.clone())
                            .font_weight(if strong {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(theme.fg_strong)
                            .child(format!("{rounded:.0}")),
                    )
                    .child(
                        div()
                            .w(px(28.0))
                            .flex_shrink_0()
                            .text_right()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(rank_text),
                    ),
            )
        }))
        .children(stats_row)
        .into_any_element()
}

fn render_mini_stat(label: String, value: String, theme: &Theme) -> AnyElement {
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
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg)
                .truncate()
                .child(value),
        )
        .into_any_element()
}
