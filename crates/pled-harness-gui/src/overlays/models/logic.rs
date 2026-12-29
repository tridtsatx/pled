//! Catalog filtering, sorting, scope membership, and selection navigation for
//! [`super::ModelPicker`].

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use pled_harness_app::model_catalog::{KIND_TABS, fuzzy_score};
use pled_harness_types::{
    AuthState, ModelFlags, ModelInfo, ModelKind, ModelRoute, ModelTier, ProviderAuthInfo,
};

use super::format::{
    fits_context, fuzzy_match_ranges, lookup_benchmarks, pretty_model_name, profile_summary,
};
use super::kind_sections::order_by_kind;
use super::logic_sort::{build_provider_entries, collect_provider_ids, sort_rows};
use super::types::{ModelBenchmarks, ModelFilter, ModelPickerInput, ModelScope, ModelSort};

/// A provider known to the picker (catalog or auth records), in catalog order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderEntry {
    pub id: String,
    pub display_name: String,
    pub auth_kind: String,
    pub auth_label: String,
    /// Usable right now (see [`provider_usable`]).
    pub signed_in: bool,
    pub needs_attention: bool,
    pub is_local: bool,
    pub is_transport: bool,
    /// The unfiltered model catalog has at least one model routed to it.
    pub in_catalog: bool,
    pub model_count: usize,
    /// Brand icon key (`pled_harness_types::brand::icon_key`); `None` keeps the
    /// generic cloud / server icon.
    pub icon: Option<&'static str>,
}

impl ProviderEntry {
    /// Whether the scopes sidebar / compact chips list this provider: usable and
    /// present in the catalog. Exactly these providers feed the `All` scope.
    pub fn is_listed(&self) -> bool {
        self.signed_in && self.in_catalog
    }
}

/// One prepared model row produced after filtering, fuzzy matching, and sorting.
#[derive(Clone, Debug, PartialEq)]
pub struct FilteredModelRow {
    pub model: ModelInfo,
    pub pretty_name: String,
    pub route_key: String,
    pub provider_name: String,
    /// The daemon's rating of the model.
    pub profile: Option<ModelTier>,
    pub is_current: bool,
    pub is_favorite: bool,
    pub is_zdr: bool,
    pub is_recent: bool,
    pub is_local: bool,
    pub is_transport: bool,
    pub fits_context: bool,
    pub fuzzy_score: i32,
    pub name_highlights: Vec<Range<usize>>,
    pub id_highlights: Vec<Range<usize>>,
    pub benchmarks: Option<ModelBenchmarks>,
}

/// Complete computed view-model snapshot for the picker body.
#[derive(Clone, Debug, Default)]
pub struct CatalogSnapshot {
    pub rows: Vec<FilteredModelRow>,
    pub providers: Vec<ProviderEntry>,
    pub recent_count: usize,
    pub favourites_count: usize,
    pub all_count: usize,
    pub available_kinds: Vec<ModelKind>,
}

/// Returns whether `provider_id` is usable right now according to `auth`.
///
/// Providers without an auth record count as usable so catalogs without auth
/// metadata (custom config providers) remain usable — except the external-CLI
/// loop transports: their status is unknown until the daemon's background CLI
/// probe reports it, so they stay hidden rather than appear and then vanish.
pub fn provider_usable(provider_id: &str, auth: Option<&ProviderAuthInfo>) -> bool {
    match auth {
        Some(info) => matches!(info.state, AuthState::Configured),
        None => !crate::rate_limits::is_transport_provider_id(provider_id),
    }
}

/// Whether `scope` can stay selected: fixed scopes always, a provider scope only
/// while that provider is listed.
pub fn scope_is_listed(scope: &ModelScope, providers: &[ProviderEntry]) -> bool {
    match scope {
        ModelScope::Recent | ModelScope::Favourites | ModelScope::All => true,
        ModelScope::Provider(id) => providers.iter().any(|p| &p.id == id && p.is_listed()),
    }
}

/// Returns whether `provider` runs locally (e.g. Ollama / LM Studio).
pub fn provider_is_local(provider_id: &str, auth: Option<&ProviderAuthInfo>) -> bool {
    if auth.is_some_and(|info| info.auth_kind == "local") {
        return true;
    }
    matches!(
        provider_id.to_ascii_lowercase().as_str(),
        "ollama" | "lmstudio" | "lm_studio" | "local"
    )
}

