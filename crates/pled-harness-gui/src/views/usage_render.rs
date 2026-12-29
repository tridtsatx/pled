//! Render helpers for [`super::UsageView`]: header bar, KPI summary cards, live provider
//! quotas/balances/reset credits, daily trend chart, and aligned breakdown tables.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px, relative};
use pled_harness_app::commands::reset_usage::nearest_expiry_text;
use pled_harness_i18n::t;
use pled_harness_types::{
    DailyUsagePoint, ModelUsageRow, ProjectUsageRow, ProviderBalanceInfo, ProviderUsageRow,
    RateWindowInfo, ResetCredits, UsageOverview, UsagePeriod, UsageRollup,
};

use crate::format::format_tokens_compact;
use crate::icons::{alert_triangle_icon, arrow_left_icon, provider_icon, refresh_icon};
use crate::rate_limits::{
    bar_color_for_pct, format_rate_window_id, format_reset_time, rate_utilization_fraction,
};
use crate::theme::Theme;
use crate::widgets::tooltip::{Tooltip, text_tooltip};
use crate::widgets::{
    Button, Chip, ChipTone, IconButton, SegmentedControl, SegmentedOption, path_label,
};

use super::usage::{
    USAGE_PERIODS, UsageView, UsageViewEvent, balance_used_fraction, cache_hit_percent,
    daily_bar_fractions, format_balance_summary, format_cost_usd, format_cost_usd_compact,
    format_generated_at, format_reset_countdown, format_usd_value, has_live_provider_info,
    period_label, quota_pct_pair, recent_daily_points, sorted_models, sorted_projects,
    sorted_providers, total_tokens,
};

pub(super) fn render_header(
    view: &UsageView,
    now_unix: i64,
    theme: &Theme,
    cx: &mut Context<UsageView>,
) -> AnyElement {
    let id = cx.entity_id();
    let options: Vec<SegmentedOption<UsagePeriod>> = USAGE_PERIODS
        .into_iter()
        .map(|p| SegmentedOption::new(p, period_label(p)))
        .collect();
    let busy = view.loading || view.refreshing_quotas;
    let status = if busy {
        t!("usage-status-loading")
    } else if let Some(ov) = &view.overview {
        format_generated_at(ov.generated_at_ms, now_unix)
    } else {
        String::new()
    };
    let icon_color = if busy { theme.fg_faint } else { theme.fg_dim };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s12)
        .min_h(px(44.0))
        .pl(theme.spacing.s8)
        .pr(theme.spacing.s12)
        .py(theme.spacing.s6)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .child(
            IconButton::new(("usage-back", id), arrow_left_icon(theme.fg_dim, px(16.0)))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(UsageViewEvent::Close))),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(theme.font_sizes.fs_14)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(t!("usage-title")),
        )
        .when(!status.is_empty(), |d| {
            d.child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(status),
            )
        })
        .child(div().flex_1().min_w(theme.spacing.s8))
        .child(
            SegmentedControl::new(("usage-period", id), options, view.period)
                .on_change(cx.listener(|this, next, _, cx| this.select_period(*next, cx))),
        )
        .child(
            Button::new(("usage-refresh", id), t!("settings-disk-button-refresh"))
                .small()
                .disabled(busy)
                .leading_icon(refresh_icon(icon_color, px(13.0)))
                .on_click(cx.listener(|this, _, _, cx| this.request_refresh(cx))),
        )
        .into_any_element()
}

pub(super) fn render_error_banner(error: &str, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(theme.spacing.s8)
        .px(theme.spacing.s12)
        .py(theme.spacing.s8)
        .rounded(theme.radii.sm)
        .border(theme.borders.thin)
        .border_color(theme.red.opacity(0.4))
        .bg(theme.red_soft)
        .child(alert_triangle_icon(theme.red, px(14.0)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.red)
                .child(error.to_owned()),
        )
        .into_any_element()
}

