//! ChatGPT/Codex subscription windows from Responses API reply headers, as the
//! Codex CLI reads them (`codex-rs/codex-api/src/rate_limits.rs`):
//!
//! - `x-codex-{primary,secondary}-used-percent` — `0..=100`;
//! - `x-codex-{primary,secondary}-window-minutes` — the window's length;
//! - `x-codex-{primary,secondary}-reset-at` — Unix seconds, or the older
//!   `…-reset-after-seconds` relative to the reply.
//!
//! Only the default `x-codex` family is read; the per-model metered families
//! (`x-codex-<id>-…`) are left out. A plain OpenAI API-key reply carries none of
//! these and yields no windows.

use pled_harness_types::RateWindowInfo;
use reqwest::header::HeaderMap;

#[cfg(test)]
#[path = "codex_tests.rs"]
mod codex_tests;

const PREFIX: &str = "x-codex";

/// The windows the reply's headers report; `now_secs` (Unix seconds) anchors
/// a relative reset. Empty when the reply has none.
pub fn parse_headers(headers: &HeaderMap, now_secs: i64) -> Vec<RateWindowInfo> {
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|slot| parse_window(headers, slot, now_secs))
        .collect()
}

fn parse_window(headers: &HeaderMap, slot: &str, now_secs: i64) -> Option<RateWindowInfo> {
    let used_percent = header_f64(headers, &format!("{PREFIX}-{slot}-used-percent"))?;
    let minutes = header_i64(headers, &format!("{PREFIX}-{slot}-window-minutes"));
    let resets_at = header_i64(headers, &format!("{PREFIX}-{slot}-reset-at")).or_else(|| {
        header_i64(headers, &format!("{PREFIX}-{slot}-reset-after-seconds"))
            .filter(|secs| *secs >= 0)
            .map(|secs| now_secs.saturating_add(secs))
    });
    // The server sends zeros for a window the plan does not have.
    let has_data = used_percent != 0.0 || minutes.is_some_and(|m| m != 0) || resets_at.is_some();
    if !has_data {
        return None;
    }
    Some(RateWindowInfo {
        id: minutes
            .and_then(super::window_label)
            .unwrap_or_else(|| slot.to_string()),
        utilization: (used_percent / 100.0).clamp(0.0, 1.0),
        resets_at,
    })
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok().map(str::trim)
}

fn header_f64(headers: &HeaderMap, name: &str) -> Option<f64> {
    header_str(headers, name)?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn header_i64(headers: &HeaderMap, name: &str) -> Option<i64> {
    let raw = header_str(headers, name)?;
    raw.parse::<i64>().ok().or_else(|| {
        // Tolerate `"3600.0"`.
        raw.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v as i64)
    })
}
