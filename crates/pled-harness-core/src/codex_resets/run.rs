//! Carrying out the plan: read the credits, ask the planner, spend one, remember the
//! outcome. Everything takes the provider and the coordinator it works on, so a
//! scripted provider tests it; `super` supplies the session and the notices.
//!
//! Nothing here sleeps or repeats on its own: a spend happens when a turn is blocked
//! or when a sweep runs (turn start, after a request), never from a timer.

use pled_harness_provider::{Provider, ProviderError};
use pled_harness_types::{ResetCredits, ResetRedeemed};

use super::coordinator::Coordinator;
use super::plan::{Action, Input, Reason, Settings, Trigger, is_terminal_outcome, plan};

#[cfg(test)]
#[path = "run_tests.rs"]
mod run_tests;

/// [`ResetRedeemed::code`] when another spend of the same account is running.
pub const CODE_IN_PROGRESS: &str = "reset_in_progress";
/// [`ResetRedeemed::code`] when the provider has no saved resets.
pub const CODE_UNSUPPORTED: &str = "unsupported";

/// The credits of `provider`: the cached copy when `use_cache` and still fresh, else
/// read from the backend (and cached). `None` when the provider has none.
async fn credits(
    coordinator: &Coordinator,
    provider: &dyn Provider,
    now_ms: i64,
    use_cache: bool,
) -> Result<Option<ResetCredits>, ProviderError> {
    let id = provider.id();
    if use_cache && let Some(cached) = coordinator.cached_credits(id, now_ms) {
        return Ok(Some(cached));
    }
    let list = provider.reset_credits().await?;
    if let Some(list) = &list {
        coordinator.store_credits(id, now_ms, list.clone());
    }
    Ok(list)
}

/// What a spend tells the user.
pub fn describe(action: &Action) -> String {
    match (action.reason, action.remaining_ms, action.expires_in_ms) {
        (Reason::Blocked, Some(wait), _) => format!(
            "Spent a saved usage reset: the usage limit would have blocked this turn for {}.",
            duration(wait)
        ),
        (Reason::Expiring, _, Some(left)) => format!(
            "Spent a saved usage reset that would have expired in {}.",
            duration(left)
        ),
        (Reason::Blocked | Reason::Expiring, _, _) => "Spent a saved usage reset.".to_string(),
    }
}

/// `3h 20m`, `45m`, `under a minute`.
fn duration(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "under a minute".to_string(),
        (0, m) => format!("{m}m"),
        (h, 0) if h < 48 => format!("{h}h"),
        (h, m) if h < 48 => format!("{h}h {m}m"),
        (h, _) => format!("{}d {}h", h / 24, h % 24),
    }
}

/// Spends the planned credit. The attempt is recorded before the request, so a
/// failure half way cannot re-enter; a refusal that leaves the credit banked parks
/// the episode instead of burying it. `true` when a reset was applied.
async fn execute(
    coordinator: &Coordinator,
    provider: &dyn Provider,
    action: &Action,
    now_ms: i64,
    notify: &(dyn Fn(String) + Send + Sync),
) -> bool {
    let id = provider.id();
    // A manual spend or another turn's is running: it settles the same account.
    let Some(_guard) = coordinator.begin_redeem(id) else {
        return false;
    };
    coordinator.record_attempt(id, &action.attempt_key, now_ms);
    match provider
        .redeem_reset_credit(action.credit_id.as_deref())
        .await
    {
        Ok(Some(redeemed)) => {
            coordinator.invalidate_credits(id);
            if !is_terminal_outcome(&redeemed.code) {
                coordinator.defer(id, &action.attempt_key, now_ms);
            }
            if redeemed.ok {
                notify(describe(action));
            } else {
                log::info!(
                    "saved usage reset of {id} not spent: {} ({:?})",
                    redeemed.code,
                    action.reason
                );
            }
            redeemed.ok
        }
        Ok(None) => {
            coordinator.defer(id, &action.attempt_key, now_ms);
            false
        }
        Err(err) => {
            log::warn!("saved usage reset of {id}: {err}");
            coordinator.defer(id, &action.attempt_key, now_ms);
            false
        }
    }
}

