//! OAuth login flow for Devin (Devin CLI PKCE + Devin CLI credentials import).
//!
//! The browser flow mirrors the official Devin CLI (verified against
//! `devin` 3000.16.16, 2026-12-08): the user signs in at
//! `app.devin.ai/auth/cli/continue`, which redirects to our loopback
//! `http://127.0.0.1:<port>/callback?code=…&state=…`. A plain code is exchanged
//! at `api.devin.ai/auth/cli/token` for a session token; the resulting API key
//! is `devin-session-token$<token>`. Accounts that Devin hands back to the
//! legacy Windsurf login come back with a `wspkce$`-prefixed code, which is a
//! Windsurf PKCE code exchanged over Connect at `server.codeium.com`.
//!
//! The old `windsurf.com/editor/signin` entry point no longer works for
//! loopback redirects: Windsurf forwards them to `app.devin.ai/auth/windsurf/
//! continue`, which only accepts editor deep links ("Invalid redirect URI").

use std::sync::Arc;
use std::time::Duration;

use crate::error::{AuthError, Result};
use crate::flows::{Progress, urlencode};
use crate::pkce::Pkce;
use crate::store::Account;

pub const DEVIN_WEBAPP_URL: &str = "https://app.devin.ai";
pub const DEVIN_API_URL: &str = "https://api.devin.ai";
pub const CLI_TOKEN_URL: &str = "https://api.devin.ai/auth/cli/token";
pub const EXCHANGE_URL: &str = "https://server.codeium.com/exa.seat_management_pb.SeatManagementService/ExchangePKCEAuthorizationCode";
pub const DEFAULT_API_SERVER_URL: &str = "https://server.codeium.com";
/// Prefix that turns a Devin session token into a Windsurf API key.
pub const SESSION_TOKEN_PREFIX: &str = "devin-session-token$";
/// Prefix Devin/Windsurf put on codes that come from the legacy Windsurf login.
pub const WINDSURF_CODE_PREFIX: &str = "wspkce$";

const TIMEOUT: Duration = Duration::from_secs(120);

/// Generate a random RFC 4122 version 4 UUID string for OAuth CSRF state.
pub fn random_uuid() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

/// Build the Devin CLI sign-in URL (same query, same order as the Devin CLI).
pub fn build_authorize_url(redirect_uri: &str, challenge: &str, state: &str) -> String {
    format!(
        "{DEVIN_WEBAPP_URL}/auth/cli/continue?redirect_uri={}&state={}&prompt=select_account\
&code_challenge={}&code_challenge_method=S256&cli_pkce_marker=1",
        urlencode(redirect_uri),
        urlencode(state),
        urlencode(challenge),
    )
}

/// Decoded `exa.seat_management_pb.ExchangePKCEAuthorizationCodeResponse`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExchangeResponse {
    pub api_key: String,
    pub name: Option<String>,
    pub api_server_url: Option<String>,
    pub devin_webapp_host: Option<String>,
    pub devin_api_url: Option<String>,
}

/// Encode `exa.seat_management_pb.ExchangePKCEAuthorizationCodeRequest`
/// (`{ 1: authorizationCode, 2: codeVerifier }`) in protobuf wire format.
pub fn encode_exchange_request(authorization_code: &str, code_verifier: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(authorization_code.len() + code_verifier.len() + 16);
    encode_string_field(&mut buf, 1, authorization_code);
    encode_string_field(&mut buf, 2, code_verifier);
    buf
}

