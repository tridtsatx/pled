//! Cross-session SQLite usage and spend rollups for the `/usage` overview.
//!
//! Uses schema v25's `idx_usage_created_at` when bounded by a `since_ms`
//! timestamp, preserves `u.input`'s inclusive semantics (`cache_read` and
//! `cache_write` are subsets of `input`, never added on top), and falls back
//! through `COALESCE(NULLIF(u.route, ''), NULLIF(u.economy_route, ''), NULLIF(a.model, ''), NULLIF(s.model, ''), 'unknown')`
//! so legacy turns and rows without an `agents` entry are neither dropped nor
//! misattributed.

use std::collections::HashMap;

use pled_harness_types::{
    DailyUsagePoint, ModelRoute, ModelUsageRow, ProjectUsageRow, UsagePeriod, UsageRollup,
};
use rusqlite::{Connection, Row, params};

use crate::{Store, StoreError};

#[cfg(test)]
#[path = "provider_usage_tests.rs"]
mod provider_usage_tests;

const MS_PER_DAY: u64 = 86_400_000;
const MAX_ROUTE_SCAN: usize = 1_000;
const MAX_MODEL_ROWS: usize = 200;
const MAX_PROVIDER_ROWS: usize = 100;
const MAX_PROJECT_ROWS: usize = 200;
const MAX_DAILY_POINTS: usize = 400;

const ROLLUP_SELECT: &str = "\
    COALESCE(SUM(u.input), 0), \
    COALESCE(SUM(u.output), 0), \
    COALESCE(SUM(u.reasoning), 0), \
    COALESCE(SUM(u.cache_read), 0), \
    COALESCE(SUM(u.cache_write), 0), \
    COALESCE(SUM(u.requests), 0), \
    COALESCE(SUM(COALESCE(u.unpriced_requests, u.cost_usd IS NULL AND (u.input + u.output) > 0)), 0), \
    SUM(u.cost_usd), \
    COUNT(u.cost_usd)";

const UNBILLED_SELECT: &str = "\
    COALESCE(SUM(CASE WHEN u.cost_usd IS NULL THEN u.input ELSE 0 END), 0), \
    COALESCE(SUM(CASE WHEN u.cost_usd IS NULL THEN u.output ELSE 0 END), 0), \
    COALESCE(SUM(CASE WHEN u.cost_usd IS NULL THEN u.cache_read ELSE 0 END), 0), \
    COALESCE(SUM(CASE WHEN u.cost_usd IS NULL THEN u.cache_write ELSE 0 END), 0)";

const ROUTE_EXPR: &str = "COALESCE(NULLIF(u.route, ''), NULLIF(u.economy_route, ''), \
    NULLIF(a.model, ''), NULLIF(s.model, ''), 'unknown')";

/// Per-route unbilled token slice alongside its full rollup, used by `Core::usage_overview`
/// to compute retroactive API-equivalent estimates without bumping `SCHEMA_VERSION`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RouteUsageBucket {
    pub day: String,
    pub cwd: String,
    pub route: String,
    pub provider: String,
    pub model: String,
    pub totals: UsageRollup,
    pub unbilled_input: u64,
    pub unbilled_output: u64,
    pub unbilled_cache_read: u64,
    pub unbilled_cache_write: u64,
}

/// Local SQLite spend and token totals for a single provider key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalProviderRollup {
    pub provider: String,
    pub totals: UsageRollup,
}

/// Complete bounded local SQLite breakdown backing `UsageOverview`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalUsageBreakdown {
    pub period: UsagePeriod,
    pub since_ms: Option<u64>,
    pub totals: UsageRollup,
    pub providers: Vec<LocalProviderRollup>,
    pub projects: Vec<ProjectUsageRow>,
    pub models: Vec<ModelUsageRow>,
    pub daily: Vec<DailyUsagePoint>,
    /// Route-grouped buckets for the selected period (`day` + `route`).
    pub day_routes: Vec<RouteUsageBucket>,
    /// Route-grouped buckets for the selected period (`cwd` + `route`).
    pub project_routes: Vec<RouteUsageBucket>,
    /// Route-grouped buckets across up to 365 trailing local calendar days for the heatmap.
    pub heatmap_day_routes: Vec<RouteUsageBucket>,
}

