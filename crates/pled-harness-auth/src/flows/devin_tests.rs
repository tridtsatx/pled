use super::*;
use std::collections::HashMap;

fn encode_test_field(buf: &mut Vec<u8>, field_no: u32, wire_type: u8, payload: &[u8]) {
    let tag = (u64::from(field_no) << 3) | u64::from(wire_type);
    encode_varint(tag, buf);
    if wire_type == 2 {
        encode_varint(payload.len() as u64, buf);
    }
    buf.extend_from_slice(payload);
}

#[test]
fn test_authorize_url_matches_devin_cli() {
    let redirect_uri = "http://127.0.0.1:40435/callback";
    let challenge = "devin_challenge_hash_abc";
    let state = "550e8400-e29b-41d4-a716-446655440000";

    let url_str = build_authorize_url(redirect_uri, challenge, state);
    // Same query, same order as `devin auth login` 3000.16.16.
    assert_eq!(
        url_str,
        "https://app.devin.ai/auth/cli/continue?redirect_uri=http%3A%2F%2F127.0.0.1%3A40435%2Fcallback\
&state=550e8400-e29b-41d4-a716-446655440000&prompt=select_account\
&code_challenge=devin_challenge_hash_abc&code_challenge_method=S256&cli_pkce_marker=1"
    );

    let parsed = url::Url::parse(&url_str).expect("parse authorize url");
    let params: HashMap<String, String> = parsed
        .query_pairs()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    assert_eq!(
        params.get("redirect_uri").map(String::as_str),
        Some(redirect_uri)
    );
    assert_eq!(
        params.get("prompt").map(String::as_str),
        Some("select_account")
    );
    assert_eq!(params.len(), 6);
}