pub(super) fn render_empty_state(loading: bool, theme: &Theme) -> AnyElement {
    let (title, hint) = if loading {
        (t!("usage-status-loading"), t!("usage-empty-loading-hint"))
    } else {
        (t!("usage-empty-title"), t!("usage-empty-hint"))
    };
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme.spacing.s6)
        .px(theme.spacing.s16)
        .py(theme.spacing.s20)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .child(
            div()
                .text_size(theme.font_sizes.fs_13)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .child(title),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_12)
                .text_color(theme.fg_dim)
                .child(hint),
        )
        .into_any_element()
}

pub(super) fn render_summary_cards(totals: &UsageRollup, theme: &Theme) -> AnyElement {
    let cost_val = format_cost_usd(totals.cost_usd, totals.unpriced_requests);
    let cost_note = if totals.unpriced_requests > 0 {
        t!("usage-unpriced-count", count = totals.unpriced_requests)
    } else {
        t!("usage-summary-cost-note")
    };
    let tok_note = t!(
        "usage-summary-tokens-detail",
        input = format_tokens_compact(totals.input_tokens),
        output = format_tokens_compact(totals.output_tokens),
        reasoning = format_tokens_compact(totals.reasoning_tokens)
    );
    let cache_val = cache_hit_percent(totals).map_or_else(|| "—".to_owned(), |p| format!("{p}%"));
    let cache_note = t!(
        "usage-summary-cache-detail",
        read = format_tokens_compact(totals.cache_read_tokens),
        write = format_tokens_compact(totals.cache_write_tokens)
    );
    let req_note = if totals.unpriced_requests > 0 {
        t!("usage-unpriced-count", count = totals.unpriced_requests)
    } else {
        t!("usage-summary-requests-note")
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(theme.spacing.s8)
        .child(kpi_card(
            t!("usage-summary-cost"),
            cost_val,
            cost_note,
            totals.unpriced_requests > 0,
            theme,
        ))
        .child(kpi_card(
            t!("usage-summary-tokens"),
            format_tokens_compact(total_tokens(totals)),
            tok_note,
            false,
            theme,
        ))
        .child(kpi_card(
            t!("usage-summary-cache"),
            cache_val,
            cache_note,
            false,
            theme,
        ))
        .child(kpi_card(
            t!("usage-summary-requests"),
            totals.requests.to_string(),
            req_note,
            false,
            theme,
        ))
        .into_any_element()
}

fn kpi_card(label: String, value: String, detail: String, warn: bool, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(164.0))
        .gap(theme.spacing.s4)
        .px(theme.spacing.s12)
        .py(theme.spacing.s12)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_dim)
                .child(label),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_20)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_strong)
                .truncate()
                .child(value),
        )
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .text_color(if warn { theme.yellow } else { theme.fg_faint })
                .truncate()
                .child(detail),
        )
        .into_any_element()
}

pub(super) fn render_providers_section(
    view: &UsageView,
    overview: &UsageOverview,
    now_unix: i64,
    theme: &Theme,
    cx: &mut Context<UsageView>,
) -> AnyElement {
    let live: Vec<&ProviderUsageRow> = sorted_providers(&overview.providers)
        .into_iter()
        .filter(|r| has_live_provider_info(r))
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .child(section_title(t!("usage-section-quotas"), live.len(), theme))
        .when(live.is_empty(), |d| {
            d.child(
                div()
                    .px(theme.spacing.s12)
                    .py(theme.spacing.s12)
                    .rounded(theme.radii.md)
                    .border(theme.borders.thin)
                    .border_color(theme.line)
                    .bg(theme.surface)
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_dim)
                    .child(t!("usage-quotas-empty")),
            )
        })
        .when(!live.is_empty(), |d| {
            d.child(
                div().flex().flex_col().gap(theme.spacing.s8).children(
                    live.into_iter()
                        .enumerate()
                        .map(|(ix, row)| render_provider_card(ix, row, view, now_unix, theme, cx)),
                ),
            )
        })
        .into_any_element()
}

