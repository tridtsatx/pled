//! DeepSeek account balance: `GET https://api.deepseek.com/user/balance`.
//!
//! Response shape:
//! ```json
//! {
//!   "is_available": true,
//!   "balance_infos": [
//!     {"currency": "USD", "total_balance": "11.50", "granted_balance": "1.50", "topped_up_balance": "10.00"}
//!   ]
//! }
//! ```

use pled_harness_types::usage_overview::ProviderBalanceInfo;
use serde_json::Value;

use super::http::{get_json, number};
use crate::ProviderError;

#[cfg(test)]
#[path = "deepseek_tests.rs"]
mod deepseek_tests;

const HOST: &str = "api.deepseek.com";

pub fn balance_url(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    let root = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
    format!("{root}/user/balance")
}

pub fn matches_host(base_url: &str) -> bool {
    super::host_matches(base_url, &[HOST])
}

pub async fn fetch(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
) -> Result<ProviderBalanceInfo, ProviderError> {
    let bearer = format!("Bearer {api_key}");
    let body = get_json(
        client,
        "deepseek balance",
        url,
        &[("authorization", &bearer)],
    )
    .await?;
    parse_balance(&body)
}

pub fn parse_balance(body: &Value) -> Result<ProviderBalanceInfo, ProviderError> {
    let infos = body
        .get("balance_infos")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ProviderError::Malformed("deepseek balance: missing balance_infos".into())
        })?;
    let primary = infos
        .iter()
        .find(|item| {
            item.get("currency")
                .and_then(Value::as_str)
                .is_some_and(|c| c.eq_ignore_ascii_case("USD"))
        })
        .or_else(|| infos.first())
        .ok_or_else(|| ProviderError::Malformed("deepseek balance: empty balance_infos".into()))?;

    let currency = primary
        .get("currency")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("USD")
        .to_ascii_uppercase();
    let available = primary
        .get("total_balance")
        .and_then(number)
        .ok_or_else(|| {
            ProviderError::Malformed("deepseek balance: missing total_balance".into())
        })?;
    let granted = primary.get("granted_balance").and_then(number);
    let topped_up = primary.get("topped_up_balance").and_then(number);
    let is_available = body
        .get("is_available")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let mut notes = Vec::new();
    if !is_available {
        notes.push("unavailable".to_string());
    }
    if let (Some(g), Some(t)) = (granted, topped_up)
        && (g > 0.0 || t > 0.0)
    {
        notes.push(format!("granted {g:.2}, topped up {t:.2}"));
    }
    for extra in infos {
        let Some(code) = extra.get("currency").and_then(Value::as_str) else {
            continue;
        };
        if !code.eq_ignore_ascii_case(&currency)
            && let Some(val) = extra.get("total_balance").and_then(number)
        {
            notes.push(format!("{code} {val:.2}"));
        }
    }

    Ok(ProviderBalanceInfo {
        currency,
        available: Some(available),
        total: None,
        used: None,
        note: (!notes.is_empty()).then(|| notes.join(" · ")),
    })
}