/// Decode `exa.seat_management_pb.ExchangePKCEAuthorizationCodeResponse`
/// (`{ 1: apiKey, 2: name, 3: apiServerUrl, 4: devinWebappHost, 5: devinApiUrl }`)
/// in protobuf wire format, skipping unknown fields safely.
pub fn decode_exchange_response(bytes: &[u8]) -> Result<ExchangeResponse> {
    let mut resp = ExchangeResponse::default();
    let mut offset = 0usize;

    while offset < bytes.len() {
        let key = decode_varint(bytes, &mut offset)?;
        let wire_type = (key & 0x07) as u8;
        let field_no = key >> 3;
        if field_no == 0 {
            return Err(AuthError::Denied(
                "Windsurf exchange response contains invalid protobuf field number 0".to_string(),
            ));
        }

        match wire_type {
            0 => {
                reject_wrong_wire_type(field_no, wire_type)?;
                let _ = decode_varint(bytes, &mut offset)?;
            }
            1 => {
                reject_wrong_wire_type(field_no, wire_type)?;
                advance_checked(bytes.len(), &mut offset, 8)?;
            }
            2 => {
                let len_u64 = decode_varint(bytes, &mut offset)?;
                let len = usize::try_from(len_u64).map_err(|_| {
                    AuthError::Denied(
                        "Windsurf exchange response field length exceeds addressable range"
                            .to_string(),
                    )
                })?;
                let start = offset;
                let end = advance_checked(bytes.len(), &mut offset, len)?;
                let payload = bytes.get(start..end).ok_or_else(|| {
                    AuthError::Denied("Windsurf exchange response truncated".to_string())
                })?;

                if (1..=5).contains(&field_no) {
                    let s = std::str::from_utf8(payload).map_err(|_| {
                        AuthError::Denied(format!(
                            "Windsurf exchange response field {field_no} is not valid UTF-8"
                        ))
                    })?;
                    match field_no {
                        1 => resp.api_key = s.to_string(),
                        2 => resp.name = non_empty_string(s),
                        3 => resp.api_server_url = non_empty_string(s),
                        4 => resp.devin_webapp_host = non_empty_string(s),
                        5 => resp.devin_api_url = non_empty_string(s),
                        _ => {}
                    }
                }
            }
            5 => {
                reject_wrong_wire_type(field_no, wire_type)?;
                advance_checked(bytes.len(), &mut offset, 4)?;
            }
            other => {
                return Err(AuthError::Denied(format!(
                    "Windsurf exchange response contains unsupported protobuf wire type {other}"
                )));
            }
        }
    }

    Ok(resp)
}

fn reject_wrong_wire_type(field_no: u64, wire_type: u8) -> Result<()> {
    if (1..=5).contains(&field_no) {
        return Err(AuthError::Denied(format!(
            "Windsurf exchange response field {field_no} has unexpected wire type {wire_type}"
        )));
    }
    Ok(())
}

fn non_empty_string(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn encode_string_field(buf: &mut Vec<u8>, field_no: u32, value: &str) {
    let tag = (u64::from(field_no) << 3) | 2;
    encode_varint(tag, buf);
    encode_varint(value.len() as u64, buf);
    buf.extend_from_slice(value.as_bytes());
}

fn encode_varint(mut val: u64, buf: &mut Vec<u8>) {
    while val >= 0x80 {
        buf.push((val as u8 & 0x7f) | 0x80);
        val >>= 7;
    }
    buf.push(val as u8);
}

fn decode_varint(bytes: &[u8], offset: &mut usize) -> Result<u64> {
    let mut value = 0u64;
    let mut shift = 0u32;

    for i in 0..10 {
        let byte = *bytes.get(*offset).ok_or_else(|| {
            AuthError::Denied("Windsurf exchange response has truncated varint".to_string())
        })?;
        *offset += 1;
        if i == 9 && (byte & 0x7f) > 1 {
            return Err(AuthError::Denied(
                "Windsurf exchange response has overflowing varint".to_string(),
            ));
        }
        value |= u64::from(byte & 0x7f) << shift;
        if (byte & 0x80) == 0 {
            return Ok(value);
        }
        shift += 7;
    }

    Err(AuthError::Denied(
        "Windsurf exchange response has invalid varint".to_string(),
    ))
}

fn advance_checked(total_len: usize, offset: &mut usize, count: usize) -> Result<usize> {
    let end = offset.checked_add(count).ok_or_else(|| {
        AuthError::Denied("Windsurf exchange response length overflow".to_string())
    })?;
    if end > total_len {
        return Err(AuthError::Denied(
            "Windsurf exchange response truncated".to_string(),
        ));
    }
    *offset = end;
    Ok(end)
}

/// Apply the Windsurf key prefix normalization (`gsk-` -> `sk-`).
pub fn normalize_api_key(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.strip_prefix("gsk-") {
        Some(rest) => format!("sk-{rest}"),
        None => trimmed.to_string(),
    }
}

/// Convert a decoded Windsurf exchange response into an [`Account`].
pub fn response_to_account(label: &str, resp: ExchangeResponse) -> Result<Account> {
    let api_key = normalize_api_key(&resp.api_key);
    if api_key.is_empty() {
        return Err(AuthError::Denied(
            "Windsurf code exchange failed: response missing apiKey".to_string(),
        ));
    }

    let api_server_url = resp
        .api_server_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_API_SERVER_URL)
        .to_string();

    let mut extra = serde_json::Map::new();
    extra.insert(
        "api_server_url".to_string(),
        serde_json::Value::String(api_server_url),
    );
    if let Some(name) = resp.name.as_deref().and_then(non_empty_string) {
        extra.insert("name".to_string(), serde_json::Value::String(name));
    }
    if let Some(host) = resp.devin_webapp_host.as_deref().and_then(non_empty_string) {
        extra.insert(
            "devin_webapp_host".to_string(),
            serde_json::Value::String(host),
        );
    }
    if let Some(url) = resp.devin_api_url.as_deref().and_then(non_empty_string) {
        extra.insert("devin_api_url".to_string(), serde_json::Value::String(url));
    }

    Ok(Account {
        label: label.to_string(),
        kind: "oauth".to_string(),
        access: api_key,
        refresh: None,
        expires_at: None,
        email: None,
        extra,
    })
}

