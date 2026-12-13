//! Connect-RPC HTTP and trailer error mapping for Devin.

use std::time::Duration;

use crate::ProviderError;
use crate::error_body::MAX_ERROR_BODY_BYTES;
use crate::retry::{error_body_read_timeout, retry_after_from_response};

pub(crate) struct ConnectFailure {
    pub(crate) error: ProviderError,
    pub(crate) retry_after: Option<Duration>,
}

impl ConnectFailure {
    pub(crate) fn new(error: ProviderError) -> Self {
        Self {
            error,
            retry_after: None,
        }
    }
}

pub(crate) async fn read_connect_error(
    response: &mut reqwest::Response,
    status: u16,
    idle_wait: Option<Duration>,
) -> ConnectFailure {
    let retry_after = retry_after_from_response(response);
    let body = crate::error_body::read_response_body_with_limits(
        response,
        MAX_ERROR_BODY_BYTES,
        error_body_read_timeout(idle_wait),
    )
    .await;
    let redacted = crate::redact(&body);
    log::trace!("connect error body: {redacted}");
    log::warn!("connect request failed ({status}): {redacted}");
    ConnectFailure {
        error: parse_connect_error(&body, status),
        retry_after,
    }
}

#[derive(serde::Deserialize)]
struct ConnectErrorPayload {
    code: Option<String>,
    message: Option<String>,
}

/// Parse Connect RPC error response from HTTP status and response body.
pub fn parse_connect_error(body: &str, status: u16) -> ProviderError {
    if let Ok(err) = serde_json::from_str::<ConnectErrorPayload>(body)
        && let Some(code) = err.code
    {
        let message = err
            .message
            .unwrap_or_else(|| crate::error_body_message(body));
        if pled_harness_types::is_region_block(Some(status), &format!("{message} {body}")) {
            return ProviderError::RegionBlocked {
                provider: String::new(),
            };
        }
        return map_connect_error_code(&code, message, status);
    }

    if matches!(status, 400 | 413) {
        return crate::post::classify_http_error(status, body);
    }
    let message = crate::error_body_message(body);
    if pled_harness_types::is_region_block(Some(status), &format!("{message} {body}")) {
        return ProviderError::RegionBlocked {
            provider: String::new(),
        };
    }
    match status {
        401 | 403 => ProviderError::Auth(format!("{status}: {message}")),
        429 => ProviderError::RateLimited(message),
        _ => ProviderError::Http { status, message },
    }
}

/// Native Connect codes take precedence over any upstream error in the trailer.
pub(super) fn trailer_error(error: &serde_json::Value) -> ProviderError {
    let Some(code) = error.get("code").and_then(serde_json::Value::as_str) else {
        return crate::stream_error::stream_error_to_provider_error(error);
    };
    let message = error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(code);
    if crate::error_body::context_overflow([code], message) {
        return ProviderError::ContextLength(message.to_string());
    }
    connect_code(code, message.to_string(), |_| {
        crate::stream_error::stream_error_to_provider_error(error)
    })
}

/// Map Connect RPC string codes to [`ProviderError`] variants.
pub fn map_connect_error_code(code: &str, message: String, fallback_status: u16) -> ProviderError {
    if fallback_status == 451 {
        return ProviderError::RegionBlocked {
            provider: String::new(),
        };
    }
    if matches!(fallback_status, 400 | 413) && crate::error_body::context_overflow([code], &message)
    {
        return ProviderError::ContextLength(message);
    }
    connect_code(code, message, |message| {
        if pled_harness_types::is_region_block(Some(fallback_status), &message) {
            return ProviderError::RegionBlocked {
                provider: String::new(),
            };
        }
        match fallback_status {
            401 | 403 => ProviderError::Auth(message),
            429 => ProviderError::RateLimited(message),
            status => ProviderError::Http { status, message },
        }
    })
}

fn connect_code(
    code: &str,
    message: String,
    fallback: impl FnOnce(String) -> ProviderError,
) -> ProviderError {
    match code.to_ascii_lowercase().as_str() {
        "permission_denied" => {
            // Connect streaming trailers arrive on HTTP 200, so check wording
            // as if the status were 403 before treating it as an auth failure.
            if pled_harness_types::is_region_block(Some(403), &message) {
                ProviderError::RegionBlocked {
                    provider: String::new(),
                }
            } else {
                ProviderError::Auth(message)
            }
        }
        "unauthenticated" => ProviderError::Auth(message),
        "resource_exhausted" => ProviderError::RateLimited(message),
        "canceled" => ProviderError::Cancelled,
        "internal" | "data_loss" => ProviderError::Http {
            status: 500,
            message,
        },
        "unavailable" => ProviderError::Http {
            status: 503,
            message,
        },
        "deadline_exceeded" => ProviderError::Http {
            status: 504,
            message,
        },
        "invalid_argument" | "failed_precondition" | "out_of_range" => ProviderError::Http {
            status: 400,
            message,
        },
        "not_found" => ProviderError::Http {
            status: 404,
            message,
        },
        "already_exists" | "aborted" => ProviderError::Http {
            status: 409,
            message,
        },
        "unimplemented" => ProviderError::Http {
            status: 501,
            message,
        },
        _ => fallback(message),
    }
}
