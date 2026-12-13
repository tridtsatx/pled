//! Both the QR reader and the editable field carry the host's versioned link.

use pled_harness_remote_client::{PairingCode, RemoteClientError, RemoteError, code_in};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairIssue {
    Invalid,
    Expired,
    Closed,
    Camera,
    Storage,
}

pub fn parse(input: &str, now: i64) -> Result<PairingCode, PairIssue> {
    let code = PairingCode::parse(&code_in(input)).map_err(|_| PairIssue::Invalid)?;
    if code.expired(now) {
        return Err(PairIssue::Expired);
    }
    Ok(code)
}

pub fn issue(error: &RemoteClientError) -> Option<PairIssue> {
    // The host does not distinguish an already consumed offer from a cancelled one.
    if let RemoteClientError::Remote(error) = error {
        if matches!(error, RemoteError::Refused(reason) if reason == "no pairing is open")
            || matches!(error, RemoteError::PairingRefused(reason) if reason == "the host closed the connection: wrong or expired code")
        {
            return Some(PairIssue::Closed);
        }
        if matches!(error, RemoteError::Store { .. }) {
            return Some(PairIssue::Storage);
        }
    }
    None
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod pairing_tests;
