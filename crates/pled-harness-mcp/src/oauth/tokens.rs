//! OAuth 2.0 token exchange, refresh, and `AuthStore` account encoding.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pled_harness_auth::store::Account;
use pled_harness_net::{MAX_ERROR_BODY_BYTES, MAX_JSON_BODY_BYTES};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};

use super::url::{urlencode, validate_oauth_url};

/// Seconds before expiry at which an access token is refreshed proactively.
pub const REFRESH_WINDOW_SECS: i64 = 60;

/// OAuth 2.0 token endpoint JSON response.
#[derive(Clone, Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// Non-secret metadata stored in `Account.extra` so refreshes survive daemon restarts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredOAuthMeta {
    pub token_url: String,
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_endpoint_auth_method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_metadata: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
}

/// Stored OAuth access/refresh token pair and endpoint metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredOAuthToken {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_at: Option<i64>,
    pub meta: StoredOAuthMeta,
}

/// Failure from a token endpoint request, distinguishing terminal auth errors.
#[derive(Clone, Debug)]
pub struct TokenError {
    pub terminal: bool,
    pub message: String,
}

const META_EXTRA_KEY: &str = "mcp_oauth";

/// Convert a [`StoredOAuthToken`] into an [`Account`] for `AuthStore`.
pub fn account_from_token(label: &str, token: &StoredOAuthToken) -> Result<Account, String> {
    let mut extra = serde_json::Map::new();
    let meta_val = serde_json::to_value(&token.meta)
        .map_err(|e| format!("failed to serialize OAuth metadata: {e}"))?;
    extra.insert(META_EXTRA_KEY.to_string(), meta_val);
    Ok(Account {
        label: label.to_string(),
        kind: "oauth".to_string(),
        access: token.access.clone(),
        refresh: token.refresh.clone(),
        expires_at: token.expires_at,
        email: None,
        extra,
    })
}

/// Extract a [`StoredOAuthToken`] from an [`Account`] stored under `mcp:<server>`.
pub fn token_from_account(account: &Account) -> Option<StoredOAuthToken> {
    let meta_val = account.extra.get(META_EXTRA_KEY)?;
    let meta: StoredOAuthMeta = serde_json::from_value(meta_val.clone()).ok()?;
    Some(StoredOAuthToken {
        access: account.access.clone(),
        refresh: account.refresh.clone(),
        expires_at: account.expires_at,
        meta,
    })
}

/// Return current unix epoch time in seconds.
pub fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Check whether an access token is expired or within [`REFRESH_WINDOW_SECS`] of expiry.
pub fn token_needs_refresh(expires_at: Option<i64>, now_secs: i64) -> bool {
    let Some(exp) = expires_at else {
        return false;
    };
    let exp_secs = if exp > 100_000_000_000 {
        exp / 1000
    } else {
        exp
    };
    exp_secs <= now_secs + REFRESH_WINDOW_SECS
}

/// Return true when a token-endpoint error indicates the user must re-authenticate.
pub fn is_terminal_refresh_error(status: Option<StatusCode>, body: &str) -> bool {
    if matches!(
        status,
        Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
    ) {
        return true;
    }
    let lower = body.to_ascii_lowercase();
    lower.contains("invalid_grant")
        || lower.contains("invalid_client")
        || lower.contains("unauthorized_client")
        || lower.contains("unsupported_grant_type")
        || lower.contains("revoked")
}

/// Exchange an authorization code + PKCE verifier for access and refresh tokens.
pub async fn exchange_authorization_code(
    client: &Client,
    meta: &StoredOAuthMeta,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
    timeout: Duration,
) -> Result<StoredOAuthToken, TokenError> {
    let mut form = format!(
        "grant_type=authorization_code&code={}&code_verifier={}&redirect_uri={}",
        urlencode(code),
        urlencode(verifier),
        urlencode(redirect_uri),
    );
    if let Some(resource) = meta.resource.as_deref().filter(|s| !s.is_empty()) {
        form.push_str(&format!("&resource={}", urlencode(resource)));
    }
    let tokens = post_token_form(client, meta, form, timeout).await?;
    Ok(stored_from_response(tokens, meta.clone(), None))
}