/// Exchange an authorization code for a Windsurf/Devin credential at `exchange_url`.
pub async fn exchange_code_at_url(
    exchange_url: &str,
    code: &str,
    verifier: &str,
) -> Result<Account> {
    let client = crate::flows::auth_client_for_provider("devin")?;
    exchange_code_with_client(&client, exchange_url, code, verifier).await
}

async fn exchange_code_with_client(
    client: &reqwest::Client,
    exchange_url: &str,
    code: &str,
    verifier: &str,
) -> Result<Account> {
    let body = encode_exchange_request(code, verifier);
    let mut resp = client
        .post(exchange_url)
        .header("content-type", "application/proto")
        .header("connect-protocol-version", "1")
        .header("accept", "*/*")
        .body(body)
        .send()
        .await
        .map_err(AuthError::Http)?;

    let status = resp.status();
    if !status.is_success() {
        let raw_body =
            pled_harness_net::read_error_text(&mut resp, pled_harness_net::MAX_ERROR_BODY_BYTES)
                .await;
        let summary = crate::flows::format_http_error_body(&raw_body);
        return Err(AuthError::Denied(format!(
            "Windsurf code exchange failed: {status} {summary}"
        )));
    }

    let resp_bytes =
        pled_harness_net::read_body_capped(&mut resp, pled_harness_net::MAX_JSON_BODY_BYTES)
            .await?;
    let decoded = decode_exchange_response(&resp_bytes)?;
    response_to_account("devin-1", decoded)
}

/// Exchange an authorization code using the Windsurf Connect-RPC endpoint.
pub async fn exchange_code(code: &str, verifier: &str) -> Result<Account> {
    exchange_code_at_url(EXCHANGE_URL, code, verifier).await
}

/// Run login for Devin: reuses Devin CLI `credentials.toml` when present,
/// otherwise runs the browser PKCE flow.
pub async fn login(
    on_progress: Arc<dyn Fn(Progress) + Send + Sync>,
) -> Result<crate::flows::LoginOutcome> {
    if let Some(account) = crate::import::devin_account("devin-1")? {
        on_progress(Progress::Exchanging);
        return Ok(crate::flows::LoginOutcome {
            provider: "devin".to_string(),
            account,
        });
    }

    login_browser(on_progress).await
}

/// Run the browser PKCE login flow for Devin (the Devin CLI's flow).
pub async fn login_browser(
    on_progress: Arc<dyn Fn(Progress) + Send + Sync>,
) -> Result<crate::flows::LoginOutcome> {
    let pkce = Pkce::generate();
    let state = random_uuid();
    // Devin accepts any loopback port as long as the host is 127.0.0.1 and the
    // path is /callback, so an ephemeral port never collides.
    let listener = crate::callback::bind_callback_with(crate::callback::PortPolicy::Ephemeral)?;
    let redirect_uri = listener.redirect_uri("/callback");

    let auth_url = build_authorize_url(&redirect_uri, &pkce.challenge, &state);
    let opened = crate::browser::open_url(&auth_url).is_ok();
    on_progress(Progress::OpenUrl {
        url: auth_url,
        opened,
    });

    on_progress(Progress::Waiting);
    let params = listener.wait(TIMEOUT, &state).await?;
    let code = params.into_result()?;

    on_progress(Progress::Exchanging);
    let account = exchange_callback_code(&code, &pkce.verifier).await?;

    Ok(crate::flows::LoginOutcome {
        provider: "devin".to_string(),
        account,
    })
}

