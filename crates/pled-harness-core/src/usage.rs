//! `/usage` overview: combines local SQLite spend/token rollups with bounded,
//! concurrent live quota, credit balance, and reset-credit fetches across
//! configured/signed-in providers.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use pled_harness_provider::Provider;
use pled_harness_provider::reference::ReferenceIndex;
use pled_harness_store::RouteUsageBucket;
use pled_harness_types::protocol::{AuthState, ProviderAuthInfo, RateWindowInfo};
use pled_harness_types::reset_credits::ResetCredits;
use pled_harness_types::stream::Usage;
use pled_harness_types::usage_overview::{
    DailyUsagePoint, ModelUsageRow, ProviderBalanceInfo, ProviderUsageRow, UsageOverview,
    UsagePeriod, UsageRollup,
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
        let mut breakdown = self.deps.store.usage_breakdown(period, now_ms).await?;

        // Retroactively compute reference API-equivalent estimates & cache savings
        // from the in-memory reference catalog (zero SCHEMA_VERSION bump).
        let ref_index = self.providers().reference().snapshot();
        let heatmap_daily = apply_api_estimates(
            &mut breakdown.totals,
            &mut breakdown.providers,
            &mut breakdown.models,
            &mut breakdown.projects,
            &mut breakdown.daily,
            &breakdown.day_routes,
            &breakdown.project_routes,
            &breakdown.heatmap_day_routes,
            ref_index.as_deref(),
        );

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
            heatmap_daily,
        })
    }
}

fn bucket_estimate(
    bucket: &RouteUsageBucket,
    ref_index: Option<&ReferenceIndex>,
) -> (Option<f64>, Option<f64>, bool) {
    let Some(index) = ref_index else {
        return (None, None, false);
    };
    let Some(pricing) = index.reference_api_price(&bucket.provider, &bucket.model) else {
        return (None, None, false);
    };
    let step = pricing.prices_at(0);
    let est = if bucket.unbilled_input > 0
        || bucket.unbilled_output > 0
        || bucket.unbilled_cache_read > 0
        || bucket.unbilled_cache_write > 0
    {
        let u = Usage {
            input_tokens: bucket.unbilled_input,
            output_tokens: bucket.unbilled_output,
            cache_read_tokens: bucket.unbilled_cache_read,
            cache_write_tokens: bucket.unbilled_cache_write,
            reasoning_tokens: 0,
        };
        let cost = step.cost_usd(&u);
        (cost.is_finite() && cost > 0.0).then_some(cost)
    } else {
        None
    };
    let savings = if bucket.totals.cache_read_tokens > 0 && step.input_per_m > step.cache_read_per_m
    {
        let saved = (bucket.totals.cache_read_tokens as f64 / 1_000_000.0)
            * (step.input_per_m - step.cache_read_per_m);
        (saved.is_finite() && saved > 0.0).then_some(saved)
    } else {
        None
    };
    (est, savings, est.is_some())
}

