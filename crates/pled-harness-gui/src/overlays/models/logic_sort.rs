//! Provider entry assembly and catalog row sorting helpers for [`super::logic`].

use std::cmp::Ordering;
use std::collections::HashMap;

use pled_harness_i18n::t;
use pled_harness_types::{AuthState, ProviderAuthInfo};

use super::format::{effective_blended_price, effective_intelligence, effective_speed};
use super::logic::{FilteredModelRow, ProviderEntry, provider_is_local, provider_usable};
use super::types::{ModelPickerInput, ModelScope, ModelSort};

/// Provider ids in catalog order: first appearance in the model catalog, then
/// auth-only providers. Auth status arriving later never reorders catalog
/// providers — it can only append auth-only ones.
pub(super) fn collect_provider_ids(input: &ModelPickerInput) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let models = input.models.iter().map(|m| &m.route.provider);
    let auth = input.auth_providers.iter().map(|info| &info.id);
    for id in models.chain(auth) {
        if !ids.iter().any(|known| known == id) {
            ids.push(id.clone());
        }
    }
    ids
}

/// One entry per id, keeping the order of `provider_ids`.
pub(super) fn build_provider_entries(
    provider_ids: Vec<String>,
    input: &ModelPickerInput,
    auth_map: &HashMap<&str, &ProviderAuthInfo>,
    provider_counts: &HashMap<String, usize>,
) -> Vec<ProviderEntry> {
    provider_ids
        .into_iter()
        .map(|id| {
            let auth = auth_map.get(id.as_str()).copied();
            let signed_in = provider_usable(&id, auth);
            let is_local = provider_is_local(&id, auth);
            let is_transport = crate::rate_limits::is_transport_provider(&id, auth);
            let needs_attention =
                auth.is_some_and(|info| matches!(info.state, AuthState::NeedsAttention { .. }));
            let display_name = auth
                .map(|info| info.display_name.clone())
                .unwrap_or_else(|| id.clone());
            let auth_kind = auth
                .map(|info| info.auth_kind.clone())
                .unwrap_or_else(|| if is_local { "local" } else { "api_key" }.to_string());
            let auth_label = format_provider_auth_label(auth, is_local);
            let model_count = provider_counts.get(&id).copied().unwrap_or(0);
            let in_catalog = input.models.iter().any(|m| m.route.provider == id);
            let icon = input.provider_icons.get(&id).copied();
            ProviderEntry {
                id,
                display_name,
                auth_kind,
                auth_label,
                signed_in,
                needs_attention,
                is_local,
                is_transport,
                in_catalog,
                model_count,
                icon,
            }
        })
        .collect()
}

fn format_provider_auth_label(auth: Option<&ProviderAuthInfo>, is_local: bool) -> String {
    let Some(info) = auth else {
        return if is_local {
            t!("overlay-models-auth-no-key")
        } else {
            t!("overlay-models-auth-configured")
        };
    };
    match &info.state {
        AuthState::Configured => {
            if info.auth_kind == "external_cli" {
                crate::views::classify_external_cli_row(info).status_text
            } else if is_local || info.auth_kind == "local" {
                t!("overlay-models-auth-no-key")
            } else if let Some(active) = &info.active {
                t!("overlay-models-auth-signed-in", detail = active)
            } else {
                let kind = info.auth_kind.replace('_', " ");
                t!("overlay-models-auth-signed-in", detail = kind)
            }
        }
        AuthState::NeedsAttention { reason } => {
            if info.auth_kind == "external_cli" {
                crate::views::classify_external_cli_row(info).status_text
            } else if reason.trim().is_empty() {
                t!("overlay-models-auth-needs-sign-in")
            } else {
                crate::widgets::format_error_text(reason).summary
            }
        }
        AuthState::NotConfigured => {
            if info.auth_kind == "external_cli" {
                crate::views::classify_external_cli_row(info).status_text
            } else {
                t!("overlay-models-auth-signed-out")
            }
        }
    }
}

