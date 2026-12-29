use super::*;

#[test]
fn token_account_roundtrip() {
    let token = StoredOAuthToken {
        access: "acc-123".to_string(),
        refresh: Some("ref-456".to_string()),
        expires_at: Some(1_900_000_000),
        meta: StoredOAuthMeta {
            token_url: "https://auth.example.com/token".to_string(),
            client_id: "cid".to_string(),
            client_secret: Some("csec".to_string()),
            token_endpoint_auth_method: Some("client_secret_post".to_string()),
            resource: Some("https://api.example.com/mcp".to_string()),
            resource_metadata: Some(
                "https://api.example.com/.well-known/oauth-protected-resource".to_string(),
            ),
            issuer: Some("https://auth.example.com".to_string()),
            scopes: vec!["read".to_string()],
        },
    };

    let account = account_from_token("default", &token).expect("account");
    let decoded = token_from_account(&account).expect("decoded");
    assert_eq!(decoded, token);
}

#[test]
fn token_needs_refresh_respects_window_and_ms_timestamps() {
    let now = 1_700_000_000;
    assert!(!token_needs_refresh(None, now));
    assert!(!token_needs_refresh(Some(now + 120), now));
    assert!(token_needs_refresh(Some(now + 60), now));
    assert!(token_needs_refresh(Some(now - 10), now));
    assert!(token_needs_refresh(Some((now + 30) * 1000), now));
    assert!(!token_needs_refresh(Some((now + 300) * 1000), now));
}

#[test]
fn terminal_refresh_error_detection() {
    assert!(is_terminal_refresh_error(
        Some(StatusCode::BAD_REQUEST),
        r#"{"error":"invalid_grant"}"#
    ));
    assert!(is_terminal_refresh_error(
        Some(StatusCode::UNAUTHORIZED),
        "nope"
    ));
    assert!(!is_terminal_refresh_error(
        Some(StatusCode::INTERNAL_SERVER_ERROR),
        "temporary outage"
    ));
}