/// Compute the inclusive epoch-ms lower bound for `period` relative to `now_ms`.
/// `Today` resolves to the start of `now_ms`'s local calendar day via SQLite.
pub fn usage_period_since_ms(
    conn: &Connection,
    period: UsagePeriod,
    now_ms: u64,
) -> Result<Option<u64>, StoreError> {
    match period {
        UsagePeriod::AllTime => Ok(None),
        UsagePeriod::Days7 => Ok(Some(now_ms.saturating_sub(7 * MS_PER_DAY))),
        UsagePeriod::Days30 => Ok(Some(now_ms.saturating_sub(30 * MS_PER_DAY))),
        UsagePeriod::Today => {
            let now_i64 = i64::try_from(now_ms).unwrap_or(i64::MAX);
            let start_ms: i64 = conn.query_row(
                "SELECT CAST(strftime('%s', ?1 / 1000.0, 'unixepoch', 'localtime', 'start of day', 'utc') AS INTEGER) * 1000;",
                [now_i64],
                |row| row.get(0),
            )?;
            Ok(Some(start_ms.max(0) as u64))
        }
    }
}

/// Aggregate overall token, request, unpriced, and cost totals since `since_ms`.
pub fn usage_rollup_since(
    conn: &Connection,
    since_ms: Option<u64>,
) -> Result<UsageRollup, StoreError> {
    let sql = match since_ms {
        Some(_) => format!("SELECT {ROLLUP_SELECT} FROM usage u WHERE u.created_at >= ?1;"),
        None => format!("SELECT {ROLLUP_SELECT} FROM usage u;"),
    };
    let mut stmt = conn.prepare_cached(&sql)?;
    match since_ms {
        Some(ms) => {
            let since_i64 = i64::try_from(ms).unwrap_or(i64::MAX);
            Ok(stmt.query_row([since_i64], |row| read_rollup(row, 0))?)
        }
        None => Ok(stmt.query_row([], |row| read_rollup(row, 0))?),
    }
}

/// Aggregate local usage totals and provider/model/project/daily breakdowns for `period`.
pub fn usage_breakdown(
    conn: &Connection,
    period: UsagePeriod,
    now_ms: u64,
) -> Result<LocalUsageBreakdown, StoreError> {
    let since_ms = usage_period_since_ms(conn, period, now_ms)?;
    let mut breakdown = usage_breakdown_since(conn, period, since_ms)?;
    let heatmap_since = now_ms.saturating_sub(365 * MS_PER_DAY);
    breakdown.heatmap_day_routes = query_day_routes(conn, Some(heatmap_since))?;
    Ok(breakdown)
}

/// Aggregate local usage totals and breakdowns starting at an explicit `since_ms`.
pub fn usage_breakdown_since(
    conn: &Connection,
    period: UsagePeriod,
    since_ms: Option<u64>,
) -> Result<LocalUsageBreakdown, StoreError> {
    let totals = usage_rollup_since(conn, since_ms)?;
    let (providers, models) = query_models_and_providers(conn, since_ms)?;
    let projects = query_projects(conn, since_ms)?;
    let daily = query_daily(conn, since_ms)?;
    let day_routes = query_day_routes(conn, since_ms)?;
    let project_routes = query_project_routes(conn, since_ms)?;
    Ok(LocalUsageBreakdown {
        period,
        since_ms,
        totals,
        providers,
        projects,
        models,
        daily,
        day_routes,
        project_routes,
        heatmap_day_routes: Vec::new(),
    })
}