fn render_provider_card(
    ix: usize,
    row: &ProviderUsageRow,
    view: &UsageView,
    now_unix: i64,
    theme: &Theme,
    cx: &mut Context<UsageView>,
) -> AnyElement {
    let icon_key = pled_harness_types::brand::icon_key(&row.provider, None);
    let armed = view.armed_redeem_provider.as_deref() == Some(row.provider.as_str());
    let redeeming = view.redeeming_provider.as_deref() == Some(row.provider.as_str());
    let dot = if row.signed_in {
        theme.green
    } else {
        theme.line_strong
    };

    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s12)
        .px(theme.spacing.s12)
        .py(theme.spacing.s12)
        .rounded(theme.radii.md)
        .border(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.s8)
                .child(provider_icon(icon_key, theme.fg_strong, px(15.0)))
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_13)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_strong)
                        .child(row.display_name.clone()),
                )
                .when(!row.auth_kind.is_empty(), |h| {
                    h.child(Chip::new(row.auth_kind.clone()).mono(true))
                })
                .child(div().size(px(6.0)).rounded_full().bg(dot))
                .child(div().flex_1().min_w(theme.spacing.s4))
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_12)
                        .text_color(theme.fg_dim)
                        .child(format_cost_usd(
                            row.local.cost_usd,
                            row.local.unpriced_requests,
                        )),
                ),
        )
        .when(!row.rate_windows.is_empty(), |card| {
            card.child(
                div().flex().flex_col().gap(theme.spacing.s8).children(
                    row.rate_windows
                        .iter()
                        .map(|w| render_quota_row(w, now_unix, theme)),
                ),
            )
        })
        .when_some(row.balance.as_ref(), |card, b| {
            card.child(render_balance_block(b, theme))
        })
        .when_some(
            row.reset_credits.as_ref().filter(|c| c.supported),
            |card, credits| {
                card.child(render_reset_credits_block(
                    ix,
                    &row.provider,
                    credits,
                    now_unix,
                    armed,
                    redeeming,
                    theme,
                    cx,
                ))
            },
        )
        .when_some(row.quota_error.as_ref(), |card, err| {
            card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(theme.spacing.s6)
                    .px(theme.spacing.s8)
                    .py(theme.spacing.s6)
                    .rounded(theme.radii.sm)
                    .bg(theme.yellow_soft)
                    .border(theme.borders.thin)
                    .border_color(theme.yellow.opacity(0.32))
                    .child(alert_triangle_icon(theme.yellow, px(13.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.yellow)
                            .child(err.clone()),
                    ),
            )
        })
        .into_any_element()
}

fn render_quota_row(window: &RateWindowInfo, now_unix: i64, theme: &Theme) -> AnyElement {
    let label = format_rate_window_id(&window.id);
    let (used_pct, left_pct) = quota_pct_pair(window.utilization);
    let frac = rate_utilization_fraction(window.utilization);
    let color = bar_color_for_pct(used_pct, theme);
    let reset = window.resets_at.map(|ts| {
        let cd = format_reset_countdown(ts, now_unix);
        match format_reset_time(ts) {
            Some(hhmm) => format!("{cd} ({hhmm})"),
            None => cd,
        }
    });
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .child(
                    div()
                        .text_color(theme.fg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.s8)
                        .child(div().text_color(color).child(t!(
                            "usage-quota-used-left",
                            used = used_pct,
                            left = left_pct
                        )))
                        .when_some(reset, |m, text| {
                            m.child(div().text_color(theme.fg_faint).child(text))
                        }),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(6.0))
                .rounded(theme.radii.xs)
                .bg(theme.line)
                .overflow_hidden()
                .when(frac > 0.0, |bar| {
                    bar.child(div().h_full().w(relative(frac.max(0.02))).bg(color))
                }),
        )
        .into_any_element()
}

