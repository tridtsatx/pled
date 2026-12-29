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

use pled_harness_net::HttpClient;
use pled_harness_types::RateWindowInfo;
use reqwest::header::HeaderMap;
use serde_json::Value;

use super::codex_resets::ResetAuth;
use super::http::{epoch_secs, get_json, number};
use crate::ProviderError;

#[cfg(test)]
#[path = "codex_tests.rs"]
mod codex_tests;

const PREFIX: &str = "x-codex";
const USAGE_PATH: &str = "wham/usage";

/// Fetch ChatGPT/Codex rolling usage windows from `GET {base}/wham/usage`.
pub async fn fetch_usage(
    client: &HttpClient,
    base: &str,
    auth: &ResetAuth,
    now_secs: i64,
) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let url = format!("{}/{USAGE_PATH}", base.trim_end_matches('/'));
    let headers = auth.headers();
    let pairs: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let body = get_json(client.for_url(&url), "codex usage", &url, &pairs).await?;
    Ok(parse_usage(&body, now_secs))
}

/// Parse `rate_limit.{primary_window,secondary_window}` from a `wham/usage` JSON body.
pub fn parse_usage(body: &Value, now_secs: i64) -> Vec<RateWindowInfo> {
    let Some(rate_limit) = body.get("rate_limit") else {
        return Vec::new();
    };
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|slot| {
            let obj = rate_limit.get(format!("{slot}_window"))?;
            parse_usage_window(obj, slot, now_secs)
        })
        .collect()
}

fn parse_usage_window(obj: &Value, slot: &str, now_secs: i64) -> Option<RateWindowInfo> {
    let used_percent = obj.get("used_percent").and_then(number)?;
    let minutes = obj
        .get("limit_window_seconds")
        .and_then(number)
        .filter(|&s| s > 0.0)
        .map(|s| (s / 60.0).round() as i64);
    let resets_at = obj.get("reset_at").and_then(epoch_secs).or_else(|| {
        obj.get("reset_after_seconds")
            .and_then(number)
            .filter(|&s| s >= 0.0)
            .map(|s| now_secs.saturating_add(s as i64))
    });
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
