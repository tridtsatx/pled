//! Kimi Code quota: `GET {base}/usages` with the API key as a bearer token (the
//! request Kimi's own CLI and oh-my-pi's `usage/kimi` make against
//! `api.kimi.com/coding/v1`). The reply:
//!
//! ```json
//! {"usage": {"limit": "100", "used": "27", "resetTime": "2026-12-14T00:00:00Z"},
//!  "limits": [{"window": {"duration": 300, "timeUnit": "TIME_UNIT_MINUTE"},
//!              "detail": {"limit": "100", "remaining": "80",
//!                         "resetTime": "2026-12-08T05:24:21Z"}}]}
//! ```
//!
//! `usage` is the weekly quota (no span stated); each `limits` entry is a rolling
//! window whose span is its `window`. Counts may print as strings.

use pled_harness_types::RateWindowInfo;
use serde_json::Value;

use super::http::{epoch_secs, get_json, number, ratio};
use crate::ProviderError;

#[cfg(test)]
#[path = "kimi_tests.rs"]
mod kimi_tests;

/// The usage endpoint of the Kimi Code provider at `base_url`.
pub fn usage_url(base_url: &str) -> String {
    format!("{}/usages", base_url.trim().trim_end_matches('/'))
}

pub async fn fetch(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let bearer = format!("Bearer {api_key}");
    let body = get_json(client, "kimi usage", url, &[("authorization", &bearer)]).await?;
    parse_usage(&body)
}

pub fn parse_usage(body: &Value) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let mut windows: Vec<RateWindowInfo> = Vec::new();
    if let Some(weekly) = body.get("usage").and_then(|u| parse_detail(u, "7d".into())) {
        windows.push(weekly);
    }
    for item in body
        .get("limits")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let detail = item.get("detail").unwrap_or(item);
        let Some(id) = item.get("window").and_then(window_id) else {
            continue;
        };
        if let Some(window) = parse_detail(detail, id)
            && !windows.iter().any(|w| w.id == window.id)
        {
            windows.push(window);
        }
    }
    if windows.is_empty() {
        return Err(ProviderError::Malformed(
            "kimi usage: no readable window".into(),
        ));
    }
    Ok(windows)
}

/// `limit` with `used` or `remaining`, and the reset stamp, as one window.
fn parse_detail(detail: &Value, id: String) -> Option<RateWindowInfo> {
    let limit = detail.get("limit").and_then(number)?;
    let used = match detail.get("used").and_then(number) {
        Some(used) => used,
        None => limit - detail.get("remaining").and_then(number)?,
    };
    let resets_at = ["resetTime", "reset_at", "resetAt", "reset_time"]
        .iter()
        .find_map(|key| detail.get(*key).and_then(epoch_secs));
    Some(RateWindowInfo {
        id,
        utilization: ratio(used, limit)?,
        resets_at,
    })
}

/// `5h` from `{"duration": 300, "timeUnit": "TIME_UNIT_MINUTE"}`.
fn window_id(window: &Value) -> Option<String> {
    let duration = window.get("duration").and_then(number)? as i64;
    let unit = window.get("timeUnit")?.as_str()?.to_ascii_uppercase();
    let minutes = if unit.contains("MINUTE") {
        duration
    } else if unit.contains("HOUR") {
        duration * 60
    } else if unit.contains("DAY") {
        duration * 24 * 60
    } else {
        return None;
    };
    super::window_label(minutes)
}
