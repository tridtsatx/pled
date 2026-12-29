//! `/usage` overview: combines local SQLite spend/token rollups with bounded,
//! concurrent live quota, credit balance, and reset-credit fetches across
//! configured/signed-in providers.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use pled_harness_provider::Provider;
use pled_harness_types::protocol::{AuthState, ProviderAuthInfo, RateWindowInfo};
use pled_harness_types::reset_credits::ResetCredits;
use pled_harness_types::usage_overview::{
    ProviderBalanceInfo, ProviderUsageRow, UsageOverview, UsagePeriod, UsageRollup,
};

use crate::CoreError;
use crate::core::Core;

/// Per-provider deadline for live quota/balance/reset-credit fetches.
pub(crate) const LIVE_FETCH_TIMEOUT: Duration = Duration::from_secs(4);
/// Upper bound on concurrent live provider probes in a single overview request.
const MAX_LIVE_PROVIDERS: usize = 32;
/// Maximum error string length surfaced per provider row.
const MAX_QUOTA_ERROR_CHARS: usize = 240;

#[derive(Default)]
struct LiveProviderData {
    rate_windows: Vec<RateWindowInfo>,
    balance: Option<ProviderBalanceInfo>,
    reset_credits: Option<ResetCredits>,
    quota_error: Option<String>,
}

impl Core {
    /// Build a [`UsageOverview`] for `period`.
    ///
    /// Local SQLite rollups always run (even in [`crate::core::network::NetworkMode::Isolated`]).
    /// Live quota/balance/reset-credit fetches only run when `refresh_quotas` is `true`
    /// and the daemon is online.
    pub async fn usage_overview(
        &self,
        period: UsagePeriod,
        refresh_quotas: bool,
    ) -> Result<UsageOverview, CoreError> {
        let now_ms = pled_harness_types::now_ms();
        let breakdown = self.deps.store.usage_breakdown(period, now_ms).await?;

        let auth_store = self.load_auth_store();
        let cfg = self.config();
        let transports = self.cached_transport_statuses();
        let auth_infos = crate::auth::build_auth_status_with_transports(
            &auth_store,
            &cfg.providers,
            &transports,
        );

        let mut local_by_provider: BTreeMap<String, UsageRollup> = breakdown
            .providers
            .into_iter()
            .map(|row| (row.provider, row.totals))
            .collect();

        let mut rows: Vec<ProviderUsageRow> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for info in auth_infos {
            let local = local_by_provider.remove(&info.id).unwrap_or_default();
            let in_config = cfg.providers.contains_key(&info.id);
            let has_local = local.requests > 0
                || local.input_tokens > 0
                || local.output_tokens > 0
                || local.cost_usd.is_some();
            if !include_auth_row(&info, in_config, has_local) {
                continue;
            }
            let signed_in = matches!(info.state, AuthState::Configured);
            seen.insert(info.id.clone());
            rows.push(ProviderUsageRow {
                provider: info.id,
                display_name: info.display_name,
                auth_kind: info.auth_kind,
                signed_in,
                rate_windows: Vec::new(),
                balance: None,
                reset_credits: None,
                quota_error: None,
                local,
            });
        }

        // Preserve local spend rows for removed/legacy/unknown providers.
        for (provider, local) in local_by_provider {
            if seen.insert(provider.clone()) {
                rows.push(ProviderUsageRow {
                    display_name: provider.clone(),
                    provider,
                    auth_kind: String::new(),
                    signed_in: false,
                    rate_windows: Vec::new(),
                    balance: None,
                    reset_credits: None,
                    quota_error: None,
                    local,
                });
            }
        }

        if refresh_quotas && self.network.online() {
            let providers = self.providers();
            let live_targets: Vec<(usize, String, Arc<dyn Provider>)> = rows
                .iter()
                .enumerate()
                .filter(|(_, row)| row.signed_in || cfg.providers.contains_key(&row.provider))
                .filter_map(|(idx, row)| {
                    let handle = providers.get(&row.provider)?;
                    Some((idx, row.provider.clone(), handle))
                })
                .take(MAX_LIVE_PROVIDERS)
                .collect();

            let results = fetch_all_live(live_targets, LIVE_FETCH_TIMEOUT).await;
            for (idx, live) in results {
                if let Some(row) = rows.get_mut(idx) {
                    row.rate_windows = live.rate_windows;
                    row.balance = live.balance;
                    row.reset_credits = live.reset_credits;
                    row.quota_error = live.quota_error;
                }
            }
        }

        sort_provider_rows(&mut rows);

        Ok(UsageOverview {
            period,
            generated_at_ms: now_ms,
            totals: breakdown.totals,
            providers: rows,
            projects: breakdown.projects,
            models: breakdown.models,
            daily: breakdown.daily,
        })
    }
}