pub(super) fn sort_rows(
    rows: &mut [FilteredModelRow],
    trimmed_query: &str,
    scope: &ModelScope,
    sort: ModelSort,
    provider_rank: &HashMap<String, usize>,
    recent_positions: &HashMap<String, usize>,
) {
    if !trimmed_query.is_empty() {
        rows.sort_by(|a, b| {
            b.fuzzy_score
                .cmp(&a.fuzzy_score)
                .then_with(|| tie_break(a, b))
        });
        return;
    }

    match sort {
        ModelSort::Provider if *scope == ModelScope::Recent => {
            rows.sort_by(|a, b| {
                recent_index(a, recent_positions)
                    .cmp(&recent_index(b, recent_positions))
                    .then_with(|| tie_break(a, b))
            });
        }
        ModelSort::Provider => {
            rows.sort_by(|a, b| {
                provider_rank
                    .get(&a.model.route.provider)
                    .copied()
                    .unwrap_or(usize::MAX)
                    .cmp(
                        &provider_rank
                            .get(&b.model.route.provider)
                            .copied()
                            .unwrap_or(usize::MAX),
                    )
                    .then_with(|| tie_break(a, b))
            });
        }
        ModelSort::Coding => {
            rows.sort_by(|a, b| {
                let sa = a
                    .benchmarks
                    .as_ref()
                    .and_then(|bm| bm.coding_index)
                    .map(f64::from);
                let sb = b
                    .benchmarks
                    .as_ref()
                    .and_then(|bm| bm.coding_index)
                    .map(f64::from);
                cmp_opt_f64_desc(sa, sb).then_with(|| tie_break(a, b))
            });
        }
        ModelSort::Intelligence => {
            rows.sort_by(|a, b| {
                let sa = effective_intelligence(&a.model, a.benchmarks.as_ref()).map(f64::from);
                let sb = effective_intelligence(&b.model, b.benchmarks.as_ref()).map(f64::from);
                cmp_opt_f64_desc(sa, sb).then_with(|| tie_break(a, b))
            });
        }
        ModelSort::Speed => {
            rows.sort_by(|a, b| {
                let sa = effective_speed(&a.model, a.benchmarks.as_ref()).map(f64::from);
                let sb = effective_speed(&b.model, b.benchmarks.as_ref()).map(f64::from);
                cmp_opt_f64_desc(sa, sb).then_with(|| tie_break(a, b))
            });
        }
        ModelSort::Price => {
            rows.sort_by(|a, b| {
                let pa = effective_blended_price(&a.model, a.benchmarks.as_ref(), a.is_local);
                let pb = effective_blended_price(&b.model, b.benchmarks.as_ref(), b.is_local);
                cmp_opt_f64_asc(pa, pb).then_with(|| tie_break(a, b))
            });
        }
    }
}

pub(super) fn recent_index(
    row: &FilteredModelRow,
    recent_positions: &HashMap<String, usize>,
) -> usize {
    recent_positions
        .get(&row.route_key)
        .or_else(|| recent_positions.get(&row.model.route.model))
        .copied()
        .unwrap_or(usize::MAX)
}

fn tie_break(a: &FilteredModelRow, b: &FilteredModelRow) -> Ordering {
    b.is_favorite
        .cmp(&a.is_favorite)
        .then_with(|| a.pretty_name.cmp(&b.pretty_name))
        .then_with(|| a.route_key.cmp(&b.route_key))
}

fn cmp_opt_f64_desc(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a.filter(|v| v.is_finite()), b.filter(|v| v.is_finite())) {
        (Some(av), Some(bv)) => bv.total_cmp(&av),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn cmp_opt_f64_asc(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a.filter(|v| v.is_finite()), b.filter(|v| v.is_finite())) {
        (Some(av), Some(bv)) => av.total_cmp(&bv),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}
