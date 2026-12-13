//! Terminal and retryable handshake errors.

use super::*;

#[test]
fn malformed_and_rejected_reconnect_handshakes_are_terminal() {
    let json = serde_json::from_str::<ServerMessage>("not-json").unwrap_err();
    assert!(is_terminal_handshake_error(&HandshakeError::Json(json)));
    assert!(is_terminal_handshake_error(&HandshakeError::Daemon(
        "rejected".into()
    )));
    assert!(is_terminal_handshake_error(&HandshakeError::Unexpected));
    assert!(!is_terminal_handshake_error(&HandshakeError::Timeout));
    assert!(!is_terminal_handshake_error(&HandshakeError::Closed));
}