fn render_balance_block(balance: &ProviderBalanceInfo, theme: &Theme) -> AnyElement {
    let frac = balance_used_fraction(balance);
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s4)
        .pt(theme.spacing.s4)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(theme.spacing.s8)
                .child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_dim)
                        .child(t!("usage-balance-label")),
                )
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_strong)
                        .child(format_balance_summary(balance)),
                ),
        )
        .when_some(frac, |this, used_frac| {
            let fill =
                bar_color_for_pct((used_frac * 100.0).round().clamp(0.0, 100.0) as u32, theme);
            this.child(
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded(theme.radii.xs)
                    .bg(theme.line)
                    .overflow_hidden()
                    .when(used_frac > 0.0, |b| {
                        b.child(div().h_full().w(relative(used_frac.max(0.02))).bg(fill))
                    }),
            )
        })
        .when_some(
            balance.note.as_ref().filter(|n| !n.trim().is_empty()),
            |this, note| {
                this.child(
                    div()
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(note.clone()),
                )
            },
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_reset_credits_block(
    ix: usize,
    provider_id: &str,
    credits: &ResetCredits,
    now_unix: i64,
    armed: bool,
    redeeming: bool,
    theme: &Theme,
    cx: &mut Context<UsageView>,
) -> AnyElement {
    let provider_confirm = provider_id.to_owned();
    let expiry = nearest_expiry_text(credits, now_unix);
    let tone = if credits.available > 0 {
        ChipTone::Accent
    } else {
        ChipTone::Neutral
    };
    let label = if redeeming {
        t!("usage-reset-redeeming")
    } else if armed {
        t!("usage-reset-confirm")
    } else {
        t!("usage-reset-redeem")
    };
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme.spacing.s8)
        .pt(theme.spacing.s4)
        .border_t(theme.borders.thin)
        .border_color(theme.line)
        .child(
            div()
                .text_size(theme.font_sizes.fs_11)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.fg_dim)
                .child(t!("usage-reset-credits-label")),
        )
        .child(Chip::new(t!("usage-reset-available", count = credits.available)).tone(tone))
        .when_some(expiry, |this, text| {
            this.child(
                div()
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(theme.fg_faint)
                    .child(text),
            )
        })
        .child(div().flex_1().min_w(theme.spacing.s4))
        .when(armed && !redeeming, |this| {
            this.child(
                Button::new(
                    ("usage-reset-cancel", ix),
                    t!("settings-remote-button-cancel"),
                )
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.cancel_redeem(cx))),
            )
        })
        .child(
            Button::new(("usage-reset-redeem", ix), label)
                .small()
                .disabled(credits.available == 0 || redeeming)
                .when(armed, Button::danger)
                .on_click(
                    cx.listener(move |this, _, _, cx| this.press_redeem(&provider_confirm, cx)),
                ),
        )
        .into_any_element()
}

