//! Provider OAuth login flows and access token coordinator.

pub mod devin;
pub mod openai;

#[cfg(test)]
pub(crate) mod test_support;

use std::sync::{Arc, LazyLock};

use crate::error::{AuthError, Result};
use crate::refresh::{RefreshState, SingleFlight};
use crate::store::{Account, AuthStore};

#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    OpenUrl { url: String, opened: bool },
    Waiting,
    Exchanging,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoginOutcome {
    pub provider: String,
    pub account: Account,
}

#[derive(Clone, Debug)]
pub(crate) struct RefreshedTokens {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_at: Option<i64>,
    pub email: Option<String>,
    pub account_id: Option<String>,
}

static SINGLE_FLIGHT: LazyLock<SingleFlight<RefreshedTokens>> = LazyLock::new(SingleFlight::new);
static REFRESH_STATE: LazyLock<RefreshState> = LazyLock::new(RefreshState::new);

/// Seconds before expiry at which an access token is refreshed.
pub const REFRESH_WINDOW_SECS: i64 = 60;

/// Upper bound for one auth HTTP exchange: a sign-in must fail with a visible
/// error instead of waiting forever on a stalled server.
pub(crate) const AUTH_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Build an HTTP client for an auth flow using the provider's configured proxy setting.
pub(crate) fn auth_client_for_provider(provider_id: &str) -> Result<reqwest::Client> {
    let paths = pled_harness_config::Paths::discover();
    let cfg = pled_harness_config::load(&paths).map_err(|e| AuthError::Config(e.to_string()))?;
    auth_client_builder_from_config(&cfg, provider_id)?
        .build()
        .map_err(AuthError::Http)
}

/// Build an HTTP client from an explicit configuration object.
#[cfg(test)]
pub(crate) fn auth_client_from_config(
    cfg: &pled_harness_types::Config,
    provider_id: &str,
) -> Result<reqwest::Client> {
    auth_client_builder_from_config(cfg, provider_id)?
        .build()
        .map_err(AuthError::Http)
}

fn auth_client_builder_from_config(
    cfg: &pled_harness_types::Config,
    provider_id: &str,
) -> Result<reqwest::ClientBuilder> {
    let provider_proxy = cfg
        .providers
        .get(provider_id)
        .and_then(|p| p.proxy.as_deref());
    let global_proxy = cfg.provider.proxy.as_deref();
    let setting =
        pled_harness_net::ProxySetting::resolve(provider_proxy, global_proxy).map_err(|e| {
            AuthError::Config(format!("provider '{provider_id}' has invalid proxy: {e}"))
        })?;
    Ok(pled_harness_net::client_builder(&setting)
        .map_err(|e| AuthError::Config(format!("provider '{provider_id}' proxy error: {e}")))?
        .timeout(AUTH_HTTP_TIMEOUT))
}

/// Maximum character length for HTTP error body excerpts surfaced in errors.
const MAX_ERROR_EXCERPT_CHARS: usize = 200;

/// Summarize an HTTP error response body for error messages without leaking raw HTML.
///
/// If `body` looks like HTML (`<!DOCTYPE` or `<html`), scripts/styles and tags are
/// stripped and the visible text is collapsed and capped at [`MAX_ERROR_EXCERPT_CHARS`].
/// Non-HTML bodies are trimmed and capped at the same limit.
pub(crate) fn format_http_error_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return "empty response body".to_string();
    }

    let prefix_lower: String = trimmed
        .chars()
        .take(256)
        .collect::<String>()
        .to_ascii_lowercase();
    let is_html = prefix_lower.starts_with("<!doctype")
        || prefix_lower.starts_with("<html")
        || prefix_lower.contains("<!doctype html")
        || prefix_lower.contains("<html");

    if is_html {
        let extracted = extract_html_text(trimmed);
        if extracted.is_empty() {
            return "HTML error response".to_string();
        }
        return truncate_chars(&extracted, MAX_ERROR_EXCERPT_CHARS);
    }

    truncate_chars(trimmed, MAX_ERROR_EXCERPT_CHARS)
}

