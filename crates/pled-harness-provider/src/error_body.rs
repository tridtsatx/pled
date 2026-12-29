//! Human-readable extraction of provider error response bodies.
//!
//! Providers report HTTP failures as JSON in a few shapes (`{"error":{"message":..,
//! "type":..}}` for Anthropic/OpenAI, `{"message":..}`, `{"error":".."}`), while
//! proxies and gateways answer with plain text or HTML pages. [`ProviderError`]
//! messages reach the chat UI, so raw JSON must not leak: this module distils a
//! body into one bounded, readable line. The untouched body still goes to
//! `log::warn!`/`log::trace!` at the call sites (through [`crate::redact`]).

use std::time::Duration;

use serde_json::Value;

#[cfg(test)]
#[path = "error_body_tests.rs"]
mod error_body_tests;

/// Cap for the surfaced text — everything that can reach the chat UI or the model
/// context is bounded (spec §6.4).
const MAX_ERROR_BODY_CHARS: usize = 300;
pub(crate) const MAX_ERROR_BODY_BYTES: usize = pled_harness_net::MAX_ERROR_BODY_BYTES;
pub(crate) const ERROR_BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Total deadline for reading a `/models` catalog response body.
pub(crate) const CATALOG_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Distil an HTTP error response body into a short human-readable message.
///
/// JSON bodies are unpacked — `error.message` (prefixed by `error.type`, or
/// `error.code` for Codex/Connect-style payloads), top-level `message`, `error`
/// as a bare string (detailed by `error_description`), `detail`,
/// `error.description`. A non-string leaf (e.g. `error.message` being an object)
/// is skipped, not serialized. Anything unrecognised — plain text, HTML pages,
/// non-object JSON — is returned trimmed and capped at [`MAX_ERROR_BODY_CHARS`]
/// on a char boundary.
pub fn error_body_message(body: &str) -> String {
    parse_body(body).1
}

/// Keep the structured fields for classification: `error.type` can hide a more
/// specific `error.code` in the display text.
pub(crate) fn parse_body(body: &str) -> (Option<Value>, String) {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return (None, "(empty response body)".to_string());
    }
    let parsed = serde_json::from_str::<Value>(trimmed).ok();
    let extracted = parsed.as_ref().and_then(extract_message);
    let fallback = if matches!(&parsed, Some(Value::Object(m)) if m.is_empty()) {
        "(empty JSON error body)"
    } else {
        trimmed
    };
    let message = truncate_chars(
        extracted.as_deref().unwrap_or(fallback),
        MAX_ERROR_BODY_CHARS,
    );
    (parsed, message)
}

/// OpenAI and Anthropic have specific codes. Some compatible servers,
/// Gemini and Connect send only a generic invalid argument: fall back to
/// input-specific wording, never a bare 413, output limit or quota error.
pub(crate) fn context_overflow<'a>(
    names: impl IntoIterator<Item = &'a str>,
    message: &str,
) -> bool {
    let mut generic = true;
    for name in names {
        match name.trim().to_ascii_lowercase().as_str() {
            "context_length_exceeded" | "context_window_exceeded" | "request_too_large" => {
                return true;
            }
            ""
            | "400"
            | "413"
            | "error"
            | "unknown"
            | "bad_request"
            | "invalid_request"
            | "invalid_request_error"
            | "invalid_prompt"
            | "invalid_argument"
            | "failed_precondition"
            | "out_of_range"
            | "resource_exhausted" => {}
            _ => generic = false,
        }
    }
    if !generic {
        return false;
    }
    let lower = message.to_ascii_lowercase();
    lower.contains("maximum context length")
        || lower.contains("context length exceeded")
        || lower.contains("context window exceeded")
        || lower.contains("exceeds the context window")
        || lower.contains("prompt is too long")
        || lower.contains("prompt too long")
        || lower.contains("input is too long")
        || lower.contains("too many input tokens")
        || lower.contains("exceeds the model's context window")
        || (lower.contains("input token count") && lower.contains("exceeds the maximum"))
}

/// Pull a message string out of a parsed body; `None` when the shape is unknown.
fn extract_message(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => extract_from_object(map),
        // A bare JSON string *is* the message; other scalars and arrays follow no
        // convention we know, so the caller falls back to the capped raw body.
        Value::String(s) => {
            let s = s.trim();
            (!s.is_empty()).then(|| s.to_string())
        }
        _ => None,
    }
}

