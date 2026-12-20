//! Size- and time-capped reads of HTTP response bodies.
//!
//! `Response::text()` / `bytes()` buffer whatever the peer sends, so an endpoint
//! the user configured (or a broken gateway) can make us allocate without bound
//! or hang indefinitely. These readers stream the body chunk by chunk, stop at
//! the byte cap, and optionally enforce a total read deadline; none of them
//! trusts `Content-Length` (a declared length over the cap only fails faster).

use std::time::Duration;

use crate::ClientError;

/// Model catalogs: the largest real listings are a few hundred KiB, so 8 MiB
/// leaves wide headroom while keeping a hostile endpoint from filling memory.
pub const MAX_CATALOG_BODY_BYTES: usize = 8 * 1024 * 1024;

/// Small control-plane JSON (token exchange, usage and limits): a few KiB in practice; 1 MiB covers oversized JWTs.
pub const MAX_JSON_BODY_BYTES: usize = 1024 * 1024;

/// Bodies that only end up in an error message, which is shortened further for display.
pub const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// Failure while reading a size- and time-bounded HTTP response body.
#[derive(Debug, thiserror::Error)]
pub enum ReadBodyError {
    /// The response body exceeded the caller's byte cap.
    #[error("response body exceeds the {limit}-byte limit")]
    TooLarge { limit: usize },
    /// Reading the response body did not complete before the deadline.
    #[error("reading response body timed out after {timeout:?}")]
    TimedOut { timeout: Duration },
    /// The underlying HTTP transfer failed while reading chunks.
    #[error("failed to read the response body: {0}")]
    Read(#[source] reqwest::Error),
}

enum RawBodyError {
    TooLarge { limit: usize },
    Read(reqwest::Error),
}

async fn read_body_raw(
    response: &mut reqwest::Response,
    max: usize,
) -> Result<Vec<u8>, RawBodyError> {
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(RawBodyError::TooLarge { limit: max });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(RawBodyError::Read)? {
        // `body.len() <= max` holds, so the subtraction cannot underflow.
        if chunk.len() > max - body.len() {
            return Err(RawBodyError::TooLarge { limit: max });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The body of `response`, for callers that must parse it. Fails with
/// [`ClientError::BodyTooLarge`] once it exceeds `max` bytes, and with
/// [`ClientError::BodyRead`] when the transfer breaks.
pub async fn read_body_capped(
    response: &mut reqwest::Response,
    max: usize,
) -> Result<Vec<u8>, ClientError> {
    read_body_raw(response, max).await.map_err(|err| match err {
        RawBodyError::TooLarge { limit } => ClientError::BodyTooLarge { limit },
        RawBodyError::Read(source) => ClientError::BodyRead(source),
    })
}

/// The body of `response`, bounded by both `max_bytes` and a total `timeout`
/// deadline across all chunks. Fails with [`ReadBodyError::TooLarge`] once it
/// exceeds `max_bytes`, [`ReadBodyError::TimedOut`] if the body does not finish
/// before `timeout`, and [`ReadBodyError::Read`] when the transfer breaks.
pub async fn read_body_capped_with_timeout(
    response: &mut reqwest::Response,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Vec<u8>, ReadBodyError> {
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(ReadBodyError::TooLarge { limit: max_bytes });
    }
    if timeout.is_zero() {
        return Err(ReadBodyError::TimedOut { timeout });
    }
    match tokio::time::timeout(timeout, read_body_raw(response, max_bytes)).await {
        Ok(Ok(body)) => Ok(body),
        Ok(Err(RawBodyError::TooLarge { limit })) => Err(ReadBodyError::TooLarge { limit }),
        Ok(Err(RawBodyError::Read(source))) => Err(ReadBodyError::Read(source)),
        Err(_) => Err(ReadBodyError::TimedOut { timeout }),
    }
}

async fn read_error_chunks(
    response: &mut reqwest::Response,
    max: usize,
    body: &mut Vec<u8>,
    note: &mut Option<String>,
) {
    let declared_over = response
        .content_length()
        .is_some_and(|len| len > max as u64);
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let room = max - body.len();
                if chunk.len() > room {
                    body.extend_from_slice(&chunk[..room]);
                    *note = Some(format!("… [truncated at {max} bytes]"));
                    break;
                }
                body.extend_from_slice(&chunk);
                if body.len() == max && declared_over {
                    *note = Some(format!("… [truncated at {max} bytes]"));
                    break;
                }
            }
            Ok(None) => break,
            Err(err) => {
                *note = Some(format!("<body unreadable: {err}>"));
                break;
            }
        }
    }
}

fn format_error_text(body: &[u8], note: Option<String>) -> String {
    let mut text = String::from_utf8_lossy(body).into_owned();
    if let Some(note) = note {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&note);
    }
    text
}

/// The body of `response` as text for an error message: at most `max` bytes
/// (lossy UTF-8), with a visible marker when it was cut or could not be read.
/// Never fails, so a broken body cannot hide the HTTP status it came with.
pub async fn read_error_text(response: &mut reqwest::Response, max: usize) -> String {
    let mut body = Vec::new();
    let mut note = None;
    read_error_chunks(response, max, &mut body, &mut note).await;
    format_error_text(&body, note)
}

/// Like [`read_error_text`], enforcing a total `timeout` deadline across all
/// chunks. If the deadline expires before the body finishes, returns any
/// partial text already received followed by a visible timeout marker.
pub async fn read_error_text_with_timeout(
    response: &mut reqwest::Response,
    max_bytes: usize,
    timeout: Duration,
) -> String {
    let mut body = Vec::new();
    let mut note = None;
    if timeout.is_zero()
        || tokio::time::timeout(
            timeout,
            read_error_chunks(response, max_bytes, &mut body, &mut note),
        )
        .await
        .is_err()
    {
        note = Some(format!("… [timed out after {timeout:?}]"));
    }
    format_error_text(&body, note)
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod body_tests;
