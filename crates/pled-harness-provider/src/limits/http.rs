//! The one GET every usage endpoint shares: bounded wait, status and body
//! mapped onto [`ProviderError`], the key never in a message.

use std::time::Duration;

use serde_json::Value;

use crate::ProviderError;

/// The whole fetch, headers and body: a usage read is never worth a long wait.
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// `GET url` with `headers` and the JSON body of a 200 reply. `label` names the
/// endpoint in errors (`"opencode go usage"`).
pub(super) async fn get_json(
    client: &reqwest::Client,
    label: &str,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<Value, ProviderError> {
    let mut request = client
        .get(url)
        .header("accept", "application/json")
        .timeout(FETCH_TIMEOUT);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut response = request
        .send()
        .await
        .map_err(|e| ProviderError::Transport(format!("{label}: {e}")))?;
    let status = response.status().as_u16();
    if status != 200 {
        let body = crate::error_body::read_error_body(&mut response).await;
        let message = crate::error_body_message(&crate::redact(&body));
        return Err(match status {
            401 | 403 => ProviderError::Auth(format!("{label}: {message}")),
            _ => ProviderError::Http { status, message },
        });
    }
    let body =
        pled_harness_net::read_body_capped(&mut response, pled_harness_net::MAX_JSON_BODY_BYTES)
            .await
            .map_err(|e| ProviderError::Malformed(format!("{label} body: {e}")))?;
    serde_json::from_slice(&body)
        .map_err(|e| ProviderError::Malformed(format!("{label} body: {e}")))
}

/// A number the endpoint may print as a JSON number or a numeric string.
pub(super) fn number(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse().ok()?,
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => return None,
    };
    n.is_finite().then_some(n)
}

/// Unix seconds of an epoch stamp in seconds or milliseconds, or of an RFC 3339
/// string.
pub(super) fn epoch_secs(value: &Value) -> Option<i64> {
    match value {
        Value::String(text) => chrono::DateTime::parse_from_rfc3339(text.trim())
            .map(|dt| dt.timestamp())
            .ok()
            .filter(|&ts| ts > 0)
            .or_else(|| epoch_secs_of(number(value)?)),
        Value::Number(n) => epoch_secs_of(n.as_f64()?),
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
    }
}

fn epoch_secs_of(raw: f64) -> Option<i64> {
    (raw.is_finite() && raw > 0.0).then(|| if raw > 1e11 { raw / 1000.0 } else { raw } as i64)
}

/// `used / limit` as a `0..=1` ratio; `None` for a missing or empty limit.
pub(super) fn ratio(used: f64, limit: f64) -> Option<f64> {
    (limit > 0.0 && used >= 0.0).then(|| (used / limit).min(1.0))
}