fn extract_from_object(map: &serde_json::Map<String, Value>) -> Option<String> {
    // `error.message` — the Anthropic/OpenAI shape. `error.type` (or `error.code`
    // where no `type` exists) prefixes it when it carries extra information.
    if let Some(Value::Object(err)) = map.get("error")
        && let Some(msg) = non_empty_str(err.get("message"))
    {
        let kind = non_empty_str(err.get("type")).or_else(|| non_empty_str(err.get("code")));
        return Some(match kind {
            Some(kind) if kind != msg => format!("{kind}: {msg}"),
            _ => msg.to_string(),
        });
    }

    if let Some(msg) = non_empty_str(map.get("message")) {
        return Some(msg.to_string());
    }

    // `error` as a bare string (OAuth-style), detailed by `error_description`.
    if let Some(msg) = non_empty_str(map.get("error")) {
        let detail = non_empty_str(map.get("error_description"));
        return Some(match detail {
            Some(detail) if detail != msg => format!("{msg}: {detail}"),
            _ => msg.to_string(),
        });
    }

    if let Some(msg) = non_empty_str(map.get("detail")) {
        return Some(msg.to_string());
    }

    if let Some(Value::Object(err)) = map.get("error")
        && let Some(msg) = non_empty_str(err.get("description"))
    {
        return Some(msg.to_string());
    }

    non_empty_str(map.get("error_description")).map(str::to_string)
}

/// `value` as a trimmed string, `None` when absent, not a string, or blank.
fn non_empty_str(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Error body for a request with no idle budget of its own (catalogs, auth):
/// capped in size and in time so a broken endpoint cannot stream forever.
pub(crate) async fn read_error_body(response: &mut reqwest::Response) -> String {
    read_response_body_with_limits(response, MAX_ERROR_BODY_BYTES, ERROR_BODY_READ_TIMEOUT).await
}

/// A successful `/models` body as text, bounded by [`MAX_CATALOG_BODY_BYTES`]
/// and [`CATALOG_READ_TIMEOUT`]: the endpoint is the user's own, so an
/// oversized, stalled, or broken body is an error, not an empty catalog.
///
/// [`MAX_CATALOG_BODY_BYTES`]: pled_harness_net::MAX_CATALOG_BODY_BYTES
pub(crate) async fn read_catalog_body(
    response: &mut reqwest::Response,
) -> Result<String, crate::ProviderError> {
    read_catalog_body_with_timeout(response, CATALOG_READ_TIMEOUT).await
}

pub(crate) async fn read_json_body(
    response: &mut reqwest::Response,
) -> Result<String, crate::ProviderError> {
    use pled_harness_net::ReadBodyError;
    match pled_harness_net::read_body_capped_with_timeout(
        response,
        pled_harness_net::MAX_JSON_BODY_BYTES,
        Duration::from_secs(15),
    )
    .await
    {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(err @ ReadBodyError::TooLarge { .. }) => {
            Err(crate::ProviderError::Malformed(err.to_string()))
        }
        Err(err @ (ReadBodyError::TimedOut { .. } | ReadBodyError::Read(_))) => {
            Err(crate::ProviderError::Transport(err.to_string()))
        }
    }
}

pub(crate) async fn read_catalog_body_with_timeout(
    response: &mut reqwest::Response,
    timeout: Duration,
) -> Result<String, crate::ProviderError> {
    use pled_harness_net::ReadBodyError;
    match pled_harness_net::read_body_capped_with_timeout(
        response,
        pled_harness_net::MAX_CATALOG_BODY_BYTES,
        timeout,
    )
    .await
    {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(err @ ReadBodyError::TooLarge { .. }) => {
            Err(crate::ProviderError::Malformed(err.to_string()))
        }
        Err(err @ (ReadBodyError::TimedOut { .. } | ReadBodyError::Read(_))) => {
            Err(crate::ProviderError::Transport(err.to_string()))
        }
    }
}

pub(crate) async fn read_response_body_with_limits(
    response: &mut reqwest::Response,
    max_bytes: usize,
    read_timeout: Duration,
) -> String {
    let text =
        pled_harness_net::read_error_text_with_timeout(response, max_bytes, read_timeout).await;
    truncate_bytes(&text, max_bytes)
}

fn truncate_bytes(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    input[..end].to_string()
}

/// Truncate to `max_chars` on a char boundary, appending `…` when truncated.
fn truncate_chars(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &input[..end]),
        None => input.to_string(),
    }
}
