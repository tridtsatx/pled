//! Provider failures delivered inside a successful streaming HTTP response.

use std::time::Duration;

use serde_json::Value;

use crate::ProviderError;
use crate::retry::RetryAfterSignal;

pub(crate) const MAX_STREAM_ERROR_TEXT_BYTES: usize = 2000;

fn error_object(event: &Value) -> &Value {
    event
        .get("error")
        .filter(|e| !e.is_null())
        .or_else(|| event.pointer("/response/error"))
        .unwrap_or(event)
}

/// Classify a bare error, an `error` event or a Responses `response.failed` event.
pub fn stream_error_to_provider_error(event: &Value) -> ProviderError {
    let error = error_object(event);
    let field = |key: &str| {
        error
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let code = field("code");
    let kind =
        field("type").filter(|s| !matches!(*s, "error" | "response.failed" | "response.error"));
    let status = ["code", "status", "status_code"]
        .into_iter()
        .find_map(|key| {
            let value = error.get(key)?;
            value
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .or_else(|| field(key)?.parse().ok())
        });
    let message = field("message")
        .or_else(|| error.as_str())
        .or_else(|| event.get("message").and_then(Value::as_str))
        .filter(|m| !m.is_empty())
        .or(code)
        .or(kind)
        .or_else(|| field("status"))
        .unwrap_or_default();
    let message = error_text(message, error.pointer("/metadata/raw"));
    let resets_at = error.get("resets_at").and_then(Value::as_i64);
    if crate::post::spent_quota_kind(error).is_some() {
        return ProviderError::UsageLimit { message, resets_at };
    }
    if status.is_none_or(|s| matches!(s, 200 | 400 | 413))
        && crate::error_body::context_overflow(
            [code, kind, field("status")].into_iter().flatten(),
            &message,
        )
    {
        return ProviderError::ContextLength(message);
    }
    // A specific refusal can ride a generic 400/403/429 or invalid_request_error.
    for name in [code, kind, field("status")].into_iter().flatten() {
        return match name.to_ascii_lowercase().as_str() {
            "usage_limit_reached"
            | "usage_not_included"
            | "quota_exceeded"
            | "insufficient_quota"
            | "billing_hard_limit_reached" => ProviderError::UsageLimit { message, resets_at },
            "cyber_policy"
            | "bio_policy"
            | "misalignment_policy_violation"
            | "content_filter"
            | "content_filtered"
            | "content_policy_violation"
            | "content_filter_error" => ProviderError::ContentPolicy(message),
            _ if status.is_some() => continue,
            "server_is_overloaded"
            | "server_overloaded"
            | "overloaded"
            | "overloaded_error"
            | "slow_down"
            | "rate_limit"
            | "rate_limit_error"
            | "rate_limit_exceeded"
            | "too_many_requests"
            | "resource_exhausted" => ProviderError::RateLimited(message),
            "server_error"
            | "internal"
            | "internal_error"
            | "internal_server_error"
            | "api_error" => ProviderError::Http {
                status: 500,
                message,
            },
            "bad_gateway" => ProviderError::Http {
                status: 502,
                message,
            },
            "service_unavailable" | "unavailable" => ProviderError::Http {
                status: 503,
                message,
            },
            "gateway_timeout" | "deadline_exceeded" => ProviderError::Http {
                status: 504,
                message,
            },
            "invalid_prompt" | "invalid_request_error" | "invalid_argument" => {
                ProviderError::Http {
                    status: 400,
                    message,
                }
            }
            "invalid_api_key"
            | "authentication_error"
            | "unauthenticated"
            | "unauthorized"
            | "permission_denied"
            | "permission_error"
            | "invalid_auth"
            | "auth_error"
            | "invalid_authentication" => auth_or_region(None, message),
            _ => continue,
        };
    }
    if let Some(status) = status {
        return match status {
            401 | 403 | 451 => auth_or_region(Some(status), message),
            429 | 529 => ProviderError::RateLimited(message),
            400..=599 => ProviderError::Http { status, message },
            _ => ProviderError::Malformed(message),
        };
    }
    if pled_harness_types::is_region_block(None, &message) {
        return ProviderError::RegionBlocked {
            provider: String::new(),
        };
    }
    let lower = message.to_ascii_lowercase();
    if lower.contains("flagged for possible cybersecurity risk")
        || lower.contains("content policy")
        || lower.contains("content filter")
    {
        ProviderError::ContentPolicy(message)
    } else if lower.contains("unauthorized") || lower.contains("authentication") {
        ProviderError::Auth(message)
    } else if lower.contains("overloaded")
        || lower.contains("slow down")
        || lower.contains("rate limit")
        || lower.contains("too many requests")
    {
        ProviderError::RateLimited(message)
    } else if lower.contains("internal server error") {
        ProviderError::Http {
            status: 500,
            message,
        }
    } else if lower.contains("service unavailable") {
        ProviderError::Http {
            status: 503,
            message,
        }
    } else if message.is_empty() {
        ProviderError::Malformed(message)
    } else {
        ProviderError::Rejected(message)
    }
}

fn auth_or_region(status: Option<u16>, message: String) -> ProviderError {
    if pled_harness_types::is_region_block(status, &message) {
        ProviderError::RegionBlocked {
            provider: String::new(),
        }
    } else if let Some(status) = status {
        ProviderError::Auth(format!("{status}: {message}"))
    } else {
        ProviderError::Auth(message)
    }
}

// A gateway's metadata.raw may be the only useful upstream diagnostic.
fn error_text(message: &str, raw: Option<&Value>) -> String {
    let mut text = message[..message.floor_char_boundary(MAX_STREAM_ERROR_TEXT_BYTES)].to_string();
    if text.len() < message.len() {
        text.push('…');
        return text;
    }
    let serialized;
    let detail = match raw {
        Some(Value::String(raw)) => raw.trim(),
        Some(other @ (Value::Object(_) | Value::Array(_))) => {
            serialized = other.to_string();
            &serialized
        }
        _ => return text,
    };
    if !detail.is_empty() && detail != message {
        if !message.is_empty() {
            if text.len() + 2 >= MAX_STREAM_ERROR_TEXT_BYTES {
                text.push('…');
                return text;
            }
            text.push_str(": ");
        }
        let room = MAX_STREAM_ERROR_TEXT_BYTES.saturating_sub(text.len());
        let end = detail.floor_char_boundary(room);
        text.push_str(&detail[..end]);
        if end < detail.len() {
            text.push('…');
        }
    }
    text
}

pub(crate) fn retry_after_from_error(event: &Value) -> Option<Duration> {
    let error = error_object(event);
    let metadata = error.get("metadata");
    let direct = error
        .get("retry_after")
        .or_else(|| error.get("retryAfter"))
        .or_else(|| metadata.and_then(|value| value.get("retry_after")))
        .or_else(|| metadata.and_then(|value| value.get("retryAfter")));
    if let Some(delay) = direct.and_then(crate::retry::retry_after_value) {
        return Some(delay);
    }

    let headers = error
        .get("response_headers")
        .or_else(|| error.get("responseHeaders"))
        .or_else(|| metadata.and_then(|value| value.get("response_headers")))
        .or_else(|| metadata.and_then(|value| value.get("responseHeaders")))?
        .as_object()?;
    headers
        .iter()
        .find(|(name, _)| name.as_str().eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, value)| crate::retry::retry_after_value(value))
}

/// Only failures need a second parse on the typed chat-completions path.
pub(crate) fn finish_chat_error(
    err: ProviderError,
    payload: &str,
    retry_after: &RetryAfterSignal,
) -> ProviderError {
    match err {
        ProviderError::Malformed(msg) if msg.starts_with("invalid SSE JSON") => {
            ProviderError::Malformed(format!("{msg}: {}", crate::error_body_message(payload)))
        }
        other => {
            if other.is_retryable()
                && let Ok(json) = serde_json::from_str::<Value>(payload)
                && let Some(delay) = retry_after_from_error(&json)
            {
                retry_after.set(delay);
            }
            other
        }
    }
}
