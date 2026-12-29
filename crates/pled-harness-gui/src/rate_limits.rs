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
        "daily" | "one_day" | "one-day" | "1d" | "24h" => t!("shell-rate-1d"),
        "seven_day" | "seven-day" | "7d" => t!("shell-rate-7d"),
        "monthly" => t!("shell-rate-monthly"),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuotaFamily {
    Gemini,
    Claude,
    Gpt,
}

fn model_quota_family(model_id: &str) -> Option<QuotaFamily> {
    let m = model_id.trim().to_ascii_lowercase();
    if m.contains("gemini")
        || m.contains("orchestrator")
        || m.contains("imagen")
        || m.contains("veo")
    {
        Some(QuotaFamily::Gemini)
    } else if m.contains("claude")
        || m.contains("opus")
        || m.contains("sonnet")
        || m.contains("haiku")
    {
        Some(QuotaFamily::Claude)
    } else if m.contains("gpt")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || m.contains("codex")
    {
        Some(QuotaFamily::Gpt)
    } else {
        None
    }
}

/// Returns `true` when `window_id` applies to `model_id`.
///
/// Global windows (`five_hour`, `seven_day`, `daily`, `monthly`) match every model.
/// Family-tagged windows match only the active model's family, and Claude sub-tier tags
/// (`opus`, `sonnet`, `haiku`) exclude other Claude sub-tiers.
pub fn window_matches_model(window_id: &str, model_id: &str) -> bool {
    let w = window_id.trim().to_ascii_lowercase();
    let m = model_id.trim().to_ascii_lowercase();

    let w_gemini = w.contains("gemini");
    let w_opus = w.contains("opus");
    let w_sonnet = w.contains("sonnet");
    let w_haiku = w.contains("haiku");
    let w_has_claude_sub = w_opus || w_sonnet || w_haiku;
    let w_claude = w.contains("claude") || w_has_claude_sub;
    let w_gpt = w.contains("gpt") || w.contains("codex");

    if !w_gemini && !w_claude && !w_gpt {
        return true;
    }

    match model_quota_family(&m) {
        Some(QuotaFamily::Gemini) => w_gemini,
        Some(QuotaFamily::Claude) => {
            if !w_claude {
                return false;
            }
            if !w_has_claude_sub {
                return true;
            }
            (w_opus && m.contains("opus"))
                || (w_sonnet && m.contains("sonnet"))
                || (w_haiku && m.contains("haiku"))
        }
        Some(QuotaFamily::Gpt) => w_gpt,
        None => false,
    }
}

/// The tightest window relevant to `model_id`, falling back to [`tightest_window`] when
/// `model_id` is `None` (or empty) or when no window matches it.
pub fn tightest_window_for_model<'a>(
    windows: &'a [RateWindowInfo],
    model_id: Option<&str>,
) -> Option<&'a RateWindowInfo> {
    let Some(model_id) = model_id.map(str::trim).filter(|m| !m.is_empty()) else {
        return tightest_window(windows);
    };
    windows
        .iter()
        .filter(|w| window_matches_model(&w.id, model_id))
        .max_by(|a, b| a.utilization.total_cmp(&b.utilization))
        .or_else(|| tightest_window(windows))
}

/// Returns a copy of `windows` ordered for popover display: windows matching `model_id` come
/// first, followed by the remaining windows, preserving relative order within each group.
pub fn order_windows_for_model(
    windows: &[RateWindowInfo],
    model_id: Option<&str>,
) -> Vec<RateWindowInfo> {
    let Some(model_id) = model_id.map(str::trim).filter(|m| !m.is_empty()) else {
        return windows.to_vec();
    };
    let mut matching = Vec::with_capacity(windows.len());
    let mut rest = Vec::new();
    for window in windows {
        if window_matches_model(&window.id, model_id) {
            matching.push(window.clone());
        } else {
            rest.push(window.clone());
        }
    }
    matching.extend(rest);
    matching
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
        .w_full()
        .min_w_0()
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
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x(if compact {
                            theme.spacing.s4
                        } else {
                            theme.spacing.s6
                        })
                        .gap_y(px(1.0))
                        .font_family(theme.fonts.mono.clone())
                        .text_size(theme.font_sizes.fs_11)
                        .child(
                            div()
                                .min_w_0()
                                .text_color(theme.fg_dim)
                                .child(SharedString::from(label)),
                        )
                        .child(
                            div()
                                .min_w_0()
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
