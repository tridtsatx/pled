//! OpenRouter credit balance: `GET https://openrouter.ai/api/v1/credits`.
//!
//! Response shape:
//! ```json
//! {"data": {"total_credits": 100.5, "total_usage": 25.75}}
//! ```

use pled_harness_types::usage_overview::ProviderBalanceInfo;
use serde_json::Value;

use super::http::{get_json, number};
use crate::ProviderError;

#[cfg(test)]
#[path = "openrouter_tests.rs"]
mod openrouter_tests;

const HOST: &str = "openrouter.ai";

pub fn balance_url(base_url: &str) -> String {
    format!("{}/credits", base_url.trim_end_matches('/'))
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
        "openrouter credits",
        url,
        &[("authorization", &bearer)],
    )
    .await?;
    parse_balance(&body)
}

pub fn parse_balance(body: &Value) -> Result<ProviderBalanceInfo, ProviderError> {
    let Some(data) = body.get("data").and_then(Value::as_object) else {
        return Err(ProviderError::Malformed(
            "openrouter credits: missing data object".into(),
        ));
    };
    let total = data.get("total_credits").and_then(number).ok_or_else(|| {
        ProviderError::Malformed("openrouter credits: missing total_credits".into())
    })?;
    let used = data.get("total_usage").and_then(number).ok_or_else(|| {
        ProviderError::Malformed("openrouter credits: missing total_usage".into())
    })?;
    Ok(ProviderBalanceInfo {
        currency: "USD".to_string(),
        available: Some(total - used),
        total: Some(total),
        used: Some(used),
        note: None,
    })
}
