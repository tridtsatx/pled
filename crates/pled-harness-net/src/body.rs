//! Size-capped reads of HTTP response bodies.
//!
//! `Response::text()` / `bytes()` buffer whatever the peer sends, so an endpoint
//! the user configured (or a broken gateway) can make us allocate without bound.
//! Both readers stream the body chunk by chunk and stop at the cap; neither
//! trusts `Content-Length` (a declared length over the cap only fails faster).

use crate::ClientError;

/// Model catalogs: the largest real listings are a few hundred KiB, so 8 MiB
/// leaves wide headroom while keeping a hostile endpoint from filling memory.
pub const MAX_CATALOG_BODY_BYTES: usize = 8 * 1024 * 1024;

/// Small control-plane JSON (token exchange, usage and limits): a few KiB in practice; 1 MiB covers oversized JWTs.
pub const MAX_JSON_BODY_BYTES: usize = 1024 * 1024;

/// Bodies that only end up in an error message, which is shortened further for display.
pub const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// The body of `response`, for callers that must parse it. Fails with
/// [`ClientError::BodyTooLarge`] once it exceeds `max` bytes, and with
/// [`ClientError::BodyRead`] when the transfer breaks.
pub async fn read_body_capped(
    response: &mut reqwest::Response,
    max: usize,
) -> Result<Vec<u8>, ClientError> {
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(ClientError::BodyTooLarge { limit: max });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(ClientError::BodyRead)? {
        // `body.len() <= max` holds, so the subtraction cannot underflow.
        if chunk.len() > max - body.len() {
            return Err(ClientError::BodyTooLarge { limit: max });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The body of `response` as text for an error message: at most `max` bytes
/// (lossy UTF-8), with a visible marker when it was cut or could not be read.
/// Never fails, so a broken body cannot hide the HTTP status it came with.
pub async fn read_error_text(response: &mut reqwest::Response, max: usize) -> String {
    let mut body = Vec::new();
    let mut note = None;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let room = max - body.len();
                if chunk.len() > room {
                    body.extend_from_slice(&chunk[..room]);
                    note = Some(format!("… [truncated at {max} bytes]"));
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(err) => {
                note = Some(format!("<body unreadable: {err}>"));
                break;
            }
        }
    }
    let mut text = String::from_utf8_lossy(&body).into_owned();
    if let Some(note) = note {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&note);
    }
    text
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod body_tests;
