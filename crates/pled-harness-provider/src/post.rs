//! One HTTP POST per attempt with the connection-level retry loop, bounded
//! error-body reads and status classification shared by every HTTP transport.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use pled_harness_types::Effort;

use crate::error_body::MAX_ERROR_BODY_BYTES;
use crate::governor::{GovernorPermit, ProviderGovernor};
use crate::retry::{
    RetryBudget, error_body_read_timeout, note_failure, retry_after_from_response, retry_delay,
};
use crate::timeouts::StreamWaits;
use crate::{ProviderError, ResponseStage};

#[cfg(test)]
#[path = "post_tests.rs"]
mod post_tests;

struct OpenFailure {
    error: ProviderError,
    retry_after: Option<Duration>,
}

pub(crate) struct HttpPost<'a> {
    pub label: &'static str,
    pub client: &'a pled_harness_net::HttpClient,
    pub url: &'a str,
    pub api_key: Option<&'a str>,
    pub headers: &'a [(String, String)],
    pub body: &'a Bytes,
    pub stream_idle_secs: u64,
    pub effort: Effort,
    pub backoff_base: Duration,
    /// A transport's own reading of a refused status and body; defaults to [`classify_http_error`].
    pub classify: Option<fn(u16, &str) -> ProviderError>,
}

impl HttpPost<'_> {
    fn request(&self) -> reqwest::RequestBuilder {
        let mut request = self.client.post(self.url).body(self.body.clone());
        let has_content_type = self
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        if !has_content_type {
            request = request.header("Content-Type", "application/json");
        }
        if let Some(key) = self.api_key
            && !key.is_empty()
        {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        for (name, value) in self.headers {
            request = request.header(name, value);
        }
        request
    }
}

pub(crate) async fn post_with_retries(
    post: &HttpPost<'_>,
    governor: &Arc<ProviderGovernor>,
    budget: &mut RetryBudget,
) -> Result<(reqwest::Response, GovernorPermit), ProviderError> {
    let queued_bytes = post.body.len() as u64;
    loop {
        let permit = budget.admit(governor, queued_bytes).await?;
        match post_once(post).await {
            Ok(response) => return Ok((response, permit)),
            Err(failure) => {
                let delay = retry_delay(post.backoff_base, budget.used, failure.retry_after);
                // Before the slot is released: the waiter it goes to then sees the
                // cooldown (and the shrunk limit) instead of firing into the same 429.
                let cooldown = note_failure(governor, &failure.error, failure.retry_after, delay);
                drop(permit);
                if failure.error.is_retryable() && budget.reserve() {
                    budget
                        .back_off_for(&failure.error, delay, governor, cooldown)
                        .await;
                    continue;
                }
                return Err(failure.error);
            }
        }
    }
}

async fn post_once(post: &HttpPost<'_>) -> Result<reqwest::Response, OpenFailure> {
    // Bound the wait for response headers: `RESPONSE_HEADERS_TIMEOUT_SECS` at
    // most (and the idle budget when that is shorter); `stream_idle_secs == 0`
    // leaves it unbounded.
    let waits = StreamWaits::new(post.stream_idle_secs, post.effort);
    let header_wait = waits.map(|w| Duration::from_secs(w.headers_secs));
    let url = crate::redact(post.url);

    let send_result = match waits {
        Some(waits) => {
            let wait = Duration::from_secs(waits.headers_secs);
            match tokio::time::timeout(wait, post.request().send()).await {
                Ok(result) => result,
                Err(_) => {
                    let secs = waits.headers_secs;
                    log::warn!(
                        "{label} request to {url}: no response headers within {secs}s",
                        label = post.label
                    );
                    return Err(OpenFailure {
                        error: ProviderError::NoResponse {
                            provider: String::new(),
                            stage: ResponseStage::Headers,
                            secs,
                        },
                        retry_after: None,
                    });
                }
            }
        }
        None => post.request().send().await,
    };

    match send_result {
        Ok(mut response) => {
            let status = response.status();
            if status.is_success() {
                return Ok(response);
            }

            let status_u16 = status.as_u16();
            let retry_after = retry_after_from_response(&response);
            let text = crate::error_body::read_response_body_with_limits(
                &mut response,
                MAX_ERROR_BODY_BYTES,
                error_body_read_timeout(header_wait),
            )
            .await;
            let redacted_body = crate::redact(&text);
            log::trace!("{label} response body: {redacted_body}", label = post.label);
            log::warn!(
                "{label} request to {url} failed ({status_u16}): {redacted_body}",
                label = post.label
            );

            let classify = post.classify.unwrap_or(classify_http_error);
            let error = classify(status_u16, &text);
            Err(OpenFailure { error, retry_after })
        }
        Err(error) => {
            note_transport_error(&error);
            let message = error.to_string();
            log::warn!(
                "{label} request transport error: {redacted}",
                label = post.label,
                redacted = crate::redact(&message)
            );
            Err(OpenFailure {
                error: ProviderError::Transport(message),
                retry_after: None,
            })
        }
    }
}