#[test]
fn test_session_token_account_prefixes_the_token() {
    let account = session_token_account("devin-1", r#"{"token":" tok-123 ","user_id":"u"}"#)
        .expect("token response");
    assert_eq!(account.access, "devin-session-token$tok-123");
    assert_eq!(account.kind, "oauth");
    assert_eq!(
        account.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some(DEFAULT_API_SERVER_URL)
    );
}

#[test]
fn test_session_token_account_without_token_names_fields_not_values() {
    let err = session_token_account("devin-1", r#"{"access":"secret-value","user":"x"}"#)
        .expect_err("no token field");
    let msg = format!("{err}");
    assert!(msg.contains("access") && msg.contains("user"), "{msg}");
    assert!(!msg.contains("secret-value"), "credential leaked: {msg}");
}

fn local_test_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("build local test client")
}

#[tokio::test]
async fn test_devin_code_exchange_against_mock_server() {
    let (port, handle) = crate::flows::test_support::mock_binary_server(
        200,
        "OK",
        "application/json",
        br#"{"token":"live-session"}"#,
    )
    .await;
    let url = format!("http://127.0.0.1:{port}/auth/cli/token");

    let account =
        exchange_devin_code_with_client(&local_test_client(), &url, "code-1", "verifier-1")
            .await
            .expect("exchange should succeed");
    assert_eq!(account.access, "devin-session-token$live-session");

    let recorded = handle.await.expect("join handle");
    assert_eq!(recorded.method, "POST");
    assert_eq!(recorded.path, "/auth/cli/token");
    let body: serde_json::Value = serde_json::from_slice(&recorded.body).expect("json body");
    assert_eq!(
        body,
        serde_json::json!({"code": "code-1", "code_verifier": "verifier-1"})
    );
}

#[tokio::test]
async fn test_devin_code_exchange_surfaces_detail() {
    let (port, _handle) = crate::flows::test_support::mock_binary_server(
        401,
        "Unauthorized",
        "application/json",
        br#"{"detail":"Invalid or expired code."}"#,
    )
    .await;
    let url = format!("http://127.0.0.1:{port}/auth/cli/token");

    let err = exchange_devin_code_with_client(&local_test_client(), &url, "code", "verifier")
        .await
        .expect_err("401 must fail");
    let msg = format!("{err}");
    assert!(
        msg.contains("401") && msg.contains("Invalid or expired code."),
        "{msg}"
    );
}

#[test]
fn test_random_uuid_is_v4() {
    let uuid = random_uuid();
    assert_eq!(uuid.len(), 36);
    let parts: Vec<&str> = uuid.split('-').collect();
    assert_eq!(parts.len(), 5);
    assert_eq!(parts[0].len(), 8);
    assert_eq!(parts[1].len(), 4);
    assert_eq!(parts[2].len(), 4);
    assert!(parts[2].starts_with('4'), "expected v4 uuid, got {uuid}");
    assert_eq!(parts[3].len(), 4);
    let variant_nibble = parts[3].chars().next().expect("variant char");
    assert!(
        matches!(variant_nibble, '8' | '9' | 'a' | 'b'),
        "expected RFC 4122 variant, got {uuid}"
    );
    assert_eq!(parts[4].len(), 12);
}

#[test]
fn test_proto_encode_exchange_request() {
    let encoded = encode_exchange_request("auth_code_123", "verifier_xyz");
    let mut expected = Vec::new();
    // field 1: (1 << 3) | 2 = 0x0a
    expected.push(0x0a);
    expected.push(13);
    expected.extend_from_slice(b"auth_code_123");
    // field 2: (2 << 3) | 2 = 0x12
    expected.push(0x12);
    expected.push(12);
    expected.extend_from_slice(b"verifier_xyz");
    assert_eq!(encoded, expected);
}

#[test]
fn test_proto_decode_exchange_response_and_skip_unknown_fields() {
    let mut buf = Vec::new();
    // Unknown field 99 varint (wire type 0)
    encode_varint(99 << 3, &mut buf);
    encode_varint(300, &mut buf);
    // Field 1: apiKey
    encode_test_field(&mut buf, 1, 2, b"gsk-windsurf-secret-123");
    // Unknown field 42 fixed64 (wire type 1)
    encode_test_field(&mut buf, 42, 1, &[1, 2, 3, 4, 5, 6, 7, 8]);
    // Field 2: name
    encode_test_field(&mut buf, 2, 2, b"Alice Devin");
    // Unknown field 15 length-delimited (wire type 2)
    encode_test_field(&mut buf, 15, 2, b"ignored-submessage");
    // Field 3: apiServerUrl
    encode_test_field(&mut buf, 3, 2, b"https://server.codeium.com");
    // Unknown field 77 fixed32 (wire type 5)
    encode_test_field(&mut buf, 77, 5, &[9, 10, 11, 12]);
    // Field 4: devinWebappHost
    encode_test_field(&mut buf, 4, 2, b"app.devin.ai");
    // Field 5: devinApiUrl
    encode_test_field(&mut buf, 5, 2, b"https://server.codeium.com/v1");

    let decoded = decode_exchange_response(&buf).expect("decode valid response");
    assert_eq!(decoded.api_key, "gsk-windsurf-secret-123");
    assert_eq!(decoded.name.as_deref(), Some("Alice Devin"));
    assert_eq!(
        decoded.api_server_url.as_deref(),
        Some("https://server.codeium.com")
    );
    assert_eq!(decoded.devin_webapp_host.as_deref(), Some("app.devin.ai"));
    assert_eq!(
        decoded.devin_api_url.as_deref(),
        Some("https://server.codeium.com/v1")
    );

    let account = response_to_account("devin-1", decoded).expect("map to account");
    assert_eq!(account.access, "sk-windsurf-secret-123");
    assert_eq!(
        account.extra.get("name").and_then(|v| v.as_str()),
        Some("Alice Devin")
    );
    assert_eq!(
        account.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some("https://server.codeium.com")
    );
}

#[test]
fn test_proto_decode_malformed_and_truncated_inputs_never_panic() {
    // Empty buffer decodes to default (missing api_key caught by response_to_account)
    let empty = decode_exchange_response(&[]).expect("empty proto decodes");
    assert!(response_to_account("devin-1", empty).is_err());

    // Truncated varint (MSB set, no continuation byte)
    assert!(decode_exchange_response(&[0x80]).is_err());

    // Overflowing varint (>10 bytes / 64-bit overflow)
    assert!(decode_exchange_response(&[0xff; 11]).is_err());
    assert!(
        decode_exchange_response(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02])
            .is_err()
    );

    // Truncated length-delimited payload (claims 10 bytes, only 2 present)
    assert!(decode_exchange_response(&[0x0a, 10, b'a', b'b']).is_err());

    // Truncated fixed64 (unknown field 8, wire type 1, only 3 bytes)
    assert!(decode_exchange_response(&[(8 << 3) | 1, 1, 2, 3]).is_err());

    // Truncated fixed32 (unknown field 8, wire type 5, only 2 bytes)
    assert!(decode_exchange_response(&[(8 << 3) | 5, 1, 2]).is_err());

    // Field number 0
    assert!(decode_exchange_response(&[0x02, 0x01, b'a']).is_err());

    // Unsupported wire types (3, 4, 6, 7)
    for wt in [3u8, 4, 6, 7] {
        let tag = (1u8 << 3) | wt;
        assert!(decode_exchange_response(&[tag]).is_err());
    }

    // Known string field 1 with wrong wire type (varint = 0)
    assert!(decode_exchange_response(&[1 << 3, 1]).is_err());

    // Invalid UTF-8 in field 1
    assert!(decode_exchange_response(&[0x0a, 2, 0xff, 0xfe]).is_err());
}

#[test]
fn test_normalize_api_key_gsk_to_sk() {
    assert_eq!(normalize_api_key("gsk-abc123"), "sk-abc123");
    assert_eq!(normalize_api_key("  gsk-xyz  "), "sk-xyz");
    assert_eq!(normalize_api_key("sk-already"), "sk-already");
    assert_eq!(normalize_api_key("other-token"), "other-token");
}

