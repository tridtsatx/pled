//! Moonshot / Kimi account balance: `GET {base}/users/me/balance`.
//!
//! Response shape:
//! ```json
//! {
//!   "code": 0,
//!   "status": true,
//!   "data": {"available_balance": 49.58894, "voucher_balance": 46.58893, "cash_balance": 3.00001}
//! }
//! ```

use pled_harness_types::usage_overview::ProviderBalanceInfo;
use serde_json::Value;

use super::http::{get_json, number};
use crate::ProviderError;

#[cfg(test)]
#[path = "moonshot_tests.rs"]
mod moonshot_tests;

const HOSTS: &[&str] = &["api.moonshot.ai", "api.moonshot.cn"];

pub fn balance_url(base_url: &str) -> String {
    format!("{}/users/me/balance", base_url.trim_end_matches('/'))
}

pub fn matches_host(base_url: &str) -> bool {
    super::host_matches(base_url, HOSTS)
}

pub fn currency_for_base(base_url: &str) -> &'static str {
    if super::host_matches(base_url, &["api.moonshot.cn"]) {
        "CNY"
    } else {
        "USD"
    }
}

pub async fn fetch(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    currency: &str,
) -> Result<ProviderBalanceInfo, ProviderError> {
    let bearer = format!("Bearer {api_key}");
    let body = get_json(
        client,
        "moonshot balance",
        url,
        &[("authorization", &bearer)],
    )
    .await?;
    parse_balance(&body, currency)
}

pub fn parse_balance(body: &Value, currency: &str) -> Result<ProviderBalanceInfo, ProviderError> {
    if body.get("status").and_then(Value::as_bool) == Some(false) {
        return Err(ProviderError::Malformed(
            "moonshot balance: status=false".into(),
        ));
    }
    if let Some(code) = body.get("code").and_then(Value::as_i64)
        && code != 0
    {
        return Err(ProviderError::Malformed(format!(
            "moonshot balance: code={code}"
        )));
    }
    let data = body
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| ProviderError::Malformed("moonshot balance: missing data object".into()))?;
    let available = data
        .get("available_balance")
        .and_then(number)
        .ok_or_else(|| {
            ProviderError::Malformed("moonshot balance: missing available_balance".into())
        })?;
    let cash = data.get("cash_balance").and_then(number);
    let voucher = data.get("voucher_balance").and_then(number);
    let note = match (cash, voucher) {
        (Some(c), Some(v)) => Some(format!("cash {c:.2}, voucher {v:.2}")),
        (Some(c), None) => Some(format!("cash {c:.2}")),
        (None, Some(v)) => Some(format!("voucher {v:.2}")),
        (None, None) => None,
    };
    Ok(ProviderBalanceInfo {
        currency: currency.to_string(),
        available: Some(available),
        total: None,
        used: None,
        note,
    })
}
