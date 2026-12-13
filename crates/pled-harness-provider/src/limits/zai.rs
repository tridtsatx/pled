//! Z.AI / Zhipu coding-plan quota: `GET {origin}/api/monitor/usage/quota/limit`
//! with the raw API key as the `Authorization` value (no `Bearer`), the request
//! oh-my-pi's `usage/zai` makes against `api.z.ai`; the same path serves
//! `open.bigmodel.cn`. The reply:
//!
//! ```json
//! {"success": true, "code": 200, "data": {"level": "pro", "limits": [
//!   {"type": "TOKENS_LIMIT", "unit": 3, "number": 5, "usage": 40000000,
//!    "currentValue": 12000000, "percentage": 30, "nextResetTime": 1796707461000},
//!   {"type": "TIME_LIMIT", "unit": 5, "number": 1, "usage": 1000,
//!    "currentValue": 20, "percentage": 2, "nextResetTime": 1798000000000}]}}
//! ```
//!
//! `unit` is the span's unit (3 hours, 4 days, 5 months, 6 weeks) and `number`
//! how many of them; `currentValue / usage` is the spend (`percentage` is a
//! rounded `0..=100` of it, used when the counters are absent).

use pled_harness_types::RateWindowInfo;
use serde_json::Value;

use super::http::{epoch_secs, get_json, number, ratio};
use crate::ProviderError;

#[cfg(test)]
#[path = "zai_tests.rs"]
mod zai_tests;

const QUOTA_PATH: &str = "/api/monitor/usage/quota/limit";

/// The quota endpoint of the provider at `base_url`: its origin plus the path.
pub fn usage_url(base_url: &str) -> Option<String> {
    let (scheme, rest) = base_url.trim().split_once("://")?;
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .filter(|a| !a.is_empty())?;
    Some(format!("{scheme}://{authority}{QUOTA_PATH}"))
}

pub async fn fetch(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let body = get_json(client, "z.ai usage", url, &[("authorization", api_key)]).await?;
    parse_usage(&body)
}

/// The windows in a quota reply, the most-spent one per span; an error when the
/// reply is a rejection or has no readable window.
pub fn parse_usage(body: &Value) -> Result<Vec<RateWindowInfo>, ProviderError> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        let message = body
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("rejected");
        return Err(ProviderError::Malformed(format!("z.ai usage: {message}")));
    }
    let limits = body
        .pointer("/data/limits")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut windows: Vec<RateWindowInfo> = Vec::new();
    for window in limits.iter().filter_map(parse_limit) {
        match windows.iter_mut().find(|w| w.id == window.id) {
            Some(known) if known.utilization >= window.utilization => {}
            Some(known) => *known = window,
            None => windows.push(window),
        }
    }
    if windows.is_empty() {
        return Err(ProviderError::Malformed(
            "z.ai usage: no readable window".into(),
        ));
    }
    Ok(windows)
}

fn parse_limit(item: &Value) -> Option<RateWindowInfo> {
    // Feature quotas (search, reader) carry other `type`s and are not the plan.
    let kind = item.get("type")?.as_str()?;
    if !matches!(kind, "TOKENS_LIMIT" | "TIME_LIMIT" | "CREDIT_LIMIT") {
        return None;
    }
    let limit = item.get("usage").and_then(number);
    let used = item.get("currentValue").and_then(number);
    let utilization = used
        .zip(limit)
        .and_then(|(used, limit)| ratio(used, limit))
        .or_else(|| {
            let percent = item.get("percentage").and_then(number)?;
            (percent >= 0.0).then(|| (percent / 100.0).min(1.0))
        })?;
    Some(RateWindowInfo {
        id: window_id(item)?,
        utilization,
        resets_at: item.get("nextResetTime").and_then(epoch_secs),
    })
}

/// `5h`, `7d`, `30d` from the `unit` / `number` pair; months have no fixed length
/// and read `monthly`.
fn window_id(item: &Value) -> Option<String> {
    let count = item
        .get("number")
        .and_then(number)
        .filter(|n| *n >= 1.0)
        .unwrap_or(1.0) as i64;
    let minutes = match item.get("unit").and_then(number)? as i64 {
        3 => count * 60,
        4 => count * 24 * 60,
        6 => count * 7 * 24 * 60,
        5 if count == 1 => return Some("monthly".into()),
        _ => return None,
    };
    super::window_label(minutes)
}