/// A turn got a usage-limit 429 (`resets_at`, Unix seconds, says when the account
/// opens again): spend a saved reset when the policy allows. `true` means the limit
/// is lifted and the request is worth sending again.
pub async fn recover_blocked(
    coordinator: &Coordinator,
    provider: &dyn Provider,
    settings: Settings,
    resets_at: Option<i64>,
    now_ms: i64,
    notify: &(dyn Fn(String) + Send + Sync),
) -> bool {
    if !settings.enabled || !provider.has_reset_credits() {
        return false;
    }
    let id = provider.id();
    // The cached list predates the 429: read the account again.
    let list = match credits(coordinator, provider, now_ms, false).await {
        Ok(Some(list)) => list,
        Ok(None) => return false,
        Err(err) => {
            log::warn!("saved usage resets of {id}: {err}");
            return false;
        }
    };
    let windows = coordinator.fresh_windows(id, now_ms);
    let episodes = coordinator.episodes(id);
    let planned = plan(&Input {
        now_ms,
        trigger: Trigger::Blocked,
        provider: id,
        settings,
        credits: &list,
        windows: &windows,
        live_unblock_ms: resets_at.map(|secs| secs.saturating_mul(1000)),
        episodes: &episodes,
    });
    match &planned.action {
        Some(action) => execute(coordinator, provider, action, now_ms, notify).await,
        None => {
            log::debug!("saved usage reset of {id} kept: {:?}", planned.skipped);
            false
        }
    }
}

/// Spends a credit that is about to expire, when the policy allows: the check a turn
/// start or a fresh usage report asks for. Reads the credit list from its cache
/// unless that is older than [`super::coordinator::CREDITS_TTL_MS`].
pub async fn sweep(
    coordinator: &Coordinator,
    provider: &dyn Provider,
    settings: Settings,
    now_ms: i64,
    notify: &(dyn Fn(String) + Send + Sync),
) {
    if !settings.enabled || !provider.has_reset_credits() {
        return;
    }
    let id = provider.id();
    let list = match credits(coordinator, provider, now_ms, true).await {
        Ok(Some(list)) => list,
        Ok(None) => return,
        Err(err) => {
            log::debug!("saved usage resets of {id}: {err}");
            return;
        }
    };
    let windows = coordinator.fresh_windows(id, now_ms);
    let episodes = coordinator.episodes(id);
    let planned = plan(&Input {
        now_ms,
        trigger: Trigger::Sweep,
        provider: id,
        settings,
        credits: &list,
        windows: &windows,
        live_unblock_ms: None,
        episodes: &episodes,
    });
    if let Some(action) = &planned.action {
        execute(coordinator, provider, action, now_ms, notify).await;
    }
}

/// `Request::ResetCredits`: the live list (and the cache refreshed with it).
pub async fn list(
    coordinator: &Coordinator,
    provider: &dyn Provider,
    now_ms: i64,
) -> Result<ResetCredits, ProviderError> {
    Ok(credits(coordinator, provider, now_ms, false)
        .await?
        .unwrap_or_else(|| ResetCredits::unsupported(provider.id())))
}

/// `Request::RedeemResetCredit`: the user asked, so the policy is not consulted.
/// Spends the soonest-expiring credit and answers with the list as it stands after.
pub async fn redeem(
    coordinator: &Coordinator,
    provider: &dyn Provider,
    now_ms: i64,
) -> Result<ResetRedeemed, ProviderError> {
    let id = provider.id();
    let Some(guard) = coordinator.begin_redeem(id) else {
        return Ok(refusal(id, CODE_IN_PROGRESS));
    };
    let outcome = provider.redeem_reset_credit(None).await;
    coordinator.invalidate_credits(id);
    drop(guard);
    let Some(mut redeemed) = outcome? else {
        return Ok(refusal(id, CODE_UNSUPPORTED));
    };
    // A failed second read does not undo the spend.
    redeemed.credits = credits(coordinator, provider, now_ms, false)
        .await
        .ok()
        .flatten();
    Ok(redeemed)
}

fn refusal(provider: &str, code: &str) -> ResetRedeemed {
    ResetRedeemed {
        provider: provider.to_string(),
        ok: false,
        code: code.to_string(),
        credits: None,
    }
}
