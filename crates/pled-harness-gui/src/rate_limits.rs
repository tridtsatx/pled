//! Formatting and compact UI rendering for loop-transport subscription rate-limit
//! windows (`Event::TransportRateLimit` / `RateWindowInfo`).

use chrono::{DateTime, Local, TimeZone};
use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, div, px};
use pled_harness_i18n::t;
use pled_harness_types::{ProviderAuthInfo, RateWindowInfo};

use crate::theme::{ActiveTheme as _, Theme};

#[cfg(test)]
#[path = "rate_limits_tests.rs"]
mod rate_limits_tests;

/// Returns `true` when `provider_id` is a built-in loop-transport CLI provider.
pub fn is_transport_provider_id(provider_id: &str) -> bool {
    let lower = provider_id.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "claude-sub" | "claude-code" | "antigravity" | "agy"
    )
}

/// Returns `true` when `provider_id` uses an external CLI loop transport according
/// to `auth` (`auth_kind == "external_cli"`) or known transport provider IDs.
pub fn is_transport_provider(provider_id: &str, auth: Option<&ProviderAuthInfo>) -> bool {
    if let Some(info) = auth {
        return info.auth_kind == "external_cli";
    }
    is_transport_provider_id(provider_id)
}

/// Formats a `RateWindowInfo.id` into compact UI label (`"5h"`, `"7d"`, etc.).
pub fn format_rate_window_id(id: &str) -> String {
    let normalized = id.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "five_hour" | "five-hour" | "5h" => t!("shell-rate-5h"),
        "seven_day" | "seven-day" | "7d" => t!("shell-rate-7d"),
        _ => {
            if let Some(rest) = normalized.strip_prefix("seven_day_") {
                t!("shell-rate-7d-named", name = rest.replace('_', " "))
            } else if let Some(rest) = normalized.strip_prefix("five_hour_") {
                t!("shell-rate-5h-named", name = rest.replace('_', " "))
            } else if normalized.is_empty() {
                t!("shell-rate-quota")
            } else {
                id.trim().replace('_', " ")
            }
        }
    }
}

/// Converts a `0.0..=1.0` utilization ratio into a whole percentage `0..=100`.
pub fn format_rate_utilization_pct(utilization: f64) -> u32 {
    if !utilization.is_finite() {
        return 0;
    }
    (utilization * 100.0).round().clamp(0.0, 100.0) as u32
}

/// Returns clamped `0.0..=1.0` bar fraction for a `RateWindowInfo.utilization`.
pub fn rate_utilization_fraction(utilization: f64) -> f32 {
    if !utilization.is_finite() {
        return 0.0;
    }
    utilization.clamp(0.0, 1.0) as f32
}

/// Formats a Unix-seconds reset timestamp into local `"HH:MM"` using `tz`.
pub fn format_reset_time_with_tz<Tz: TimeZone>(resets_at: i64, tz: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    DateTime::from_timestamp(resets_at, 0)
        .map(|dt| dt.with_timezone(tz).format("%H:%M").to_string())
}

/// Formats a Unix-seconds reset timestamp into local `"HH:MM"`.
pub fn format_reset_time(resets_at: i64) -> Option<String> {
    format_reset_time_with_tz(resets_at, &Local)
}

/// Formats `"18% · resets 21:00"` (or `"19%"` when `resets_at` is `None`) using `tz`.
pub fn format_rate_window_value_with_tz<Tz: TimeZone>(window: &RateWindowInfo, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let pct = format_rate_utilization_pct(window.utilization);
    match window
        .resets_at
        .and_then(|ts| format_reset_time_with_tz(ts, tz))
    {
        Some(hhmm) => t!("shell-rate-value-resets", pct = pct, time = hhmm),
        None => format!("{pct}%"),
    }
}

/// Formats `"5h 18% · resets 21:00"` or `"7d 19%"` using `tz`.
pub fn format_rate_window_summary_with_tz<Tz: TimeZone>(window: &RateWindowInfo, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let id = format_rate_window_id(&window.id);
    let val = format_rate_window_value_with_tz(window, tz);
    format!("{id} {val}")
}

/// Formats `"5h 18% · resets 21:00"` or `"7d 19%"` in the local timezone.
pub fn format_rate_window_summary(window: &RateWindowInfo) -> String {
    format_rate_window_summary_with_tz(window, &Local)
}

/// Formats `"18% · resets 21:00"` or `"19%"` in the local timezone.
pub fn format_rate_window_value(window: &RateWindowInfo) -> String {
    format_rate_window_value_with_tz(window, &Local)
}

/// The window closest to running out — what a one-glance meter shows.
pub fn tightest_window(windows: &[RateWindowInfo]) -> Option<&RateWindowInfo> {
    windows
        .iter()
        .max_by(|a, b| a.utilization.total_cmp(&b.utilization))
}

/// `"5h 18%"`: the compact topbar meter's label.
pub fn format_compact_window(window: &RateWindowInfo) -> String {
    let id = format_rate_window_id(&window.id);
    let pct = format_rate_utilization_pct(window.utilization);
    format!("{id} {pct}%")
}

/// Neutral below 65%, yellow from 65%, red from 85% (the context meter's scale).
pub(crate) fn bar_color_for_pct(pct: u32, theme: &Theme) -> gpui::Hsla {
    if pct >= 85 {
        theme.red
    } else if pct >= 65 {
        theme.yellow
    } else {
        theme.fg_dim
    }
}

/// Renders compact rate-limit bars (used in topbar popover, Activity rail, and model picker detail).
pub fn render_rate_limit_rows(windows: &[RateWindowInfo], compact: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    render_rate_limit_rows_with_theme(windows, compact, theme)
}

/// Renders compact rate-limit bars using an explicit `&Theme`.
pub fn render_rate_limit_rows_with_theme(
    windows: &[RateWindowInfo],
    compact: bool,
    theme: &Theme,
) -> AnyElement {
    let gap = if compact {
        theme.spacing.s4
    } else {
        theme.spacing.s6
    };
    div()
        .flex()
        .flex_col()
        .gap(gap)
        .children(windows.iter().map(|w| {
            let label = format_rate_window_id(&w.id);
            let value = format_rate_window_value(w);
            let pct = format_rate_utilization_pct(w.utilization);
            let frac = rate_utilization_fraction(w.utilization);
            let fill_color = bar_color_for_pct(pct, theme);

            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(theme.spacing.s8)
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .child(
                            div()
                                .text_color(theme.fg_dim)
                                .child(SharedString::from(label)),
                        )
                        .child(
                            div()
                                .text_color(if pct >= 85 {
                                    theme.red
                                } else if pct >= 65 {
                                    theme.yellow
                                } else {
                                    theme.fg_strong
                                })
                                .child(SharedString::from(value)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(4.0))
                        .rounded(theme.radii.xs)
                        .bg(theme.line)
                        .overflow_hidden()
                        .when(frac > 0.0, |bar| {
                            bar.child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(frac.max(0.02)))
                                    .bg(fill_color),
                            )
                        }),
                )
        }))
        .into_any_element()
}