pub(super) fn render_daily_section(daily: &[DailyUsagePoint], theme: &Theme) -> AnyElement {
    let points = recent_daily_points(daily);
    let (fractions, is_cost, max_val) = daily_bar_fractions(points);
    let scale_label = if is_cost {
        t!("usage-daily-scale-cost", max = format_usd_value(max_val))
    } else {
        t!(
            "usage-daily-scale-tokens",
            max = format_tokens_compact(max_val.round().max(0.0) as u64)
        )
    };
    let bar_gap = if points.len() > 45 { px(1.0) } else { px(2.0) };
    let first_day = points.first().map(|p| p.day.clone()).unwrap_or_default();
    let last_day = points.last().map(|p| p.day.clone()).unwrap_or_default();
    let bars = points
        .iter()
        .zip(fractions)
        .enumerate()
        .map(|(ix, (pt, frac))| {
            let details = vec![
                SharedString::from(format_cost_usd(
                    pt.totals.cost_usd,
                    pt.totals.unpriced_requests,
                )),
                SharedString::from(t!(
                    "usage-daily-tooltip-tokens",
                    tokens = format_tokens_compact(total_tokens(&pt.totals)),
                    requests = pt.totals.requests
                )),
            ];
            div()
                .id(("usage-day-bar", ix))
                .flex_1()
                .min_w(px(2.0))
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .hover(|s| s.bg(theme.hover))
                .tooltip(Tooltip::build(
                    SharedString::from(pt.day.clone()),
                    details,
                    None,
                ))
                .when(frac > 0.0, |col| {
                    col.child(
                        div()
                            .w_full()
                            .h(relative(frac))
                            .rounded_tl(theme.radii.xs)
                            .rounded_tr(theme.radii.xs)
                            .bg(theme.accent),
                    )
                })
        });
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .child(section_title(
            t!("usage-section-daily"),
            points.len(),
            theme,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(theme.spacing.s6)
                .px(theme.spacing.s12)
                .py(theme.spacing.s12)
                .rounded(theme.radii.md)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.surface)
                .child(
                    div()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(scale_label),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap(bar_gap)
                        .h(px(108.0))
                        .overflow_hidden()
                        .border_b(theme.borders.thin)
                        .border_color(theme.line_strong)
                        .children(bars),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .text_color(theme.fg_faint)
                        .child(first_day)
                        .child(last_day),
                ),
        )
        .into_any_element()
}

pub(super) fn render_provider_table(
    providers: &[ProviderUsageRow],
    wide: bool,
    theme: &Theme,
) -> AnyElement {
    let rows = sorted_providers(providers);
    table_shell(
        t!("usage-section-by-provider"),
        rows.len(),
        table_header_row(
            t!("usage-col-provider"),
            wide,
            t!("usage-col-requests"),
            theme,
        ),
        rows.into_iter().enumerate().map(|(ix, row)| {
            let name = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s8)
                .min_w_0()
                .child(provider_icon(
                    pled_harness_types::brand::icon_key(&row.provider, None),
                    theme.fg_dim,
                    px(13.0),
                ))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.fg_strong)
                        .child(row.display_name.clone()),
                )
                .into_any_element();
            rollup_row(ix, name, &row.local, wide, None, theme)
        }),
        theme,
    )
}

pub(super) fn render_models_section(
    models: &[ModelUsageRow],
    wide: bool,
    theme: &Theme,
) -> AnyElement {
    let rows = sorted_models(models);
    table_shell(
        t!("usage-section-by-model"),
        models.len(),
        table_header_row(t!("usage-col-model"), wide, t!("usage-col-requests"), theme),
        rows.into_iter().enumerate().map(|(ix, row)| {
            let name = div()
                .id(("usage-model-name", ix))
                .min_w_0()
                .truncate()
                .font_family(theme.fonts.mono.clone())
                .text_color(theme.fg_strong)
                .tooltip(text_tooltip(SharedString::from(row.route.clone())))
                .child(format!("{} / {}", row.provider, row.model))
                .into_any_element();
            rollup_row(ix, name, &row.totals, wide, None, theme)
        }),
        theme,
    )
}

pub(super) fn render_projects_section(
    projects: &[ProjectUsageRow],
    wide: bool,
    theme: &Theme,
) -> AnyElement {
    let rows = sorted_projects(projects);
    table_shell(
        t!("usage-section-by-project"),
        projects.len(),
        table_header_row(
            t!("usage-col-project"),
            wide,
            t!("usage-col-sessions"),
            theme,
        ),
        rows.into_iter().enumerate().map(|(ix, row)| {
            let name = div()
                .id(("usage-project-cwd", ix))
                .min_w_0()
                .font_family(theme.fonts.mono.clone())
                .tooltip(text_tooltip(SharedString::from(row.cwd.clone())))
                .child(path_label(&row.cwd, theme.fg_faint, theme.fg_strong))
                .into_any_element();
            rollup_row(ix, name, &row.totals, wide, Some(row.sessions), theme)
        }),
        theme,
    )
}