/// Refresh an access token using a stored refresh token.
pub async fn refresh_access_token(
    client: &Client,
    meta: &StoredOAuthMeta,
    refresh_token: &str,
    timeout: Duration,
) -> Result<StoredOAuthToken, TokenError> {
    let mut form = format!(
        "grant_type=refresh_token&refresh_token={}",
        urlencode(refresh_token),
    );
    if let Some(resource) = meta.resource.as_deref().filter(|s| !s.is_empty()) {
        form.push_str(&format!("&resource={}", urlencode(resource)));
    }
    if !meta.scopes.is_empty() {
        form.push_str(&format!("&scope={}", urlencode(&meta.scopes.join(" "))));
    }
    let tokens = post_token_form(client, meta, form, timeout).await?;
    Ok(stored_from_response(
        tokens,
        meta.clone(),
        Some(refresh_token.to_string()),
    ))
}

async fn post_token_form(
    client: &Client,
    meta: &StoredOAuthMeta,
    mut form: String,
    timeout: Duration,
) -> Result<TokenResponse, TokenError> {
    let validated = validate_oauth_url(&meta.token_url).map_err(|message| TokenError {
        terminal: true,
        message,
    })?;

    let builder = client
        .post(validated.as_str())
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json");
    let builder = apply_client_auth(builder, meta, &mut form);

    let mut resp = tokio::time::timeout(timeout, builder.body(form).send())
        .await
        .map_err(|_| TokenError {
            terminal: false,
            message: format!("token request to '{validated}' timed out after {timeout:?}"),
        })?
        .map_err(|e| TokenError {
            terminal: false,
            message: format!("token request to '{validated}' failed: {e}"),
        })?;

    let status = resp.status();
    if !status.is_success() {
        let excerpt = pled_harness_net::read_error_text_with_timeout(
            &mut resp,
            MAX_ERROR_BODY_BYTES,
            timeout,
        )
        .await;
        return Err(TokenError {
            terminal: is_terminal_refresh_error(Some(status), &excerpt),
            message: format!("token endpoint returned HTTP {status}: {excerpt}"),
        });
    }

    let bytes =
        pled_harness_net::read_body_capped_with_timeout(&mut resp, MAX_JSON_BODY_BYTES, timeout)
            .await
            .map_err(|e| TokenError {
                terminal: false,
                message: format!("failed reading token response: {e}"),
            })?;

    let tokens: TokenResponse = serde_json::from_slice(&bytes).map_err(|e| TokenError {
        terminal: false,
        message: format!("invalid token JSON response: {e}"),
    })?;
    if tokens.access_token.trim().is_empty() {
        return Err(TokenError {
            terminal: false,
            message: "token response contained empty access_token".to_string(),
        });
    }
    Ok(tokens)
}

fn apply_client_auth(
    builder: RequestBuilder,
    meta: &StoredOAuthMeta,
    form: &mut String,
) -> RequestBuilder {
    let use_basic = meta
        .token_endpoint_auth_method
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case("client_secret_basic"));
    if use_basic && let Some(secret) = meta.client_secret.as_deref().filter(|s| !s.is_empty()) {
        let raw = format!("{}:{}", urlencode(&meta.client_id), urlencode(secret));
        let encoded = STANDARD.encode(raw.as_bytes());
        return builder.header(reqwest::header::AUTHORIZATION, format!("Basic {encoded}"));
    }

    form.push_str(&format!("&client_id={}", urlencode(&meta.client_id)));
    if let Some(secret) = meta.client_secret.as_deref().filter(|s| !s.is_empty()) {
        form.push_str(&format!("&client_secret={}", urlencode(secret)));
    }
    builder
}

fn stored_from_response(
    tokens: TokenResponse,
    mut meta: StoredOAuthMeta,
    fallback_refresh: Option<String>,
) -> StoredOAuthToken {
    let expires_at = tokens
        .expires_in
        .filter(|secs| *secs > 0)
        .map(|secs| unix_now_secs().saturating_add(secs));
    if let Some(scope) = tokens.scope.as_deref() {
        let parsed: Vec<String> = scope.split_whitespace().map(str::to_string).collect();
        if !parsed.is_empty() {
            meta.scopes = parsed;
        }
    }
    let refresh = tokens
        .refresh_token
        .filter(|s| !s.trim().is_empty())
        .or(fallback_refresh);
    StoredOAuthToken {
        access: tokens.access_token,
        refresh,
        expires_at,
        meta,
    }
}

#[cfg(test)]
#[path = "tokens_tests.rs"]
mod tokens_tests;