fn extract_html_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(512));
    let mut rest = html;

    while !rest.is_empty() {
        if let Some(lt_idx) = rest.find('<') {
            push_decoded_text(&mut out, &rest[..lt_idx]);
            let after_lt = &rest[lt_idx + 1..];

            if starts_with_tag_ci(after_lt, "script") {
                rest = skip_until_closing_tag_ci(after_lt, "</script>");
                continue;
            }
            if starts_with_tag_ci(after_lt, "style") {
                rest = skip_until_closing_tag_ci(after_lt, "</style>");
                continue;
            }

            if let Some(gt_idx) = after_lt.find('>') {
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
                rest = &after_lt[gt_idx + 1..];
            } else {
                break;
            }
        } else {
            push_decoded_text(&mut out, rest);
            break;
        }
    }

    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn starts_with_tag_ci(after_lt: &str, tag: &str) -> bool {
    let bytes = after_lt.as_bytes();
    let tag_bytes = tag.as_bytes();
    if bytes.len() < tag_bytes.len() {
        return false;
    }
    if !bytes[..tag_bytes.len()].eq_ignore_ascii_case(tag_bytes) {
        return false;
    }
    match bytes.get(tag_bytes.len()) {
        None => true,
        Some(b) => b.is_ascii_whitespace() || *b == b'>' || *b == b'/',
    }
}

fn skip_until_closing_tag_ci<'a>(input: &'a str, closing_tag: &str) -> &'a str {
    let needle = closing_tag.as_bytes();
    let hay = input.as_bytes();
    if hay.len() < needle.len() {
        return "";
    }
    for i in 0..=hay.len() - needle.len() {
        if hay[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            return &input[i + needle.len()..];
        }
    }
    ""
}

fn push_decoded_text(out: &mut String, text: &str) {
    let decoded = text
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    out.push_str(&decoded);
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        Some((end, _)) => {
            let prefix = input[..end].trim_end();
            format!("{prefix}…")
        }
        None => input.to_string(),
    }
}

/// Pure-Rust RFC 3986 percent-encoder.
pub(crate) fn urlencode(input: &str) -> String {
    let mut encoded = String::with_capacity(input.len() * 3 / 2);
    for b in input.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(encoded, "%{b:02X}");
            }
        }
    }
    encoded
}

/// Runs the whole browser login for `provider` (`openai` | `devin`).
/// Reports each stage through `on_progress`. Does NOT touch the store.
pub async fn login(
    provider: &str,
    on_progress: Arc<dyn Fn(Progress) + Send + Sync>,
) -> Result<LoginOutcome> {
    let canonical = provider.trim().to_ascii_lowercase();
    match canonical.as_str() {
        "openai" | "chatgpt" | "codex" => openai::login(on_progress).await,
        "devin" | "cognition" => devin::login(on_progress).await,
        _ => {
            if let Some(desc) = crate::catalog::find(&canonical) {
                match desc.auth_kind {
                    crate::catalog::AuthKind::ApiKey => {
                        return Err(AuthError::Denied(format!(
                            "{} uses an API key — paste an API key in Settings → Providers",
                            desc.display_name
                        )));
                    }
                    crate::catalog::AuthKind::Local => {
                        return Err(AuthError::Denied(format!(
                            "{} is a local endpoint and does not require sign-in",
                            desc.display_name
                        )));
                    }
                    crate::catalog::AuthKind::ExternalCli => {
                        return Err(AuthError::Denied(format!(
                            "{} signs in through its external CLI",
                            desc.display_name
                        )));
                    }
                    crate::catalog::AuthKind::OAuth => {}
                }
            }
            Err(AuthError::UnknownProvider(format!(
                "unsupported login provider '{provider}'"
            )))
        }
    }
}