/// A connection that could not be made, or timed out, may mean the resolver
/// pick went stale: pled-harness-net re-measures (debounced there).
pub(crate) fn note_transport_error(error: &reqwest::Error) {
    if error.is_connect() || error.is_timeout() {
        pled_harness_net::note_network_error();
    }
}

/// A geo block carries no provider name here; the transport's owner fills it in
/// ([`ProviderError::named`]).
pub(crate) fn classify_http_error(status: u16, body: &str) -> ProviderError {
    let (parsed, message) = crate::error_body::parse_body(body);
    if pled_harness_types::is_region_block(Some(status), &format!("{message} {body}")) {
        return ProviderError::RegionBlocked {
            provider: String::new(),
        };
    }
    if matches!(status, 400 | 413) {
        let error = parsed
            .as_ref()
            .map(|value| value.get("error").unwrap_or(value));
        let names = ["code", "type", "status"]
            .into_iter()
            .filter_map(|key| error?.get(key)?.as_str())
            .chain(
                error
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.contains(char::is_whitespace)),
            );
        if crate::error_body::context_overflow(names, &message) {
            return ProviderError::ContextLength(message);
        }
    }
    match status {
        401 | 403 => ProviderError::Auth(format!("{status}: {message}")),
        429 => {
            let spent = parsed
                .as_ref()
                .and_then(|value| spent_quota_kind(value.get("error")?));
            match spent {
                Some(kind) => ProviderError::UsageLimit {
                    // `error_body_message` prefixes the kind; the server's text reads better alone.
                    message: message
                        .strip_prefix(&format!("{kind}: "))
                        .map(str::to_string)
                        .unwrap_or(message),
                    resets_at: None,
                },
                None => ProviderError::RateLimited(message),
            }
        }
        529 => ProviderError::RateLimited(format!("overloaded: {message}")),
        _ => ProviderError::Http { status, message },
    }
}

/// 429 kinds (`error.type`, or `error.code`) that mean the plan's allowance is
/// spent, not that requests come too fast: OpenAI's `insufficient_quota`, which
/// OpenAI-compatible plans reuse (the Qwen Token Plan's monthly quota resets
/// weeks later), OpenCode Zen's free-tier `FreeUsageLimitError` and the OpenCode Go
/// plan's `GoUsageLimitError` (5-hour, weekly or monthly window). None of them
/// lifts within a retry window, so they are terminal ([`ProviderError::UsageLimit`]
/// without a reset time) instead of a retry loop.
const SPENT_QUOTA_KINDS: [&str; 3] = [
    "insufficient_quota",
    "FreeUsageLimitError",
    "GoUsageLimitError",
];

/// The spent-quota kind an `error` object carries, if any (HTTP bodies and
/// in-stream errors alike).
pub(crate) fn spent_quota_kind(error: &serde_json::Value) -> Option<&'static str> {
    ["type", "code"]
        .into_iter()
        .filter_map(|key| error.get(key)?.as_str())
        .find_map(|kind| SPENT_QUOTA_KINDS.into_iter().find(|spent| *spent == kind))
}