fn add_opt(dst: &mut Option<f64>, val: Option<f64>) {
    if let Some(v) = val.filter(|v| v.is_finite() && *v > 0.0) {
        *dst.get_or_insert(0.0) += v;
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_api_estimates(
    totals: &mut UsageRollup,
    providers: &mut [pled_harness_store::LocalProviderRollup],
    models: &mut [ModelUsageRow],
    projects: &mut [pled_harness_types::ProjectUsageRow],
    daily: &mut [DailyUsagePoint],
    day_routes: &[RouteUsageBucket],
    project_routes: &[RouteUsageBucket],
    heatmap_day_routes: &[RouteUsageBucket],
    ref_index: Option<&ReferenceIndex>,
) -> Vec<DailyUsagePoint> {
    if !day_routes.is_empty() {
        let mut est_total = None;
        let mut sav_total = None;
        let mut priced_unbilled_total = 0u64;
        let mut by_provider: BTreeMap<&str, (Option<f64>, Option<f64>, u64)> = BTreeMap::new();
        let mut by_model: BTreeMap<&str, (Option<f64>, Option<f64>, u64)> = BTreeMap::new();
        let mut by_day: BTreeMap<&str, (Option<f64>, Option<f64>, u64)> = BTreeMap::new();

        for b in day_routes {
            let (est, sav, priced_unbilled) = bucket_estimate(b, ref_index);
            let priced_unp = if priced_unbilled {
                b.totals.unpriced_requests
            } else {
                0
            };
            add_opt(&mut est_total, est);
            add_opt(&mut sav_total, sav);
            priced_unbilled_total = priced_unbilled_total.saturating_add(priced_unp);

            let p = by_provider.entry(b.provider.as_str()).or_default();
            add_opt(&mut p.0, est);
            add_opt(&mut p.1, sav);
            p.2 = p.2.saturating_add(priced_unp);

            let m = by_model.entry(b.route.as_str()).or_default();
            add_opt(&mut m.0, est);
            add_opt(&mut m.1, sav);
            m.2 = m.2.saturating_add(priced_unp);

            let d = by_day.entry(b.day.as_str()).or_default();
            add_opt(&mut d.0, est);
            add_opt(&mut d.1, sav);
            d.2 = d.2.saturating_add(priced_unp);
        }

        totals.estimated_api_cost_usd = est_total;
        totals.cache_savings_usd = sav_total;
        totals.unpriced_requests = totals
            .unpriced_requests
            .saturating_sub(priced_unbilled_total);

        for row in providers.iter_mut() {
            if let Some((est, sav, priced_unp)) = by_provider.get(row.provider.as_str()) {
                row.totals.estimated_api_cost_usd = *est;
                row.totals.cache_savings_usd = *sav;
                row.totals.unpriced_requests =
                    row.totals.unpriced_requests.saturating_sub(*priced_unp);
            }
        }
        for row in models.iter_mut() {
            if let Some((est, sav, priced_unp)) = by_model.get(row.route.as_str()) {
                row.totals.estimated_api_cost_usd = *est;
                row.totals.cache_savings_usd = *sav;
                row.totals.unpriced_requests =
                    row.totals.unpriced_requests.saturating_sub(*priced_unp);
            }
        }
        for pt in daily.iter_mut() {
            if let Some((est, sav, priced_unp)) = by_day.get(pt.day.as_str()) {
                pt.totals.estimated_api_cost_usd = *est;
                pt.totals.cache_savings_usd = *sav;
                pt.totals.unpriced_requests =
                    pt.totals.unpriced_requests.saturating_sub(*priced_unp);
            }
        }
    }

    if !project_routes.is_empty() {
        let mut by_cwd: BTreeMap<&str, (Option<f64>, Option<f64>, u64)> = BTreeMap::new();
        for b in project_routes {
            let (est, sav, priced_unbilled) = bucket_estimate(b, ref_index);
            let priced_unp = if priced_unbilled {
                b.totals.unpriced_requests
            } else {
                0
            };
            let entry = by_cwd.entry(b.cwd.as_str()).or_default();
            add_opt(&mut entry.0, est);
            add_opt(&mut entry.1, sav);
            entry.2 = entry.2.saturating_add(priced_unp);
        }
        for proj in projects.iter_mut() {
            if let Some((est, sav, priced_unp)) = by_cwd.get(proj.cwd.as_str()) {
                proj.totals.estimated_api_cost_usd = *est;
                proj.totals.cache_savings_usd = *sav;
                proj.totals.unpriced_requests =
                    proj.totals.unpriced_requests.saturating_sub(*priced_unp);
            }
        }
    }

    models.sort_by(|a, b| {
        let ca = effective_cost(&a.totals);
        let cb = effective_cost(&b.totals);
        cb.is_some()
            .cmp(&ca.is_some())
            .then_with(|| cb.unwrap_or(0.0).total_cmp(&ca.unwrap_or(0.0)))
            .then_with(|| {
                b.totals
                    .input_tokens
                    .saturating_add(b.totals.output_tokens)
                    .cmp(&a.totals.input_tokens.saturating_add(a.totals.output_tokens))
            })
            .then_with(|| a.route.cmp(&b.route))
    });
    projects.sort_by(|a, b| {
        let ca = effective_cost(&a.totals);
        let cb = effective_cost(&b.totals);
        cb.is_some()
            .cmp(&ca.is_some())
            .then_with(|| cb.unwrap_or(0.0).total_cmp(&ca.unwrap_or(0.0)))
            .then_with(|| {
                b.totals
                    .input_tokens
                    .saturating_add(b.totals.output_tokens)
                    .cmp(&a.totals.input_tokens.saturating_add(a.totals.output_tokens))
            })
            .then_with(|| a.cwd.cmp(&b.cwd))
    });

    let mut hm_map: BTreeMap<String, UsageRollup> = BTreeMap::new();
    for b in heatmap_day_routes {
        let (est, sav, priced_unbilled) = bucket_estimate(b, ref_index);
        let true_unpriced = if priced_unbilled {
            0
        } else {
            b.totals.unpriced_requests
        };
        let dst = hm_map.entry(b.day.clone()).or_default();
        dst.input_tokens = dst.input_tokens.saturating_add(b.totals.input_tokens);
        dst.output_tokens = dst.output_tokens.saturating_add(b.totals.output_tokens);
        dst.reasoning_tokens = dst
            .reasoning_tokens
            .saturating_add(b.totals.reasoning_tokens);
        dst.cache_read_tokens = dst
            .cache_read_tokens
            .saturating_add(b.totals.cache_read_tokens);
        dst.cache_write_tokens = dst
            .cache_write_tokens
            .saturating_add(b.totals.cache_write_tokens);
        dst.requests = dst.requests.saturating_add(b.totals.requests);
        dst.unpriced_requests = dst.unpriced_requests.saturating_add(true_unpriced);
        add_opt(&mut dst.cost_usd, b.totals.cost_usd);
        add_opt(&mut dst.estimated_api_cost_usd, est);
        add_opt(&mut dst.cache_savings_usd, sav);
    }
    hm_map
        .into_iter()
        .map(|(day, totals)| DailyUsagePoint { day, totals })
        .collect()
}

fn include_auth_row(info: &ProviderAuthInfo, in_config: bool, has_local: bool) -> bool {
    let active_state = matches!(
        info.state,
        AuthState::Configured | AuthState::NeedsAttention { .. }
    );
    active_state || in_config || has_local
}

fn effective_cost(r: &UsageRollup) -> Option<f64> {
    match (r.cost_usd, r.estimated_api_cost_usd) {
        (Some(a), Some(b)) => Some(a + b),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn sort_provider_rows(rows: &mut [ProviderUsageRow]) {
    rows.sort_by(|a, b| {
        let ca = effective_cost(&a.local);
        let cb = effective_cost(&b.local);
        cb.is_some()
            .cmp(&ca.is_some())
            .then_with(|| cb.unwrap_or(0.0).total_cmp(&ca.unwrap_or(0.0)))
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