/// Returns a usable access token for the active account, refreshing it first when it
/// is expired or within 60s of expiry. Single-flight per provider+label. Persists a
/// refreshed token back into the store.
pub async fn access_token(provider: &str) -> Result<String> {
    let mut store = AuthStore::load()?;
    let token = access_token_in(&mut store, provider).await?;
    let _ = store.save();
    Ok(token)
}

/// Same, but against a caller-provided store (used by tests and by the daemon).
pub async fn access_token_in(store: &mut AuthStore, provider: &str) -> Result<String> {
    access_token_in_with_endpoint(store, provider, None).await
}

pub(crate) async fn access_token_in_with_endpoint(
    store: &mut AuthStore,
    provider: &str,
    endpoint_override: Option<&str>,
) -> Result<String> {
    let account = store.get(provider).ok_or_else(|| {
        AuthError::UnknownProvider(format!("no active account found for provider '{provider}'"))
    })?;

    // Devin or API key credentials do not require network refresh.
    if provider == "devin" || account.kind != "oauth" {
        return Ok(account.access.clone());
    }

    let refresh_token = match account.refresh.as_deref() {
        Some(rt) if !rt.trim().is_empty() => rt,
        _ => return Ok(account.access.clone()),
    };

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let needs_refresh = match account.expires_at {
        Some(exp) => {
            let exp_secs = if exp > 100_000_000_000 {
                exp / 1000
            } else {
                exp
            };
            exp_secs <= now_secs + REFRESH_WINDOW_SECS
        }
        None => false,
    };

    if !needs_refresh {
        return Ok(account.access.clone());
    }

    let flight_key = format!("{provider}:{}", account.label);
    REFRESH_STATE.ensure_allowed(&flight_key)?;

    let outcome = SINGLE_FLIGHT
        .run(&flight_key, || async {
            let res = match provider {
                "openai" | "chatgpt" => {
                    openai::refresh_tokens(refresh_token, endpoint_override).await
                }
                _ => Err(AuthError::Refresh(format!(
                    "refresh not supported for provider '{provider}'"
                ))),
            };

            match &res {
                Ok(_) => {
                    REFRESH_STATE.record_outcome(&flight_key, Ok(()));
                }
                Err(err) => {
                    let err_msg = format!("{err}");
                    if is_terminal_refresh_error(&err_msg) {
                        REFRESH_STATE.record_outcome(&flight_key, Err(&err_msg));
                    }
                }
            }

            res
        })
        .await?;

    let mut updated_account = account.clone();

    updated_account.access = outcome.access.clone();
    if let Some(new_rf) = outcome.refresh {
        updated_account.refresh = Some(new_rf);
    }
    if let Some(new_exp) = outcome.expires_at {
        updated_account.expires_at = Some(new_exp);
    }
    if let Some(em) = outcome.email {
        updated_account.email = Some(em.clone());
        updated_account
            .extra
            .insert("email".to_string(), serde_json::Value::String(em));
    }
    if let Some(acc_id) = outcome.account_id {
        updated_account
            .extra
            .insert("account_id".to_string(), serde_json::Value::String(acc_id));
    }

    store.upsert(provider, updated_account);
    let _ = store.save();

    Ok(outcome.access)
}

pub(crate) fn is_terminal_refresh_error(err_msg: &str) -> bool {
    let lower = err_msg.to_ascii_lowercase();
    lower.contains("invalid_grant")
        || lower.contains("unauthorized_client")
        || lower.contains("invalid_client")
        || lower.contains("unsupported_grant_type")
        || lower.contains("token has been revoked")
        || lower.contains("revoked")
}

#[cfg(test)]
pub(crate) fn clear_refresh_state_for_test(key: &str) {
    REFRESH_STATE.clear(key);
}

#[cfg(test)]
#[path = "flows_tests.rs"]
mod flows_tests;
