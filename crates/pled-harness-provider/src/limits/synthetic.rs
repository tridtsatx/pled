//! Synthetic quota: `GET https://api.synthetic.new/v2/quotas` with the API key
//! as a bearer token (the request oh-my-pi's `usage/synthetic.ts` makes). The
//! reply:
//!
//! ```json
//! {"rollingFiveHourLimit": {"remaining": 120, "max": 135, "limited": false,
//!                           "nextTickAt": "2026-12-08T05:24:21Z", "tickPercent": 0.05},
//!  "weeklyTokenLimit": {"percentRemaining": 82.5, "maxCredits": "$24.00",
//!                       "remainingCredits": "$19.80", "nextRegenAt": "2026-12-08T09:00:00Z",
//!                       "nextRegenCredits": "$0.48"}}
//! ```
//!
//! The rolling request allowance is the `5h` window (`limited` marks it spent
//! whatever the counters say), the credit allowance the `7d` one. A block
//! missing from the reply is skipped.

use pled_harness_types::RateWindowInfo;
use serde_json::Value;

use super::http::{epoch_secs, get_json, number, ratio};
use crate::ProviderError;

#[cfg(test)]
#[path = "synthetic_tests.rs"]
mod synthetic_tests;

const QUOTAS_URL: &str = "https://api.synthetic.new/v2/quotas";
/// The host a Synthetic base URL (`…/openai/v1`) lives on.
const HOST: &str = "api.synthetic.new";

/// The quota endpoint, when `base_url` is Synthetic's own.
pub fn usage_url(base_url: &str) -> Option<String> {
    let (_, rest) = base_url.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    authority
        .eq_ignore_ascii_case(HOST)
        .then(|| QUOTAS_URL.to_owned())
}

pub async fn fetch(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let bearer = format!("Bearer {api_key}");
    let body = get_json(
        client,
        "synthetic quotas",
        url,
        &[("authorization", &bearer)],
    )
    .await?;
    parse_quotas(&body)
}

pub fn parse_quotas(body: &Value) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let windows: Vec<RateWindowInfo> = [
        body.get("rollingFiveHourLimit").and_then(rolling_window),
        body.get("weeklyTokenLimit").and_then(weekly_window),
    ]
    .into_iter()
    .flatten()
    .collect();
    if windows.is_empty() {
        return Err(ProviderError::Malformed(
            "synthetic quotas: no readable window".into(),
        ));
    }
    Ok(windows)
}

fn rolling_window(block: &Value) -> Option<RateWindowInfo> {
    let max = block.get("max").and_then(number);
    let remaining = block.get("remaining").and_then(number);
    let spent = block.get("limited").and_then(Value::as_bool) == Some(true);
    let utilization = if spent {
        1.0
    } else {
        ratio(max? - remaining?, max?)?
    };
    Some(RateWindowInfo {
        id: "5h".into(),
        utilization,
        resets_at: block.get("nextTickAt").and_then(epoch_secs),
    })
}

fn weekly_window(block: &Value) -> Option<RateWindowInfo> {
    let utilization = match block.get("percentRemaining").and_then(number) {
        Some(percent) => (1.0 - percent / 100.0).clamp(0.0, 1.0),
        None => {
            let max = block.get("maxCredits").and_then(dollars)?;
            ratio(max - block.get("remainingCredits").and_then(dollars)?, max)?
        }
    };
    Some(RateWindowInfo {
        id: "7d".into(),
        utilization,
        resets_at: block.get("nextRegenAt").and_then(epoch_secs),
    })
}

/// `"$19.80"` (or a bare number) as dollars.
fn dollars(value: &Value) -> Option<f64> {
    match value.as_str() {
        Some(text) => text.trim().trim_start_matches('$').trim().parse().ok(),
        None => number(value),
    }
}
