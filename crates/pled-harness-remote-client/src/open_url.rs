//! The `pled://` links a desktop is asked to open (`pled open-url <url>`, or the OS handing
//! one to the app: macOS Apple Events). Only pairing links lead anywhere; the pairing code
//! inside is returned for the remote connect flow, which asks for nothing more.

use pled_harness_i18n::t;
use pled_harness_remote::pairing::{CODE_PREFIX, PairingCode};

/// Longest `pled://<kind>` a message echoes (the kind is data from a stranger's link).
const KIND_ECHO_CHARS: usize = 24;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OpenUrlError {
    #[error("{}", t!("remote-url-not-pled"))]
    NotPled,
    #[error("{}", t!("remote-url-unsupported", kind = .0))]
    Unsupported(String),
    #[error("{}", t!("remote-url-bad-pair"))]
    BadPair,
}

/// The pairing code (`pled://pair/1/<code>`) a `pled://pair/1/…` link carries. The scheme and
/// host are case-insensitive; a trailing `/`, `?query` or `#fragment` is dropped. The code is
/// checked whole (key, secret, relay address), not only its prefix; its expiry is the pairing's
/// business. The error never echoes the link: the code is a one-time secret.
pub fn pairing_code(url: &str) -> Result<String, OpenUrlError> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").ok_or(OpenUrlError::NotPled)?;
    if !scheme.eq_ignore_ascii_case("pled") {
        return Err(OpenUrlError::NotPled);
    }
    let (kind, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    if !kind.eq_ignore_ascii_case("pair") {
        return Err(OpenUrlError::Unsupported(
            kind.chars().take(KIND_ECHO_CHARS).collect(),
        ));
    }
    // `CODE_PREFIX` is `pled://pair/1/`: what follows `pled://pair` must be `/1/<body>`.
    let version_and_body = CODE_PREFIX
        .strip_prefix("pled://pair")
        .and_then(|version| path.strip_prefix(version))
        .ok_or(OpenUrlError::BadPair)?;
    let body = version_and_body
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    let code = format!("{CODE_PREFIX}{body}");
    PairingCode::parse(&code).map_err(|_| OpenUrlError::BadPair)?;
    Ok(code)
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;
