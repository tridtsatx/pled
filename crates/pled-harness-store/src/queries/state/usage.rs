//! Usage entries and session token, request, and cost totals.

use pled_harness_types::{AgentId, ModelRoute, SessionId, Usage, UsageTotals};
use rusqlite::{Connection, params};

use crate::StoreError;

pub fn add_usage(
    conn: &mut Connection,
    session: &SessionId,
    agent: &AgentId,
    turn: u32,
    usage: &Usage,
    cost_usd: Option<f64>,
) -> Result<(), StoreError> {
    add_usage_for_turn(conn, session, agent, turn, None, usage, cost_usd).map(|_| ())
}

pub fn add_usage_for_turn(
    conn: &mut Connection,
    session: &SessionId,
    agent: &AgentId,
    turn: u32,
    turn_id: Option<&str>,
    usage: &Usage,
    cost_usd: Option<f64>,
) -> Result<bool, StoreError> {
    insert_usage(
        conn,
        session,
        agent,
        turn,
        turn_id,
        &UsageEntry {
            usage: *usage,
            cost_usd,
            unpriced_requests: u32::from(
                cost_usd.is_none() && (usage.input_tokens != 0 || usage.output_tokens != 0),
            ),
            ..Default::default()
        },
    )
}

/// One turn or side request. A turn can contain both priced and unpriced calls;
/// a CLI total without a breakdown contributes tokens but no known request count.
#[derive(Debug, Default)]
pub struct UsageEntry {
    pub usage: Usage,
    pub cost_usd: Option<f64>,
    pub requests: u32,
    pub unpriced_requests: u32,
    pub route: Option<ModelRoute>,
    pub measurements: crate::measurements::Requests,
}

impl UsageEntry {
    /// Retain the comparison price, but only fold API charges into the billing ledger.
    pub fn add_measured(
        &mut self,
        usage: Usage,
        call: crate::measurements::Request,
    ) -> Option<f64> {
        let billed = call.cost_usd.filter(|_| call.price_source == "api");
        self.usage += usage;
        self.requests = self.requests.saturating_add(call.requests);
        if let Some(cost) = billed {
            *self.cost_usd.get_or_insert(0.0) += cost;
        } else if call.requests != 0 || usage.input_tokens != 0 || usage.output_tokens != 0 {
            self.unpriced_requests = self.unpriced_requests.saturating_add(1);
        }
        self.measurements.push(call);
        billed
    }
}

pub(crate) fn insert_usage(
    conn: &mut Connection,
    session: &SessionId,
    agent: &AgentId,
    turn: u32,
    turn_id: Option<&str>,
    entry: &UsageEntry,
) -> Result<bool, StoreError> {
    let usage = &entry.usage;
    let now = pled_harness_types::time::now_ms() as i64;
    let tx = crate::txn::Txn::open(conn)?;
    let changed = tx.execute(
        r#"
        INSERT INTO usage (session_id, agent_id, turn, turn_id, input, output, reasoning, cache_read, cache_write,
                           cost_usd, created_at, requests, unpriced_requests, route)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
        ON CONFLICT DO NOTHING;
        "#,
        params![
            session.as_str(),
            agent.as_str(),
            turn as i64,
            turn_id,
            usage.input_tokens as i64,
            usage.output_tokens as i64,
            usage.reasoning_tokens as i64,
            usage.cache_read_tokens as i64,
            usage.cache_write_tokens as i64,
            entry.cost_usd,
            now,
            entry.requests,
            entry.unpriced_requests,
            entry.route.as_ref().map(ToString::to_string),
        ],
    )?;
    if changed == 1 {
        entry.measurements.save(&tx, session, agent, turn_id)?;
    }
    tx.commit()?;
    Ok(changed == 1)
}

pub fn usage_totals(conn: &Connection, session: &SessionId) -> Result<UsageTotals, StoreError> {
    usage_with_requests(conn, session).map(|(totals, _)| totals)
}

