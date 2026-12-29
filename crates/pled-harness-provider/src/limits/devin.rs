//! Devin / Windsurf subscription quota via Connect-RPC JSON
//! `POST {api_server_url}/exa.seat_management_pb.SeatManagementService/GetUserStatus`.
//!
//! Reads `planStatus.dailyQuotaRemainingPercent` / `weeklyQuotaRemainingPercent`
//! (with proto3 zero-omission fallback when a reset timestamp is present) and
//! falls back to legacy `availablePromptCredits` / `usedPromptCredits`.

use std::time::Duration;

use pled_harness_types::RateWindowInfo;
use serde_json::{Value, json};

use super::http::{epoch_secs, number, ratio};
use crate::ProviderError;
use crate::devin::connect::ConnectClient;
use crate::devin::wire::{DEVIN_CLI_VERSION, DEVIN_PRODUCT};

const USER_STATUS_METHOD: &str = "/exa.seat_management_pb.SeatManagementService/GetUserStatus";
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// Builds the JSON request body for `SeatManagementService/GetUserStatus`.
pub fn build_user_status_request(session_token: &str) -> Value {
    json!({
        "metadata": {
            "ideName": "devin-cli",
            "ideVersion": DEVIN_CLI_VERSION,
            "apiKey": session_token,
            "locale": "en",
            "os": std::env::consts::OS,
            "extensionVersion": DEVIN_CLI_VERSION,
            "extensionName": DEVIN_PRODUCT,
        }
    })
}

/// Fetches and parses Devin quota windows using `client`'s configured server and headers.
pub async fn fetch(
    client: &ConnectClient,
    session_token: &str,
) -> Result<Option<Vec<RateWindowInfo>>, ProviderError> {
    let req = build_user_status_request(session_token);
    let body = client
        .unary_json(USER_STATUS_METHOD, &req, FETCH_TIMEOUT)
        .await?;
    Ok(parse_user_status(&body))
}

/// Extracts daily, weekly, or legacy monthly credit quota windows from a `GetUserStatus` reply.
pub fn parse_user_status(body: &Value) -> Option<Vec<RateWindowInfo>> {
    let plan = body
        .pointer("/userStatus/planStatus")
        .or_else(|| body.pointer("/user_status/plan_status"))
        .or_else(|| body.get("planStatus"))
        .or_else(|| body.get("plan_status"))?;

    let mut windows = Vec::new();

    if !flag_true(plan, &["hideDailyQuota", "hide_daily_quota"])
        && let Some(window) = quota_window(
            plan,
            "daily",
            &[
                "dailyQuotaRemainingPercent",
                "daily_quota_remaining_percent",
            ],
            &[
                "dailyQuotaResetAtUnix",
                "daily_quota_reset_at_unix",
                "dailyQuotaResetAt",
                "daily_quota_reset_at",
            ],
        )
    {
        windows.push(window);
    }

    if !flag_true(plan, &["hideWeeklyQuota", "hide_weekly_quota"])
        && let Some(window) = quota_window(
            plan,
            "7d",
            &[
                "weeklyQuotaRemainingPercent",
                "weekly_quota_remaining_percent",
            ],
            &[
                "weeklyQuotaResetAtUnix",
                "weekly_quota_reset_at_unix",
                "weeklyQuotaResetAt",
                "weekly_quota_reset_at",
            ],
        )
    {
        windows.push(window);
    }

    if windows.is_empty()
        && let Some(available) = find_number(
            plan,
            &["availablePromptCredits", "available_prompt_credits"],
        )
        .filter(|&v| v > 0.0)
    {
        let used = find_number(plan, &["usedPromptCredits", "used_prompt_credits"]).unwrap_or(0.0);
        if let Some(utilization) = ratio(used, available) {
            let resets_at = find_epoch(plan, &["planEnd", "plan_end"]);
            windows.push(RateWindowInfo {
                id: "monthly".to_string(),
                utilization,
                resets_at,
            });
        }
    }

    (!windows.is_empty()).then_some(windows)
}

fn flag_true(obj: &Value, keys: &[&str]) -> bool {
    keys.iter()
        .find_map(|key| obj.get(*key).and_then(Value::as_bool))
        .unwrap_or(false)
}

fn find_number(obj: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| obj.get(*key).and_then(number))
}

fn find_epoch(obj: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter()
        .find_map(|key| obj.get(*key).and_then(epoch_secs))
}

fn quota_window(
    plan: &Value,
    id: &str,
    remaining_keys: &[&str],
    reset_keys: &[&str],
) -> Option<RateWindowInfo> {
    let remaining = find_number(plan, remaining_keys);
    let resets_at = find_epoch(plan, reset_keys);
    let utilization = match remaining {
        Some(pct) => (1.0 - pct / 100.0).clamp(0.0, 1.0),
        // Proto3 JSON omits numeric zero; a valid reset stamp with no remaining field means 0% left.
        None if resets_at.is_some() => 1.0,
        None => return None,
    };
    Some(RateWindowInfo {
        id: id.to_string(),
        utilization,
        resets_at,
    })
}

#[cfg(test)]
#[path = "devin_tests.rs"]
mod devin_tests;
