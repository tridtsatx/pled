use super::*;

#[test]
fn validate_oauth_url_accepts_https_and_loopback_http() {
    assert!(validate_oauth_url("https://auth.example.com/oauth/authorize").is_ok());
    assert!(validate_oauth_url("http://127.0.0.1:8080/token").is_ok());
    assert!(validate_oauth_url("http://localhost:3000/mcp").is_ok());
    assert!(validate_oauth_url("http://[::1]:9000/callback").is_ok());
}

#[test]
fn validate_oauth_url_rejects_insecure_remote_and_unsafe_urls() {
    assert!(validate_oauth_url("http://example.com/oauth").is_err());
    assert!(validate_oauth_url("http://192.168.1.10/oauth").is_err());
    assert!(validate_oauth_url("ftp://example.com/oauth").is_err());
    assert!(validate_oauth_url("javascript:alert(1)").is_err());
    assert!(validate_oauth_url("https://user:pass@example.com/oauth").is_err());
    assert!(validate_oauth_url("https://example.com/oauth#frag").is_err());
    assert!(validate_oauth_url("   ").is_err());
}

#[test]
fn parse_www_authenticate_extracts_bearer_params() {
    let hdr = r#"Bearer realm="mcp", resource_metadata="https://api.example.com/.well-known/oauth-protected-resource/mcp", scope="read write", error="invalid_token", error_description="token \"expired\"""#;
    let parsed = parse_www_authenticate(hdr);
    assert_eq!(
        parsed.resource_metadata.as_deref(),
        Some("https://api.example.com/.well-known/oauth-protected-resource/mcp")
    );
    assert_eq!(parsed.scope.as_deref(), Some("read write"));
    assert_eq!(parsed.error.as_deref(), Some("invalid_token"));
    assert_eq!(
        parsed.error_description.as_deref(),
        Some("token \"expired\"")
    );
}

#[test]
fn parse_www_authenticate_handles_utf8_in_quoted_value() {
    let hdr = r#"Bearer error_description="café \"ok\"""#;
    let parsed = parse_www_authenticate(hdr);
    assert_eq!(parsed.error_description.as_deref(), Some("café \"ok\""));
}

#[test]
fn parse_www_authenticate_handles_multiple_schemes() {
    let hdr = r#"Basic realm="other", Bearer resource_metadata="http://127.0.0.1:9999/meta""#;
    let parsed = parse_www_authenticate(hdr);
    assert_eq!(
        parsed.resource_metadata.as_deref(),
        Some("http://127.0.0.1:9999/meta")
    );
    assert_eq!(parsed.scope, None);
}

#[test]
fn well_known_urls_follow_rfc9728_and_rfc8414() {
    let mcp_url = Url::parse("https://api.example.com/v1/mcp").expect("url");
    assert_eq!(
        protected_resource_well_known_urls(&mcp_url),
        vec![
            "https://api.example.com/.well-known/oauth-protected-resource/v1/mcp",
            "https://api.example.com/.well-known/oauth-protected-resource",
        ]
    );

    let root_url = Url::parse("https://api.example.com/").expect("url");
    assert_eq!(
        protected_resource_well_known_urls(&root_url),
        vec!["https://api.example.com/.well-known/oauth-protected-resource"]
    );

    let issuer = Url::parse("https://auth.example.com/tenant").expect("url");
    assert_eq!(
        authorization_server_well_known_urls(&issuer),
        vec![
            "https://auth.example.com/.well-known/oauth-authorization-server/tenant",
            "https://auth.example.com/.well-known/openid-configuration/tenant",
            "https://auth.example.com/tenant/.well-known/openid-configuration",
        ]
    );
}
