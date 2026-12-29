//! Saved usage resets of a ChatGPT plan ("reset credits"), as oh-my-pi's
//! `usage/openai-codex-reset` talks to them. A plan banks credits that expire;
//! redeeming one resets the Codex usage window. Two routes on the ChatGPT backend,
//! both bearer-authenticated with the `ChatGPT-Account-Id` header:
//!
//! - `GET  {base}/wham/rate-limit-reset-credits` lists the credits;
//! - `POST {base}/wham/rate-limit-reset-credits/consume` spends one, with the body
//!   `{credit_id, redeem_request_id, account_id?}`; `redeem_request_id` is an
//!   idempotency key, so a retry with the same one cannot spend twice.
//!
//! The consume reply carries a `code`: `reset` when a window was reset, else a
//! business reason (`already_redeemed`, `no_credit`, `nothing_to_reset`). Transport
//! failures are errors; a refusal is a normal [`Consumed`].

use std::time::Duration;

use pled_harness_net::HttpClient;
use pled_harness_types::{
    MAX_RESET_CREDITS, RESET_CODE_RESET, ResetCredit, ResetCredits, ResetRedeemed,
};
use serde_json::{Value, json};

use super::http::{epoch_secs, get_json, number};
use crate::ProviderError;

#[cfg(test)]
#[path = "codex_resets_tests.rs"]
mod codex_resets_tests;

/// Where the ChatGPT account API lives; the routes below hang off it.
pub const BASE_URL: &str = "https://chatgpt.com/backend-api";
const CREDITS_PATH: &str = "wham/rate-limit-reset-credits";
const CONSUME_PATH: &str = "wham/rate-limit-reset-credits/consume";
/// A reset is an action the user waits on, but never worth a long wait.
const CONSUME_TIMEOUT: Duration = Duration::from_secs(15);

/// Who the requests are for.
#[derive(Clone)]
pub struct ResetAuth {
    pub access_token: String,
    pub account_id: Option<String>,
}

impl ResetAuth {
    /// The headers every route takes, the token only ever travelling in them.
    pub(super) fn headers(&self) -> Vec<(&'static str, String)> {
        let mut headers = vec![("authorization", format!("Bearer {}", self.access_token))];
        if let Some(account) = self.account_id.as_deref().filter(|a| !a.is_empty()) {
            headers.push(("chatgpt-account-id", account.to_string()));
        }
        headers
    }
}

/// What the backend answered to a consume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consumed {
    /// `code == "reset"`: a window was reset.
    pub ok: bool,
    pub code: String,
    /// HTTP status, for diagnostics.
    pub status: u16,
}

fn url(base: &str, path: &str) -> String {
    format!("{}/{path}", base.trim_end_matches('/'))
}

/// The account's redeemable credits, soonest expiry first. `provider` is only
/// copied into the result.
pub async fn list(
    client: &HttpClient,
    base: &str,
    auth: &ResetAuth,
    provider: &str,
) -> Result<ResetCredits, ProviderError> {
    let url = url(base, CREDITS_PATH);
    let headers = auth.headers();
    let pairs: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let body = get_json(client.for_url(&url), "codex reset credits", &url, &pairs).await?;
    parse_credits(&body, provider)
}

/// Spends credit `credit_id`; `request_id` is the idempotency key.
pub async fn consume(
    client: &HttpClient,
    base: &str,
    auth: &ResetAuth,
    credit_id: &str,
    request_id: &str,
) -> Result<Consumed, ProviderError> {
    let url = url(base, CONSUME_PATH);
    let mut body = json!({"credit_id": credit_id, "redeem_request_id": request_id});
    if let Some(account) = auth.account_id.as_deref().filter(|a| !a.is_empty()) {
        body["account_id"] = json!(account);
    }
    let mut request = client
        .post(&url)
        .header("accept", "application/json")
        .timeout(CONSUME_TIMEOUT)
        .json(&body);
    for (name, value) in auth.headers() {
        request = request.header(name, value);
    }
    let mut response = request
        .send()
        .await
        .map_err(|e| ProviderError::Transport(format!("codex reset consume: {e}")))?;
    let status = response.status();
    // A refusal answers with a body too; one that is oversized, unreadable or does not
    // parse is judged by its status.
    let reply: Option<Value> =
        pled_harness_net::read_body_capped(&mut response, pled_harness_net::MAX_JSON_BODY_BYTES)
            .await
            .ok()
            .and_then(|body| serde_json::from_slice(&body).ok());
    Ok(consumed_from(status.as_u16(), status.is_success(), reply))
}