#[tokio::test]
async fn test_windsurf_proto_exchange_against_mock_server() {
    let mut proto_resp = Vec::new();
    encode_test_field(&mut proto_resp, 1, 2, b"gsk-live-windsurf-token");
    encode_test_field(&mut proto_resp, 2, 2, b"Windsurf User");
    encode_test_field(&mut proto_resp, 3, 2, b"https://server.codeium.com");
    encode_test_field(&mut proto_resp, 4, 2, b"app.devin.ai");
    encode_test_field(&mut proto_resp, 5, 2, b"https://server.codeium.com/api");

    let (port, handle) =
        crate::flows::test_support::mock_binary_server(200, "OK", "application/proto", &proto_resp)
            .await;
    let mock_url = format!(
        "http://127.0.0.1:{port}/exa.seat_management_pb.SeatManagementService/ExchangePKCEAuthorizationCode"
    );

    let account = exchange_code_with_client(
        &local_test_client(),
        &mock_url,
        "windsurf_code_1",
        "windsurf_verifier_1",
    )
    .await
    .expect("proto exchange should succeed");

    assert_eq!(account.label, "devin-1");
    assert_eq!(account.kind, "oauth");
    assert_eq!(account.access, "sk-live-windsurf-token");
    assert!(account.refresh.is_none());
    assert!(account.expires_at.is_none());
    assert_eq!(
        account.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some("https://server.codeium.com")
    );
    assert_eq!(
        account.extra.get("name").and_then(|v| v.as_str()),
        Some("Windsurf User")
    );
    assert_eq!(
        account
            .extra
            .get("devin_webapp_host")
            .and_then(|v| v.as_str()),
        Some("app.devin.ai")
    );
    assert_eq!(
        account.extra.get("devin_api_url").and_then(|v| v.as_str()),
        Some("https://server.codeium.com/api")
    );

    let recorded = handle.await.expect("join handle");
    assert_eq!(recorded.method, "POST");
    assert_eq!(
        recorded.path,
        "/exa.seat_management_pb.SeatManagementService/ExchangePKCEAuthorizationCode"
    );
    assert_eq!(
        recorded.headers.get("content-type").map(String::as_str),
        Some("application/proto")
    );
    assert_eq!(
        recorded
            .headers
            .get("connect-protocol-version")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        recorded.headers.get("accept").map(String::as_str),
        Some("*/*")
    );
    assert_eq!(
        recorded.body,
        encode_exchange_request("windsurf_code_1", "windsurf_verifier_1")
    );
}

#[tokio::test]
async fn test_windsurf_exchange_html_error_is_reduced_without_raw_html() {
    let cloudfront_html = r#"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01 Transitional//EN" "http://www.w3.org/TR/html4/loose.dtd">
<HTML><HEAD><META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=iso-8859-1">
<TITLE>ERROR: The request could not be satisfied</TITLE>
<style>body { font-family: sans-serif; background: #fff; }</style>
</HEAD><BODY>
<H1>403 ERROR</H1>
<H2>The request could not be satisfied.</H2>
<HR noshade size="1px">
This distribution is not configured to allow the HTTP request method that was used for this request. The distribution supports only cachable requests. We can't connect to the server for this app or website at this time.
<script>console.log("secret script noise");</script>
</BODY></HTML>"#;

    let (port, _handle) = crate::flows::test_support::mock_binary_server(
        403,
        "Forbidden",
        "text/html",
        cloudfront_html.as_bytes(),
    )
    .await;
    let mock_url = format!(
        "http://127.0.0.1:{port}/exa.seat_management_pb.SeatManagementService/ExchangePKCEAuthorizationCode"
    );

    let err = exchange_code_with_client(&local_test_client(), &mock_url, "code", "verifier")
        .await
        .expect_err("403 HTML response must fail");

    let msg = format!("{err}");
    assert!(msg.contains("403 Forbidden"), "missing status line: {msg}");
    assert!(!msg.contains("<!DOCTYPE"), "raw DOCTYPE leaked: {msg}");
    assert!(!msg.contains("<HTML>"), "raw HTML tag leaked: {msg}");
    assert!(!msg.contains("<style>"), "raw style tag leaked: {msg}");
    assert!(
        !msg.contains("font-family"),
        "style content leaked into excerpt: {msg}"
    );
    assert!(
        !msg.contains("secret script noise"),
        "script content leaked into excerpt: {msg}"
    );
    assert!(
        msg.contains("403 ERROR"),
        "expected visible text excerpt in error: {msg}"
    );

    // Prefix is "access denied: Windsurf code exchange failed: 403 Forbidden " (59 chars) + <=201 char excerpt
    assert!(
        msg.chars().count() <= 270,
        "error message should be tightly bounded, got {} chars: {msg}",
        msg.chars().count()
    );
}

/// Live check against api.devin.ai: a bogus code must fail fast with 401.
/// Needs a network path to devin.ai (some networks need a proxy for it:
/// `[providers.devin] proxy = "..."`).
#[tokio::test]
#[ignore = "network"]
async fn live_devin_exchange_rejects_bogus_code() {
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(40),
        exchange_devin_code_at_url(CLI_TOKEN_URL, "bogus", "bogus-verifier"),
    )
    .await;
    let err = res.expect("must not hang").expect_err("bogus code");
    assert!(format!("{err}").contains("401"), "{err}");
}