fn query_day_routes(
    conn: &Connection,
    since_ms: Option<u64>,
) -> Result<Vec<RouteUsageBucket>, StoreError> {
    let where_clause = if since_ms.is_some() {
        "WHERE u.created_at >= ?1 "
    } else {
        ""
    };
    let sql = format!(
        "SELECT strftime('%Y-%m-%d', u.created_at / 1000, 'unixepoch', 'localtime') AS day, \
         {ROUTE_EXPR} AS resolved_route, {ROLLUP_SELECT}, {UNBILLED_SELECT} \
         FROM usage u \
         LEFT JOIN sessions s ON s.id = u.session_id \
         LEFT JOIN agents a ON a.session_id = u.session_id AND a.id = u.agent_id \
         {where_clause}\
         GROUP BY day, resolved_route \
         ORDER BY day DESC, resolved_route ASC \
         LIMIT 8000;"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let map_row = |row: &Row<'_>| {
        let day: String = row.get::<_, Option<String>>(0)?.unwrap_or_default();
        let route: String = row.get(1)?;
        let totals = read_rollup(row, 2)?;
        let (provider, model) = split_route(&route);
        Ok(RouteUsageBucket {
            day,
            cwd: String::new(),
            route,
            provider,
            model,
            totals,
            unbilled_input: row.get::<_, i64>(11)?.max(0) as u64,
            unbilled_output: row.get::<_, i64>(12)?.max(0) as u64,
            unbilled_cache_read: row.get::<_, i64>(13)?.max(0) as u64,
            unbilled_cache_write: row.get::<_, i64>(14)?.max(0) as u64,
        })
    };
    match since_ms {
        Some(ms) => {
            let since_i64 = i64::try_from(ms).unwrap_or(i64::MAX);
            Ok(stmt
                .query_map([since_i64], map_row)?
                .collect::<Result<Vec<_>, _>>()?)
        }
        None => Ok(stmt
            .query_map([], map_row)?
            .collect::<Result<Vec<_>, _>>()?),
    }
}

fn query_project_routes(
    conn: &Connection,
    since_ms: Option<u64>,
) -> Result<Vec<RouteUsageBucket>, StoreError> {
    let where_clause = if since_ms.is_some() {
        "WHERE u.created_at >= ?1 "
    } else {
        ""
    };
    let sql = format!(
        "SELECT COALESCE(s.cwd, '') AS project_cwd, \
         {ROUTE_EXPR} AS resolved_route, {ROLLUP_SELECT}, {UNBILLED_SELECT} \
         FROM usage u \
         LEFT JOIN sessions s ON s.id = u.session_id \
         LEFT JOIN agents a ON a.session_id = u.session_id AND a.id = u.agent_id \
         {where_clause}\
         GROUP BY project_cwd, resolved_route \
         ORDER BY SUM(u.cost_usd) DESC, (COALESCE(SUM(u.input), 0) + COALESCE(SUM(u.output), 0)) DESC, project_cwd ASC, resolved_route ASC \
         LIMIT 4000;"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let map_row = |row: &Row<'_>| {
        let cwd: String = row.get(0)?;
        let route: String = row.get(1)?;
        let totals = read_rollup(row, 2)?;
        let (provider, model) = split_route(&route);
        Ok(RouteUsageBucket {
            day: String::new(),
            cwd,
            route,
            provider,
            model,
            totals,
            unbilled_input: row.get::<_, i64>(11)?.max(0) as u64,
            unbilled_output: row.get::<_, i64>(12)?.max(0) as u64,
            unbilled_cache_read: row.get::<_, i64>(13)?.max(0) as u64,
            unbilled_cache_write: row.get::<_, i64>(14)?.max(0) as u64,
        })
    };
    match since_ms {
        Some(ms) => {
            let since_i64 = i64::try_from(ms).unwrap_or(i64::MAX);
            Ok(stmt
                .query_map([since_i64], map_row)?
                .collect::<Result<Vec<_>, _>>()?)
        }
        None => Ok(stmt
            .query_map([], map_row)?
            .collect::<Result<Vec<_>, _>>()?),
    }
}