fn consumed_from(status: u16, success: bool, reply: Option<Value>) -> Consumed {
    let code = reply
        .as_ref()
        .and_then(|v| v.get("code"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            if success {
                RESET_CODE_RESET.to_string()
            } else {
                format!("http_{status}")
            }
        });
    Consumed {
        ok: code == RESET_CODE_RESET,
        code,
        status,
    }
}

/// The list reply: `{credits: [{id, status, expires_at, …}], available_count}`.
/// Only credits still `available` are kept; the count falls back to them when the
/// reply gives none.
fn parse_credits(body: &Value, provider: &str) -> Result<ResetCredits, ProviderError> {
    let Some(items) = body.as_object() else {
        return Err(ProviderError::Malformed(
            "codex reset credits: not an object".to_string(),
        ));
    };
    let mut credits: Vec<ResetCredit> = items
        .get("credits")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(parse_credit).collect())
        .unwrap_or_default();
    sort_by_expiry(&mut credits);
    credits.truncate(MAX_RESET_CREDITS);
    let reported = items
        .get("available_count")
        .and_then(number)
        .map(|n| n.max(0.0) as u32);
    let available = reported.unwrap_or_else(|| credits.len().try_into().unwrap_or(u32::MAX));
    Ok(ResetCredits {
        provider: provider.to_string(),
        supported: true,
        available,
        credits,
    })
}

fn parse_credit(item: &Value) -> Option<ResetCredit> {
    let id = item.get("id")?.as_str().filter(|id| !id.is_empty())?;
    let status = item.get("status").and_then(Value::as_str);
    if status.is_some_and(|s| s != "available") {
        return None;
    }
    Some(ResetCredit {
        id: id.to_string(),
        expires_at: item.get("expires_at").and_then(epoch_secs),
    })
}

/// Soonest expiry first; a credit with no (parsable) expiry ranks after dated ones,
/// since spending in expiry order is what makes the bank worth the most.
pub fn sort_by_expiry(credits: &mut [ResetCredit]) {
    credits.sort_by_key(|c| c.expires_at.unwrap_or(i64::MAX));
}

/// A refused usage-limit 429: `{"error": {"type": "usage_limit_reached", "message": …,
/// "resets_at": <unix seconds>, "resets_in_seconds": …}}`. `Some((message,
/// resets_at))` for that error type, `None` for any other body.
pub fn usage_limit_from_body(body: &str, now_secs: i64) -> Option<(String, Option<i64>)> {
    let value: Value = serde_json::from_str(body).ok()?;
    let error = value.get("error")?;
    if error.get("type")?.as_str()? != "usage_limit_reached" {
        return None;
    }
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("The usage limit has been reached")
        .to_string();
    let resets_at = error.get("resets_at").and_then(epoch_secs).or_else(|| {
        let after = error.get("resets_in_seconds").and_then(number)?;
        (after >= 0.0).then(|| now_secs.saturating_add(after as i64))
    });
    Some((message, resets_at))
}

/// The redeem answer a provider hands up: no list yet, the core adds it.
pub fn redeemed(provider: &str, consumed: &Consumed) -> ResetRedeemed {
    ResetRedeemed {
        provider: provider.to_string(),
        ok: consumed.ok,
        code: consumed.code.clone(),
        credits: None,
    }
}
