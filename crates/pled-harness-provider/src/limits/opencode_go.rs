//! OpenCode Go subscription windows: `GET https://opencode.ai/zen/go/v1/usage`
//! with the provider's API key as a bearer token (the request oh-my-pi's
//! `usage/opencode-go` makes). The reply:
//!
//! ```json
//! {"usage": {
//!   "rolling": {"percent": 21, "status": "ok", "resetsAt": "2026-12-08T05:24:21Z"},
//!   "weekly":  {"percent": 4,  "status": "ok", "resetsAt": "…"},
//!   "monthly": {"percent": 72, "status": "rate-limited", "resetsAt": "…"}
//! }}
//! ```
//!
//! `percent` is `0..=100`; `status` is `ok` or `rate-limited` (the window is
//! spent, whatever the percent says).

use pled_harness_types::RateWindowInfo;
use serde_json::Value;

use crate::ProviderError;

#[cfg(test)]
#[path = "opencode_go_tests.rs"]
mod opencode_go_tests;

const USAGE_URL: &str = "https://opencode.ai/zen/go/v1/usage";
/// Base URLs (without `/v1`) that are OpenCode Go.
const GO_BASES: [&str; 2] = [
    "https://opencode.ai/zen/go",
    "https://opencode.ai/inference/go",
];
/// `(key in the reply, window id on the wire)`.
const WINDOWS: [(&str, &str); 3] = [("rolling", "5h"), ("weekly", "7d"), ("monthly", "monthly")];

/// The usage endpoint for a provider at `base_url`, when that is OpenCode Go.
pub fn usage_url(base_url: &str) -> Option<&'static str> {
    let base = base_url.trim().trim_end_matches('/');
    let base = base
        .strip_suffix("/v1")
        .or_else(|| base.strip_suffix("/V1"))
        .unwrap_or(base);
    GO_BASES
        .iter()
        .any(|go| go.eq_ignore_ascii_case(base))
        .then_some(USAGE_URL)
}

/// Fetches and parses the windows. The key only travels in the header; errors
/// carry the status and the server's message, never the key.
pub async fn fetch(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let user_agent = format!("opencode/{}", crate::opencode::OPENCODE_VERSION);
    let bearer = format!("Bearer {api_key}");
    let body = super::http::get_json(
        client,
        "opencode go usage",
        url,
        &[("authorization", &bearer), ("user-agent", &user_agent)],
    )
    .await?;
    parse_usage(&body)
}

/// The windows in a usage reply; an error when it has none.
pub fn parse_usage(body: &Value) -> Result<Vec<RateWindowInfo>, ProviderError> {
    let usage = body
        .get("usage")
        .filter(|u| u.is_object())
        .ok_or_else(|| ProviderError::Malformed("opencode go usage: no usage object".into()))?;
    let windows: Vec<RateWindowInfo> = WINDOWS
        .iter()
        .filter_map(|(key, id)| parse_window(usage.get(*key)?, id))
        .collect();
    if windows.is_empty() {
        return Err(ProviderError::Malformed(
            "opencode go usage: no readable window".into(),
        ));
    }
    Ok(windows)
}

fn parse_window(window: &Value, id: &str) -> Option<RateWindowInfo> {
    let percent = window
        .get("percent")?
        .as_f64()
        .filter(|p| p.is_finite() && *p >= 0.0)?;
    let spent = window.get("status").and_then(Value::as_str) == Some("rate-limited");
    let utilization = if spent {
        1.0
    } else {
        (percent / 100.0).min(1.0)
    };
    Some(RateWindowInfo {
        id: id.to_string(),
        utilization,
        resets_at: window.get("resetsAt").and_then(super::http::epoch_secs),
    })
}