/// Returns `true` when `model` belongs to `scope`.
pub fn in_scope(
    model: &ModelInfo,
    scope: &ModelScope,
    is_favorite: bool,
    is_recent: bool,
    signed_in: bool,
) -> bool {
    match scope {
        ModelScope::Recent => signed_in && is_recent,
        ModelScope::Favourites => signed_in && is_favorite,
        ModelScope::All => signed_in,
        ModelScope::Provider(provider) => model.route.provider == *provider,
    }
}

/// Effective policy wins; user trust applies only to unknown policy outside
/// strict (`privacy.zdr_only`) mode.
pub fn is_zdr_model(model: &ModelInfo, user_flag: bool, strict: bool) -> bool {
    ModelFlags {
        zdr_capable: user_flag,
        ..Default::default()
    }
    .allows_zdr(model.privacy.zdr, strict)
}

/// Checks whether `model` satisfies every active filter pill, `kind`, and `zdr_only`.
pub fn matches_filters(
    model: &ModelInfo,
    filters: &HashSet<ModelFilter>,
    kind_filter: Option<ModelKind>,
    zdr_only: bool,
    is_zdr: bool,
    context_tokens: u32,
) -> bool {
    if let Some(kind) = kind_filter
        && model.kind != kind
    {
        return false;
    }
    if zdr_only && !is_zdr {
        return false;
    }
    let is_fusion = pled_harness_types::is_fusion_route(&model.route);
    for filter in filters {
        let passes = match filter {
            ModelFilter::Frontier
            | ModelFilter::Standard
            | ModelFilter::Flash
            | ModelFilter::Nano => is_fusion || model.tier == filter.tier(),
            ModelFilter::Zdr => is_zdr,
            ModelFilter::Vision => model.supports_vision,
            ModelFilter::FitsContext => fits_context(model, context_tokens),
        };
        if !passes {
            return false;
        }
    }
    true
}

/// Builds the full filtered + sorted catalog snapshot and sidebar provider summaries.
pub fn build_catalog_snapshot(
    input: &ModelPickerInput,
    query: &str,
    scope: &ModelScope,
    filters: &HashSet<ModelFilter>,
    kind_filter: Option<ModelKind>,
    sort: ModelSort,
) -> CatalogSnapshot {
    let trimmed_query = query.trim();
    let auth_map: HashMap<&str, &ProviderAuthInfo> = input
        .auth_providers
        .iter()
        .map(|info| (info.id.as_str(), info))
        .collect();
    let recent_positions: HashMap<String, usize> = input
        .recent_models
        .iter()
        .enumerate()
        .map(|(ix, route)| (route.clone(), ix))
        .collect();

    let provider_ids = collect_provider_ids(input);
    let provider_rank: HashMap<String, usize> = provider_ids
        .iter()
        .enumerate()
        .map(|(ix, id)| (id.clone(), ix))
        .collect();
    let available_kinds: Vec<ModelKind> = KIND_TABS
        .iter()
        .flatten()
        .copied()
        .filter(|kind| input.models.iter().any(|m| m.kind == *kind))
        .collect();

    let mut matched_all: Vec<FilteredModelRow> = Vec::new();
    let mut provider_counts: HashMap<String, usize> = HashMap::new();
    let mut recent_count = 0usize;
    let mut favourites_count = 0usize;
    let mut all_count = 0usize;

    for model in &input.models {
        let provider_id = model.route.provider.as_str();
        let auth = auth_map.get(provider_id).copied();
        let signed_in = provider_usable(provider_id, auth);
        let is_local = provider_is_local(provider_id, auth);
        let is_transport = crate::rate_limits::is_transport_provider(provider_id, auth);
        let route_key = model.route.to_string();
        let flags = input.flags.get(&route_key).copied().unwrap_or_default();

        let is_zdr = is_zdr_model(model, flags.zdr_capable, input.strict_zdr);
        if !matches_filters(
            model,
            filters,
            kind_filter,
            input.zdr_only || input.strict_zdr,
            is_zdr,
            input.context_tokens,
        ) {
            continue;
        }

        let pretty_name = pretty_model_name(model);
        let provider_name = auth
            .map(|info| info.display_name.clone())
            .unwrap_or_else(|| provider_id.to_string());
        let profile = model.tier;

        let Some((score, name_highlights, id_highlights)) = score_model_query(
            trimmed_query,
            &pretty_name,
            &model.route.model,
            &route_key,
            &provider_name,
            profile,
        ) else {
            continue;
        };

        let is_recent = recent_positions.contains_key(&route_key)
            || recent_positions.contains_key(&model.route.model);
        let is_favorite = flags.favorite;

        if signed_in {
            all_count += 1;
            if is_recent {
                recent_count += 1;
            }
            if is_favorite {
                favourites_count += 1;
            }
            *provider_counts.entry(provider_id.to_string()).or_insert(0) += 1;
        }

        if !in_scope(model, scope, is_favorite, is_recent, signed_in) {
            continue;
        }

        let is_current = input
            .current_model
            .as_ref()
            .is_some_and(|cur| cur == &model.route);
        let benchmarks = lookup_benchmarks(&input.benchmarks, model).cloned();

        matched_all.push(FilteredModelRow {
            model: model.clone(),
            pretty_name,
            route_key,
            provider_name,
            profile,
            is_current,
            is_favorite,
            is_zdr,
            is_recent,
            is_local,
            is_transport,
            fits_context: fits_context(model, input.context_tokens),
            fuzzy_score: score,
            name_highlights,
            id_highlights,
            benchmarks,
        });
    }

    sort_rows(
        &mut matched_all,
        trimmed_query,
        scope,
        sort,
        &provider_rank,
        &recent_positions,
    );
    order_by_kind(&mut matched_all, kind_filter);
    let providers = build_provider_entries(provider_ids, input, &auth_map, &provider_counts);

    CatalogSnapshot {
        rows: matched_all,
        providers,
        recent_count,
        favourites_count,
        all_count,
        available_kinds,
    }
}