fn query_models_and_providers(
    conn: &Connection,
    since_ms: Option<u64>,
) -> Result<(Vec<LocalProviderRollup>, Vec<ModelUsageRow>), StoreError> {
    let where_clause = if since_ms.is_some() {
        "WHERE u.created_at >= ?1 "
    } else {
        ""
    };
    let limit_param = if since_ms.is_some() { "?2" } else { "?1" };
    let sql = format!(
        "SELECT {ROUTE_EXPR} AS resolved_route, {ROLLUP_SELECT} \
         FROM usage u \
         LEFT JOIN sessions s ON s.id = u.session_id \
         LEFT JOIN agents a ON a.session_id = u.session_id AND a.id = u.agent_id \
         {where_clause}\
         GROUP BY resolved_route \
         ORDER BY SUM(u.cost_usd) DESC, (COALESCE(SUM(u.input), 0) + COALESCE(SUM(u.output), 0)) DESC, resolved_route ASC \
         LIMIT {limit_param};"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let map_row = |row: &Row<'_>| {
        let route: String = row.get(0)?;
        let totals = read_rollup(row, 1)?;
        let (provider, model) = split_route(&route);
        Ok(ModelUsageRow {
            route,
            provider,
            model,
            totals,
        })
    };
    let mut models: Vec<ModelUsageRow> = match since_ms {
        Some(ms) => {
            let since_i64 = i64::try_from(ms).unwrap_or(i64::MAX);
            stmt.query_map(params![since_i64, MAX_ROUTE_SCAN as i64], map_row)?
                .collect::<Result<Vec<_>, _>>()?
        }
        None => stmt
            .query_map([MAX_ROUTE_SCAN as i64], map_row)?
            .collect::<Result<Vec<_>, _>>()?,
    };

    let mut by_provider: HashMap<String, UsageRollup> = HashMap::new();
    for row in &models {
        let entry = by_provider.entry(row.provider.clone()).or_default();
        merge_rollup(entry, &row.totals);
    }
    let mut providers: Vec<LocalProviderRollup> = by_provider
        .into_iter()
        .map(|(provider, totals)| LocalProviderRollup { provider, totals })
        .collect();
    providers.sort_by(|a, b| {
        cmp_rollup_desc(&a.totals, &b.totals).then_with(|| a.provider.cmp(&b.provider))
    });
    providers.truncate(MAX_PROVIDER_ROWS);

    models
        .sort_by(|a, b| cmp_rollup_desc(&a.totals, &b.totals).then_with(|| a.route.cmp(&b.route)));
    models.truncate(MAX_MODEL_ROWS);

    Ok((providers, models))
}

fn query_projects(
    conn: &Connection,
    since_ms: Option<u64>,
) -> Result<Vec<ProjectUsageRow>, StoreError> {
    let where_clause = if since_ms.is_some() {
        "WHERE u.created_at >= ?1 "
    } else {
        ""
    };
    let limit_param = if since_ms.is_some() { "?2" } else { "?1" };
    let sql = format!(
        "SELECT COALESCE(s.cwd, '') AS project_cwd, COUNT(DISTINCT u.session_id), {ROLLUP_SELECT} \
         FROM usage u \
         LEFT JOIN sessions s ON s.id = u.session_id \
         {where_clause}\
         GROUP BY project_cwd \
         ORDER BY SUM(u.cost_usd) DESC, (COALESCE(SUM(u.input), 0) + COALESCE(SUM(u.output), 0)) DESC, project_cwd ASC \
         LIMIT {limit_param};"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let map_row = |row: &Row<'_>| {
        let cwd: String = row.get(0)?;
        let sessions = row.get::<_, i64>(1)?.max(0) as u64;
        let totals = read_rollup(row, 2)?;
        Ok(ProjectUsageRow {
            cwd,
            sessions,
            totals,
        })
    };
    let mut projects: Vec<ProjectUsageRow> = match since_ms {
        Some(ms) => {
            let since_i64 = i64::try_from(ms).unwrap_or(i64::MAX);
            stmt.query_map(params![since_i64, MAX_PROJECT_ROWS as i64], map_row)?
                .collect::<Result<Vec<_>, _>>()?
        }
        None => stmt
            .query_map([MAX_PROJECT_ROWS as i64], map_row)?
            .collect::<Result<Vec<_>, _>>()?,
    };
    projects.sort_by(|a, b| cmp_rollup_desc(&a.totals, &b.totals).then_with(|| a.cwd.cmp(&b.cwd)));
    Ok(projects)
}

fn query_daily(
    conn: &Connection,
    since_ms: Option<u64>,
) -> Result<Vec<DailyUsagePoint>, StoreError> {
    let where_clause = if since_ms.is_some() {
        "WHERE u.created_at >= ?1 "
    } else {
        ""
    };
    let limit_param = if since_ms.is_some() { "?2" } else { "?1" };
    let sql = format!(
        "SELECT strftime('%Y-%m-%d', u.created_at / 1000, 'unixepoch', 'localtime') AS day, {ROLLUP_SELECT} \
         FROM usage u \
         {where_clause}\
         GROUP BY day \
         ORDER BY day DESC \
         LIMIT {limit_param};"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let map_row = |row: &Row<'_>| {
        let day: String = row.get::<_, Option<String>>(0)?.unwrap_or_default();
        let totals = read_rollup(row, 1)?;
        Ok(DailyUsagePoint { day, totals })
    };
    let mut points: Vec<DailyUsagePoint> = match since_ms {
        Some(ms) => {
            let since_i64 = i64::try_from(ms).unwrap_or(i64::MAX);
            stmt.query_map(params![since_i64, MAX_DAILY_POINTS as i64], map_row)?
                .collect::<Result<Vec<_>, _>>()?
        }
        None => stmt
            .query_map([MAX_DAILY_POINTS as i64], map_row)?
            .collect::<Result<Vec<_>, _>>()?,
    };
    points.reverse();
    Ok(points)
}

