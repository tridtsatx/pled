//! MiniMax Token Plan quota: `GET {origin}/v1/token_plan/remains` with the plan's
//! API key as a bearer token (the request oh-my-pi's `usage/minimax-code` makes;
//! MiniMax's own CLI reads the same endpoint). The reply:
//!
//! ```json
//! {"base_resp": {"status_code": 0},
//!  "model_remains": [{"model_name": "general",
//!    "start_time": 1796689200000, "end_time": 1796707200000,
//!    "current_interval_remaining_percent": 79, "current_interval_status": 1,
//!    "weekly_start_time": 1796601600000, "weekly_end_time": 1797206400000,
//!    "current_weekly_remaining_percent": 96, "current_weekly_status": 1}]}
//! ```
//!
//! Answers HTTP 200 even to a rejected key, so `base_resp.status_code` decides.
//! `*_status` is 1 normal, 2 exhausted, 3 unlimited; a bucket whose both windows
//! are unlimited with zero totals is a model outside the plan and is skipped.

use pled_harness_types::RateWindowInfo;
use serde_json::Value;

use super::http::{epoch_secs, get_json, number};
use crate::ProviderError;

#[cfg(test)]
#[path = "minimax_tests.rs"]
mod minimax_tests;

const REMAINS_PATH: &str = "/v1/token_plan/remains";
const STATUS_EXHAUSTED: f64 = 2.0;
const STATUS_UNLIMITED: f64 = 3.0;

/// The quota endpoint of the provider at `base_url`: its origin plus the path
/// (the OpenAI route `/v1` and the Anthropic route `/anthropic` share the host).
pub fn usage_url(base_url: &str) -> Option<String> {
    let (scheme, rest) = base_url.trim().split_once("://")?;
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .filter(|a| !a.is_empty())?;
    Some(format!("{scheme}://{authority}{REMAINS_PATH}"))
}

pub async fn fetch(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let bearer = format!("Bearer {api_key}");
    let body = get_json(client, "minimax usage", url, &[("authorization", &bearer)]).await?;
    parse_usage(&body)
}

/// The windows of every in-plan bucket, the most-spent one per span.
pub fn parse_usage(body: &Value) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let code = body
        .pointer("/base_resp/status_code")
        .and_then(number)
        .unwrap_or(-1.0);
    if code != 0.0 {
        return Err(ProviderError::Auth(format!(
            "minimax usage: rejected (status_code {code})"
        )));
    }
    let buckets = body
        .get("model_remains")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut windows: Vec<RateWindowInfo> = Vec::new();
    for bucket in buckets.iter().filter(|b| !outside_plan(b)) {
        for window in [
            window(bucket, "start_time", "end_time", "current_interval"),
            window(
                bucket,
                "weekly_start_time",
                "weekly_end_time",
                "current_weekly",
            ),
        ]
        .into_iter()
        .flatten()
        {
            match windows.iter_mut().find(|w| w.id == window.id) {
                Some(known) if known.utilization >= window.utilization => {}
                Some(known) => *known = window,
                None => windows.push(window),
            }
        }
    }
    if windows.is_empty() {
        return Err(ProviderError::Malformed(
            "minimax usage: no readable window".into(),
        ));
    }
    Ok(windows)
}

fn field(bucket: &Value, key: &str) -> Option<f64> {
    bucket.get(key).and_then(number)
}

fn outside_plan(bucket: &Value) -> bool {
    field(bucket, "current_interval_total_count") == Some(0.0)
        && field(bucket, "current_weekly_total_count") == Some(0.0)
        && field(bucket, "current_interval_status") == Some(STATUS_UNLIMITED)
        && field(bucket, "current_weekly_status") == Some(STATUS_UNLIMITED)
}

/// One window of `bucket`: its span from the start and end stamps, its spend from
/// `{prefix}_remaining_percent`, exhausted whatever the percent says when
/// `{prefix}_status` is 2.
fn window(bucket: &Value, start_key: &str, end_key: &str, prefix: &str) -> Option<RateWindowInfo> {
    let start = bucket.get(start_key).and_then(epoch_secs)?;
    let end = bucket.get(end_key).and_then(epoch_secs)?;
    let id = super::window_label((end - start) / 60)?;
    let exhausted = field(bucket, &format!("{prefix}_status")) == Some(STATUS_EXHAUSTED);
    let utilization = if exhausted {
        1.0
    } else {
        let remaining = field(bucket, &format!("{prefix}_remaining_percent"))?;
        ((100.0 - remaining) / 100.0).clamp(0.0, 1.0)
    };
    Some(RateWindowInfo {
        id,
        utilization,
        resets_at: Some(end),
    })
}