type QueryMatch = (i32, Vec<Range<usize>>, Vec<Range<usize>>);

/// Added to the score of a row whose own name or model id matched, so every such row ranks above
/// rows found only through the provider (route prefix or display name) or the profile.
const MODEL_MATCH_TIER: i32 = 1 << 20;

fn score_model_query(
    trimmed_query: &str,
    pretty_name: &str,
    model_id: &str,
    route_key: &str,
    provider_name: &str,
    profile: Option<ModelTier>,
) -> Option<QueryMatch> {
    if trimmed_query.is_empty() {
        return Some((0, Vec::new(), Vec::new()));
    }
    let name_match = fuzzy_match_ranges(trimmed_query, pretty_name);
    let id_match = fuzzy_match_ranges(trimmed_query, route_key);
    let model_score = [
        name_match.as_ref().map(|(s, _)| *s),
        fuzzy_score(trimmed_query, model_id),
    ]
    .into_iter()
    .flatten()
    .max();

    let best = match model_score {
        Some(score) => MODEL_MATCH_TIER + score,
        None => [
            id_match.as_ref().map(|(s, _)| *s),
            fuzzy_score(trimmed_query, provider_name),
            fuzzy_score(trimmed_query, &profile_summary(profile).localized_name()),
        ]
        .into_iter()
        .flatten()
        .max()?,
    };

    Some((
        best,
        name_match.map(|(_, r)| r).unwrap_or_default(),
        id_match.map(|(_, r)| r).unwrap_or_default(),
    ))
}

/// Steps the selected route in `rows` by `delta` (`+1` or `-1`), wrapping around.
pub fn step_selection(
    current: Option<&ModelRoute>,
    rows: &[FilteredModelRow],
    delta: isize,
) -> Option<ModelRoute> {
    if rows.is_empty() {
        return None;
    }
    let idx = current
        .and_then(|route| rows.iter().position(|r| &r.model.route == route))
        .unwrap_or(0) as isize;
    let len = rows.len() as isize;
    let next = (idx + delta).rem_euclid(len) as usize;
    rows.get(next).map(|r| r.model.route.clone())
}

/// Finds the list index of `current` inside `rows`, falling back to `0` when non-empty.
pub fn resolve_selection(current: Option<&ModelRoute>, rows: &[FilteredModelRow]) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    Some(
        current
            .and_then(|route| rows.iter().position(|r| &r.model.route == route))
            .unwrap_or(0),
    )
}

/// Cycles `ModelScope` through `[Recent, Favourites, All, ...listed_providers]`.
pub fn step_scope(current: &ModelScope, providers: &[ProviderEntry], delta: isize) -> ModelScope {
    let mut ring = vec![ModelScope::Recent, ModelScope::Favourites, ModelScope::All];
    for provider in providers {
        if provider.is_listed() {
            ring.push(ModelScope::Provider(provider.id.clone()));
        }
    }
    let len = ring.len() as isize;
    match ring.iter().position(|s| s == current) {
        Some(idx) => {
            let next = (idx as isize + delta).rem_euclid(len) as usize;
            ring[next].clone()
        }
        None => {
            if delta >= 0 {
                ring[0].clone()
            } else {
                ring[ring.len() - 1].clone()
            }
        }
    }
}