fn read_rollup(row: &Row<'_>, offset: usize) -> rusqlite::Result<UsageRollup> {
    let input_tokens = row.get::<_, i64>(offset)?.max(0) as u64;
    let output_tokens = row.get::<_, i64>(offset + 1)?.max(0) as u64;
    let reasoning_tokens = row.get::<_, i64>(offset + 2)?.max(0) as u64;
    let cache_read_tokens = row.get::<_, i64>(offset + 3)?.max(0) as u64;
    let cache_write_tokens = row.get::<_, i64>(offset + 4)?.max(0) as u64;
    let requests = row.get::<_, i64>(offset + 5)?.max(0) as u64;
    let unpriced_requests = row.get::<_, i64>(offset + 6)?.max(0) as u64;
    let sum_cost: Option<f64> = row.get(offset + 7)?;
    let cost_count: i64 = row.get(offset + 8)?;
    let cost_usd = if cost_count > 0 { sum_cost } else { None };
    Ok(UsageRollup {
        input_tokens,
        output_tokens,
        reasoning_tokens,
        cache_read_tokens,
        cache_write_tokens,
        requests,
        unpriced_requests,
        cost_usd,
        estimated_api_cost_usd: None,
        cache_savings_usd: None,
    })
}

fn split_route(route: &str) -> (String, String) {
    match ModelRoute::parse_lossy(route) {
        Some(parsed) => (parsed.provider, parsed.model),
        None => ("unknown".to_string(), route.to_string()),
    }
}

fn merge_rollup(dst: &mut UsageRollup, src: &UsageRollup) {
    dst.input_tokens = dst.input_tokens.saturating_add(src.input_tokens);
    dst.output_tokens = dst.output_tokens.saturating_add(src.output_tokens);
    dst.reasoning_tokens = dst.reasoning_tokens.saturating_add(src.reasoning_tokens);
    dst.cache_read_tokens = dst.cache_read_tokens.saturating_add(src.cache_read_tokens);
    dst.cache_write_tokens = dst
        .cache_write_tokens
        .saturating_add(src.cache_write_tokens);
    dst.requests = dst.requests.saturating_add(src.requests);
    dst.unpriced_requests = dst.unpriced_requests.saturating_add(src.unpriced_requests);
    if let Some(cost) = src.cost_usd {
        *dst.cost_usd.get_or_insert(0.0) += cost;
    }
}

fn cmp_rollup_desc(a: &UsageRollup, b: &UsageRollup) -> std::cmp::Ordering {
    b.cost_usd
        .is_some()
        .cmp(&a.cost_usd.is_some())
        .then_with(|| {
            b.cost_usd
                .unwrap_or(0.0)
                .total_cmp(&a.cost_usd.unwrap_or(0.0))
        })
        .then_with(|| {
            b.input_tokens
                .saturating_add(b.output_tokens)
                .cmp(&a.input_tokens.saturating_add(a.output_tokens))
        })
}

impl Store {
    /// See [`usage_rollup_since`].
    pub async fn usage_rollup_since(
        &self,
        since_ms: Option<u64>,
    ) -> Result<UsageRollup, StoreError> {
        self.call(move |conn| usage_rollup_since(conn, since_ms))
            .await
    }

    /// See [`usage_breakdown`].
    pub async fn usage_breakdown(
        &self,
        period: UsagePeriod,
        now_ms: u64,
    ) -> Result<LocalUsageBreakdown, StoreError> {
        self.call(move |conn| usage_breakdown(conn, period, now_ms))
            .await
    }

    /// See [`usage_breakdown_since`].
    pub async fn usage_breakdown_since(
        &self,
        period: UsagePeriod,
        since_ms: Option<u64>,
    ) -> Result<LocalUsageBreakdown, StoreError> {
        self.call(move |conn| usage_breakdown_since(conn, period, since_ms))
            .await
    }
}