fn table_shell<I: IntoIterator<Item = AnyElement>>(
    title: String,
    count: usize,
    header: AnyElement,
    rows: I,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s8)
        .child(section_title(title, count, theme))
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(theme.radii.md)
                .border(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.surface)
                .overflow_hidden()
                .child(header)
                .children(rows),
        )
        .into_any_element()
}

fn table_header_row(primary: String, wide: bool, count_label: String, theme: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .px(theme.spacing.s12)
        .py(theme.spacing.s6)
        .bg(theme.surface_2)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .text_size(theme.font_sizes.fs_11)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.fg_dim)
        .child(div().flex_1().min_w_0().child(primary))
        .child(num_col(count_label, px(72.0), theme.fg_dim))
        .when(wide, |r| {
            r.child(num_col(t!("usage-col-input"), px(64.0), theme.fg_dim))
                .child(num_col(t!("usage-col-output"), px(64.0), theme.fg_dim))
                .child(num_col(t!("usage-col-cache"), px(72.0), theme.fg_dim))
        })
        .child(num_col(t!("usage-col-tokens"), px(72.0), theme.fg_dim))
        .child(num_col(
            t!("usage-col-cost"),
            if wide { px(116.0) } else { px(100.0) },
            theme.fg_dim,
        ))
        .into_any_element()
}

fn rollup_row(
    ix: usize,
    name: AnyElement,
    r: &UsageRollup,
    wide: bool,
    sessions: Option<u64>,
    theme: &Theme,
) -> AnyElement {
    let mono = theme.fonts.mono.clone();
    let cache = format!(
        "{}/{}",
        format_tokens_compact(r.cache_read_tokens),
        format_tokens_compact(r.cache_write_tokens)
    );
    let cost_color = if r.unpriced_requests > 0 {
        theme.yellow
    } else {
        theme.fg_strong
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s12)
        .min_h(px(34.0))
        .px(theme.spacing.s12)
        .py(theme.spacing.s4)
        .when(ix > 0, |row| {
            row.border_t(theme.borders.thin).border_color(theme.line)
        })
        .hover(|s| s.bg(theme.hover))
        .text_size(theme.font_sizes.fs_12)
        .child(div().flex_1().min_w_0().child(name))
        .child(
            num_col(
                sessions.unwrap_or(r.requests).to_string(),
                px(72.0),
                theme.fg_dim,
            )
            .font_family(mono.clone()),
        )
        .when(wide, |row| {
            row.child(
                num_col(
                    format_tokens_compact(r.input_tokens),
                    px(64.0),
                    theme.fg_dim,
                )
                .font_family(mono.clone()),
            )
            .child(
                num_col(
                    format_tokens_compact(r.output_tokens),
                    px(64.0),
                    theme.fg_dim,
                )
                .font_family(mono.clone()),
            )
            .child(num_col(cache, px(72.0), theme.fg_faint).font_family(mono.clone()))
        })
        .child(
            num_col(format_tokens_compact(total_tokens(r)), px(72.0), theme.fg)
                .font_family(mono.clone()),
        )
        .child(
            num_col(
                format_cost_usd_compact(r.cost_usd, r.unpriced_requests),
                if wide { px(116.0) } else { px(100.0) },
                cost_color,
            )
            .font_family(mono),
        )
        .into_any_element()
}

fn num_col(text: String, width: gpui::Pixels, color: gpui::Hsla) -> gpui::Div {
    div()
        .w(width)
        .flex_shrink_0()
        .text_right()
        .whitespace_nowrap()
        .truncate()
        .text_color(color)
        .child(text)
}

fn section_title(title: String, count: usize, theme: &Theme) -> AnyElement {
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
                .child(title),
        )
        .child(
            div()
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_11)
                .text_color(theme.fg_faint)
                .child(format!("{count}")),
        )
        .into_any_element()
}
