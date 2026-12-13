//! Saved usage resets of a ChatGPT plan (oh-my-pi's "banked resets"): the plan banks
//! credits that expire, and redeeming one resets the Codex usage window.
//!
//! - `plan`: the policy, pure — when a blocked turn or an expiring credit is worth a
//!   credit (`[provider.codex]`: `min_blocked_minutes`, `keep_credits`,
//!   `salvage_horizon_hours`);
//! - `coordinator`: the process-wide state (tried episodes, last windows and credit
//!   list, who is spending), bounded;
//! - `run`: carrying the plan out against a provider.
//!
//! This file ties it to a session: the turn loop calls [`recover_blocked`] on a
//! usage-limit 429 and [`maybe_sweep`] at turn start and after a request. With
//! `auto_redeem` off (the default) none of it reads anything or spends anything, and
//! nothing runs on a timer.

mod coordinator;
mod plan;
mod run;

use std::sync::Arc;

use pled_harness_provider::Provider;
use pled_harness_types::{RateWindowInfo, ResetCredits, ResetRedeemed, ToastLevel};

use crate::agent::Agent;
use crate::session::Session;
use plan::Settings;

fn now_ms() -> i64 {
    i64::try_from(pled_harness_types::now_ms()).unwrap_or(i64::MAX)
}

/// The usage windows a response of `provider` reported: what a salvage weighs.
pub(crate) fn note_windows(provider: &str, windows: &[RateWindowInfo]) {
    coordinator::global().note_windows(provider, windows, now_ms());
}

/// A request got a usage-limit 429 (`resets_at`, Unix seconds): spend a saved reset
/// when `[provider.codex] auto_redeem` and the policy allow. `true` when the limit is
/// lifted, so the request is worth sending again.
pub(crate) async fn recover_blocked(
    session: &Session,
    agent: &Agent,
    provider: &dyn Provider,
    model: &str,
    resets_at: Option<i64>,
) -> bool {
    if !plan::restores_model(model) {
        return false;
    }
    let settings = Settings::from(&session.providers.codex_config());
    run::recover_blocked(
        coordinator::global(),
        provider,
        settings,
        resets_at,
        now_ms(),
        &|text| session.emit_notice(agent, ToastLevel::Success, text),
    )
    .await
}

/// Checks in the background whether a credit is about to expire unspent. Called at
/// turn start and after a request, so it follows the use instead of a clock; the
/// coordinator keeps it to one sweep a minute, and the credit list is read from its
/// cache. Does nothing while `auto_redeem` is off or the provider has no credits.
pub(crate) fn maybe_sweep(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    provider: &Arc<dyn Provider>,
) {
    let settings = Settings::from(&session.providers.codex_config());
    if !settings.enabled || !provider.has_reset_credits() {
        return;
    }
    if !coordinator::global().claim_sweep(provider.id(), now_ms()) {
        return;
    }
    let (session, agent, provider) = (session.clone(), agent.clone(), provider.clone());
    tokio::spawn(async move {
        run::sweep(
            coordinator::global(),
            provider.as_ref(),
            settings,
            now_ms(),
            &|text| session.emit_notice(&agent, ToastLevel::Success, text),
        )
        .await;
    });
}

/// `Request::ResetCredits`.
pub(crate) async fn list(
    provider: &dyn Provider,
) -> Result<ResetCredits, pled_harness_provider::ProviderError> {
    run::list(coordinator::global(), provider, now_ms()).await
}

/// `Request::RedeemResetCredit`.
pub(crate) async fn redeem(
    provider: &dyn Provider,
) -> Result<ResetRedeemed, pled_harness_provider::ProviderError> {
    run::redeem(coordinator::global(), provider, now_ms()).await
}