pub(crate) fn usage_with_requests(
    conn: &Connection,
    session: &SessionId,
) -> Result<(UsageTotals, u64), StoreError> {
    let mut stmt = conn.prepare_cached(
        r#"
        SELECT
            COALESCE(SUM(input), 0),
            COALESCE(SUM(output), 0),
            COALESCE(SUM(reasoning), 0),
            COALESCE(SUM(cache_read), 0),
            COALESCE(SUM(cache_write), 0),
            COUNT(DISTINCT CASE
                WHEN turn_id IS NULL THEN 'legacy:' || agent_id || ':' || turn
                WHEN substr(turn_id, 1, length(?2)) = ?2 THEN NULL
                ELSE turn_id
            END),
            SUM(cost_usd),
            COUNT(cost_usd),
            COALESCE(MIN(created_at), 0),
            COALESCE(MAX(CASE WHEN substr(turn_id, 1, length(?2)) = ?2 THEN NULL
                              ELSE created_at END), 0),
            COALESCE(SUM(substr(turn_id, 1, length(?3)) = ?3), 0),
            COALESCE(SUM(COALESCE(unpriced_requests, cost_usd IS NULL AND input + output > 0)), 0),
            COALESCE(SUM(requests), 0)
        FROM usage
        WHERE session_id = ?1;
        "#,
    )?;

    // Side requests (pings, summaries and titles) count in token and cost sums,
    // never as turns or as the session's last activity.
    let idle = pled_harness_types::IDLE_REQUEST_TURN_PREFIX;
    let warm = pled_harness_types::WARM_PING_TURN_PREFIX;
    let totals = stmt.query_row(params![session.as_str(), idle, warm], |row| {
        let input: i64 = row.get(0)?;
        let output: i64 = row.get(1)?;
        let reasoning: i64 = row.get(2)?;
        let cache_read: i64 = row.get(3)?;
        let cache_write: i64 = row.get(4)?;
        let turns: i64 = row.get(5)?;
        let sum_cost: Option<f64> = row.get(6)?;
        let cost_count: i64 = row.get(7)?;
        let started_at: i64 = row.get(8)?;
        let last_activity: i64 = row.get(9)?;
        let warm_pings: i64 = row.get(10)?;
        let unpriced: i64 = row.get(11)?;
        let requests: i64 = row.get(12)?;

        let cost_usd = if cost_count > 0 { sum_cost } else { None };

        Ok((
            UsageTotals {
                input: input as u64,
                output: output as u64,
                reasoning: reasoning as u64,
                cache_read: cache_read as u64,
                cache_write: cache_write as u64,
                turns: turns as u32,
                warm_pings: warm_pings as u32,
                cost_usd,
                estimated_api_cost_usd: None,
                unpriced_requests: unpriced as u32,
                context_tokens: 0,
                context_window: None,
                started_at_ms: started_at as u64,
                last_activity_ms: last_activity as u64,
            },
            requests.max(0) as u64,
        ))
    })?;

    Ok(totals)
}

/// Unbilled token usage grouped by `route` for one session, used on resume to
/// retroactively compute API-equivalent estimates from the reference catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionUnbilledRoute {
    pub route: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub unpriced_requests: u32,
}

pub fn session_unbilled_routes(
    conn: &Connection,
    session: &SessionId,
) -> Result<Vec<SessionUnbilledRoute>, StoreError> {
    let mut stmt = conn.prepare_cached(
        r#"
        SELECT
            COALESCE(NULLIF(u.route, ''), NULLIF(u.economy_route, ''), NULLIF(a.model, ''), NULLIF(s.model, ''), 'unknown') AS resolved_route,
            COALESCE(SUM(u.input), 0),
            COALESCE(SUM(u.output), 0),
            COALESCE(SUM(u.cache_read), 0),
            COALESCE(SUM(u.cache_write), 0),
            COALESCE(SUM(COALESCE(u.unpriced_requests, u.cost_usd IS NULL AND u.input + u.output > 0)), 0)
        FROM usage u
        LEFT JOIN sessions s ON s.id = u.session_id
        LEFT JOIN agents a ON a.session_id = u.session_id AND a.id = u.agent_id
        WHERE u.session_id = ?1 AND u.cost_usd IS NULL
        GROUP BY resolved_route;
        "#,
    )?;
    let rows = stmt.query_map(params![session.as_str()], |row| {
        Ok(SessionUnbilledRoute {
            route: row.get(0)?,
            input_tokens: row.get::<_, i64>(1)?.max(0) as u64,
            output_tokens: row.get::<_, i64>(2)?.max(0) as u64,
            cache_read_tokens: row.get::<_, i64>(3)?.max(0) as u64,
            cache_write_tokens: row.get::<_, i64>(4)?.max(0) as u64,
            unpriced_requests: row.get::<_, i64>(5)?.max(0) as u32,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}