/// Exchange a code from the loopback callback: `wspkce$…` codes are Windsurf
/// PKCE codes, everything else is a Devin CLI code.
pub async fn exchange_callback_code(code: &str, verifier: &str) -> Result<Account> {
    match code.strip_prefix(WINDSURF_CODE_PREFIX) {
        Some(windsurf_code) => exchange_code(windsurf_code, verifier).await,
        None => exchange_devin_code_at_url(CLI_TOKEN_URL, code, verifier).await,
    }
}

/// Exchange a Devin CLI code at `token_url` (`POST {code, code_verifier}` →
/// `{"token": …}`) and build the account the Devin provider uses.
pub async fn exchange_devin_code_at_url(
    token_url: &str,
    code: &str,
    verifier: &str,
) -> Result<Account> {
    let client = crate::flows::auth_client_for_provider("devin")?;
    exchange_devin_code_with_client(&client, token_url, code, verifier).await
}

async fn exchange_devin_code_with_client(
    client: &reqwest::Client,
    token_url: &str,
    code: &str,
    verifier: &str,
) -> Result<Account> {
    let mut resp = client
        .post(token_url)
        .json(&serde_json::json!({ "code": code, "code_verifier": verifier }))
        .send()
        .await
        .map_err(AuthError::Http)?;

    let status = resp.status();
    let raw = if status.is_success() {
        let bytes =
            pled_harness_net::read_body_capped(&mut resp, pled_harness_net::MAX_JSON_BODY_BYTES)
                .await?;
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        pled_harness_net::read_error_text(&mut resp, pled_harness_net::MAX_ERROR_BODY_BYTES).await
    };
    if !status.is_success() {
        let detail = serde_json::from_str::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v.get("detail").and_then(|d| d.as_str()).map(str::to_owned))
            .unwrap_or_else(|| crate::flows::format_http_error_body(&raw));
        return Err(AuthError::Denied(format!(
            "Devin token exchange failed: {status} {detail}"
        )));
    }
    session_token_account("devin-1", &raw)
}

/// Build the Devin account from a `/auth/cli/token` response body.
pub fn session_token_account(label: &str, body: &str) -> Result<Account> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|e| {
        AuthError::Denied(format!("Devin token exchange returned invalid JSON: {e}"))
    })?;
    let token = value
        .get("token")
        .and_then(|t| t.as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| {
            // Field names only: the values are credentials.
            let fields: Vec<&str> = value
                .as_object()
                .map(|o| o.keys().map(String::as_str).collect())
                .unwrap_or_default();
            AuthError::Denied(format!(
                "Devin token exchange returned no token (fields: {})",
                fields.join(", ")
            ))
        })?;

    let mut extra = serde_json::Map::new();
    for (key, url) in [
        ("api_server_url", DEFAULT_API_SERVER_URL),
        ("devin_webapp_host", DEVIN_WEBAPP_URL),
        ("devin_api_url", DEVIN_API_URL),
    ] {
        extra.insert(key.to_string(), serde_json::Value::String(url.to_string()));
    }
    Ok(Account {
        label: label.to_string(),
        kind: "oauth".to_string(),
        access: format!("{SESSION_TOKEN_PREFIX}{token}"),
        refresh: None,
        expires_at: None,
        email: None,
        extra,
    })
}

/// Import Devin credentials explicitly from Devin CLI's `credentials.toml`.
pub async fn login_cli(
    on_progress: Arc<dyn Fn(Progress) + Send + Sync>,
) -> Result<crate::flows::LoginOutcome> {
    on_progress(Progress::Exchanging);
    let account = crate::import::devin_cli_account("devin-1")?;
    Ok(crate::flows::LoginOutcome {
        provider: "devin".to_string(),
        account,
    })
}

#[cfg(test)]
#[path = "devin_tests.rs"]
mod devin_tests;