fn include_auth_row(info: &ProviderAuthInfo, in_config: bool, has_local: bool) -> bool {
    let active_state = matches!(
        info.state,
        AuthState::Configured | AuthState::NeedsAttention { .. }
    );
    active_state || in_config || has_local
}

fn sort_provider_rows(rows: &mut [ProviderUsageRow]) {
    rows.sort_by(|a, b| {
        b.local
            .cost_usd
            .is_some()
            .cmp(&a.local.cost_usd.is_some())
            .then_with(|| {
                b.local
                    .cost_usd
                    .unwrap_or(0.0)
                    .total_cmp(&a.local.cost_usd.unwrap_or(0.0))
            })
            .then_with(|| {
                b.local
                    .input_tokens
                    .saturating_add(b.local.output_tokens)
                    .cmp(&a.local.input_tokens.saturating_add(a.local.output_tokens))
            })
            .then_with(|| b.signed_in.cmp(&a.signed_in))
            .then_with(|| a.provider.cmp(&b.provider))
    });
}

async fn fetch_all_live(
    targets: Vec<(usize, String, Arc<dyn Provider>)>,
    timeout: Duration,
) -> Vec<(usize, LiveProviderData)> {
    let futures = targets.into_iter().map(|(idx, id, provider)| async move {
        let live = fetch_provider_live(&id, provider, timeout).await;
        (idx, live)
    });
    futures::future::join_all(futures).await
}

async fn fetch_provider_live(
    provider_id: &str,
    provider: Arc<dyn Provider>,
    timeout: Duration,
) -> LiveProviderData {
    let mut data = LiveProviderData::default();
    let mut errors: Vec<String> = Vec::new();

    let limits_fut = tokio::time::timeout(timeout, provider.fetch_rate_limits());
    let balance_fut = tokio::time::timeout(timeout, provider.fetch_balance());
    let has_resets = provider.has_reset_credits();
    let resets_fut = async {
        if has_resets {
            Some(tokio::time::timeout(timeout, crate::codex_resets::list(provider.as_ref())).await)
        } else {
            None
        }
    };

    let (limits_res, balance_res, resets_res) = tokio::join!(limits_fut, balance_fut, resets_fut);

    match limits_res {
        Ok(Ok(Some(windows))) => data.rate_windows = windows,
        Ok(Ok(None)) => {}
        Ok(Err(err)) => errors.push(format!("quotas: {err}")),
        Err(_) => errors.push("quotas: timed out".to_string()),
    }

    match balance_res {
        Ok(Ok(balance)) => data.balance = balance,
        Ok(Err(err)) => errors.push(format!("balance: {err}")),
        Err(_) => errors.push("balance: timed out".to_string()),
    }

    if let Some(res) = resets_res {
        match res {
            Ok(Ok(credits)) => data.reset_credits = Some(credits),
            Ok(Err(err)) => errors.push(format!("resets: {err}")),
            Err(_) => errors.push("resets: timed out".to_string()),
        }
    }

    if !errors.is_empty() {
        log::debug!(
            "usage overview live probe for {provider_id}: {}",
            errors.join("; ")
        );
        data.quota_error = Some(truncate_chars(&errors.join("; "), MAX_QUOTA_ERROR_CHARS));
    }

    data
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod usage_tests;
