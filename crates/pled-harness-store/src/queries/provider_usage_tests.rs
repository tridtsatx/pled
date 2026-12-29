use pled_harness_types::{AgentId, Effort, ModelRoute, SessionId, SessionMeta, Usage, UsagePeriod};
use rusqlite::{Connection, params};

use super::*;
use crate::schema::migrate;

fn migrated() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn
}

fn insert_session(conn: &Connection, id: &str, cwd: &str, model: &str) {
    conn.execute(
        "INSERT INTO sessions (id, cwd, created_at, updated_at, model, effort, mode)
         VALUES (?1, ?2, 0, 0, ?3, 'high', 'build');",
        params![id, cwd, model],
    )
    .unwrap();
}

fn insert_agent(conn: &Connection, session_id: &str, agent_id: &str, model: &str) {
    conn.execute(
        "INSERT INTO agents (id, session_id, name, kind, status, model, effort, started_at)
         VALUES (?1, ?2, ?1, 'sub', 'finished', ?3, 'high', 0);",
        params![agent_id, session_id, model],
    )
    .unwrap();
}

#[allow(clippy::too_many_arguments)]
fn insert_usage(
    conn: &Connection,
    session_id: &str,
    agent_id: &str,
    turn: i64,
    input: i64,
    output: i64,
    reasoning: i64,
    cache_read: i64,
    cache_write: i64,
    cost_usd: Option<f64>,
    created_at: i64,
    requests: i64,
    unpriced_requests: Option<i64>,
    route: Option<&str>,
    economy_route: Option<&str>,
) {
    conn.execute(
        "INSERT INTO usage (
            session_id, agent_id, turn, input, output, reasoning,
            cache_read, cache_write, cost_usd, created_at,
            requests, unpriced_requests, route, economy_route
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14);",
        params![
            session_id,
            agent_id,
            turn,
            input,
            output,
            reasoning,
            cache_read,
            cache_write,
            cost_usd,
            created_at,
            requests,
            unpriced_requests,
            route,
            economy_route,
        ],
    )
    .unwrap();
}

#[test]
fn empty_store_returns_zero_totals_and_no_cost() {
    let conn = migrated();
    let breakdown = usage_breakdown(&conn, UsagePeriod::AllTime, 1_760_000_000_000).unwrap();
    assert_eq!(breakdown.totals, UsageRollup::default());
    assert!(breakdown.providers.is_empty());
    assert!(breakdown.projects.is_empty());
    assert!(breakdown.models.is_empty());
    assert!(breakdown.daily.is_empty());
}

#[test]
fn route_coalesce_preserves_inclusive_input_and_joins_without_dropping_rows() {
    let conn = migrated();
    let now = 1_760_000_000_000i64;
    insert_session(&conn, "s1", "/proj-a", "session-prov/session-model");
    insert_session(&conn, "s2", "/proj-a", "fallback-prov/fallback-model");
    insert_session(&conn, "s3", "/proj-b", "other-prov/other-model");
    insert_agent(&conn, "s1", "sub-1", "agent-prov/agent-model");

    // 1. Explicit `u.route` wins; `input` (1000) already includes cache_read (600) + cache_write (200).
    insert_usage(
        &conn,
        "s1",
        "main",
        1,
        1000,
        200,
        50,
        600,
        200,
        Some(0.25),
        now,
        2,
        Some(0),
        Some("explicit/m1"),
        Some("econ/ignored"),
    );
    // 2. NULL `u.route` falls back to `u.economy_route`.
    insert_usage(
        &conn,
        "s1",
        "main",
        2,
        500,
        100,
        0,
        100,
        0,
        Some(0.10),
        now,
        1,
        Some(0),
        None,
        Some("econ/m2"),
    );
    // 3. NULL `u.route` and `u.economy_route` fall back to `a.model`.
    insert_usage(
        &conn, "s1", "sub-1", 1, 400, 80, 20, 0, 0, None, now, 1,
        None, // triggers legacy unpriced fallback (cost_usd IS NULL AND input+output > 0)
        None, None,
    );
    // 4. Missing `agents` row for `main` falls back cleanly to `s.model` (row not dropped!).
    insert_usage(
        &conn,
        "s2",
        "main",
        1,
        300,
        70,
        10,
        0,
        0,
        Some(0.05),
        now,
        1,
        Some(0),
        None,
        None,
    );
    // 5. Empty-string `u.route` treated as missing and falls back to `s.model`.
    insert_usage(
        &conn,
        "s3",
        "main",
        1,
        200,
        50,
        0,
        0,
        0,
        None,
        now,
        0,
        Some(1),
        Some(""),
        Some(""),
    );

    let b = usage_breakdown(&conn, UsagePeriod::AllTime, now as u64).unwrap();
    // u.input summed verbatim: 1000 + 500 + 400 + 300 + 200 = 2400 (NOT + 700 + 200).
    assert_eq!(b.totals.input_tokens, 2400);
    assert_eq!(b.totals.output_tokens, 500);
    assert_eq!(b.totals.reasoning_tokens, 80);
    assert_eq!(b.totals.cache_read_tokens, 700);
    assert_eq!(b.totals.cache_write_tokens, 200);
    assert_eq!(b.totals.requests, 5);
    assert_eq!(b.totals.unpriced_requests, 2);
    assert!((b.totals.cost_usd.unwrap() - 0.40).abs() < 1e-9);

    let route_names: Vec<&str> = b.models.iter().map(|m| m.route.as_str()).collect();
    assert_eq!(
        route_names,
        vec![
            "explicit/m1",
            "econ/m2",
            "fallback-prov/fallback-model",
            "agent-prov/agent-model",
            "other-prov/other-model",
        ]
    );
    assert_eq!(b.models[0].provider, "explicit");
    assert_eq!(b.models[0].model, "m1");
    assert_eq!(b.models[0].totals.input_tokens, 1000);
    assert_eq!(b.models[0].totals.cache_read_tokens, 600);
    assert_eq!(b.models[3].totals.unpriced_requests, 1);
    assert_eq!(b.models[3].totals.cost_usd, None);

    let proj_a = b.projects.iter().find(|p| p.cwd == "/proj-a").unwrap();
    assert_eq!(proj_a.sessions, 2);
    assert_eq!(proj_a.totals.input_tokens, 2200);
    let proj_b = b.projects.iter().find(|p| p.cwd == "/proj-b").unwrap();
    assert_eq!(proj_b.sessions, 1);
    assert_eq!(proj_b.totals.cost_usd, None);

    assert_eq!(b.providers.len(), 5);
    assert_eq!(b.providers[0].provider, "explicit");
    assert_eq!(b.daily.len(), 1);
}

#[test]
fn periods_filter_today_7d_30d_and_all_time() {
    let conn = migrated();
    insert_session(&conn, "s1", "/p", "anthropic/claude-sonnet-4");
    // Midday UTC on 2026-12-28 avoids edge surprises while testing local midnight boundary explicitly.
    let now = 1_798_459_200_000u64;
    let start_of_today = usage_period_since_ms(&conn, UsagePeriod::Today, now)
        .unwrap()
        .unwrap();

    // Row 1: start of local today (included in Today, 7d, 30d, AllTime).
    insert_usage(
        &conn,
        "s1",
        "main",
        1,
        10,
        1,
        0,
        0,
        0,
        Some(1.0),
        start_of_today as i64,
        1,
        Some(0),
        Some("anthropic/claude-sonnet-4"),
        None,
    );
    // Row 2: 1 ms before local midnight, within 7d (excluded from Today, included in 7d, 30d, AllTime).
    insert_usage(
        &conn,
        "s1",
        "main",
        2,
        20,
        2,
        0,
        0,
        0,
        Some(2.0),
        (start_of_today - 1) as i64,
        1,
        Some(0),
        Some("anthropic/claude-sonnet-4"),
        None,
    );
    // Row 3: 10 days ago (excluded from Today and 7d, included in 30d and AllTime).
    insert_usage(
        &conn,
        "s1",
        "main",
        3,
        40,
        4,
        0,
        0,
        0,
        Some(4.0),
        (now - 10 * MS_PER_DAY) as i64,
        1,
        Some(0),
        Some("anthropic/claude-sonnet-4"),
        None,
    );
    // Row 4: 40 days ago (only AllTime).
    insert_usage(
        &conn,
        "s1",
        "main",
        4,
        80,
        8,
        0,
        0,
        0,
        None,
        (now - 40 * MS_PER_DAY) as i64,
        1,
        Some(1),
        Some("anthropic/claude-sonnet-4"),
        None,
    );

    let today = usage_breakdown(&conn, UsagePeriod::Today, now).unwrap();
    assert_eq!(today.totals.input_tokens, 10);
    assert_eq!(today.totals.unpriced_requests, 0);

    let d7 = usage_breakdown(&conn, UsagePeriod::Days7, now).unwrap();
    assert_eq!(d7.totals.input_tokens, 30);
    assert_eq!(d7.totals.cost_usd, Some(3.0));

    let d30 = usage_breakdown(&conn, UsagePeriod::Days30, now).unwrap();
    assert_eq!(d30.totals.input_tokens, 70);
    assert_eq!(d30.totals.cost_usd, Some(7.0));

    let all = usage_breakdown(&conn, UsagePeriod::AllTime, now).unwrap();
    assert_eq!(all.totals.input_tokens, 150);
    assert_eq!(all.totals.unpriced_requests, 1);
    assert_eq!(all.totals.cost_usd, Some(7.0));
    assert!(all.daily.windows(2).all(|w| w[0].day <= w[1].day));
}

#[test]
fn explain_query_plan_uses_v25_created_at_index() {
    let conn = migrated();
    let sql =
        format!("EXPLAIN QUERY PLAN SELECT {ROLLUP_SELECT} FROM usage u WHERE u.created_at >= ?1;");
    let mut stmt = conn.prepare(&sql).unwrap();
    let details: Vec<String> = stmt
        .query_map([1_000i64], |row| row.get(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        details.iter().any(|d| d.contains("idx_usage_created_at")),
        "expected idx_usage_created_at in query plan, got {details:?}"
    );
}

#[tokio::test]
async fn store_async_usage_breakdown_works_end_to_end() {
    let store = Store::open_in_memory().unwrap();
    let sid = SessionId::new("s-async");
    let meta = SessionMeta {
        id: sid.clone(),
        name: None,
        cwd: std::path::PathBuf::from("/workspace/app"),
        git_branch: None,
        git_dirty: None,
        created_at_ms: 100,
        updated_at_ms: 100,
        model: ModelRoute::new("openai", "gpt-5"),
        effort: Effort::Medium,
        auto_effort: pled_harness_types::AutoEffortMode::default(),
        mode: pled_harness_types::Mode::Build,
        first_prompt: None,
        zdr: false,
        pinned: false,
        fusion: None,
        parent_session: None,
        branched_from_seq: None,
        attached: Vec::new(),
    };
    store.upsert_session(&meta).await.unwrap();
    let entry = crate::queries::UsageEntry {
        usage: Usage {
            input_tokens: 1200,
            output_tokens: 300,
            reasoning_tokens: 100,
            cache_read_tokens: 800,
            cache_write_tokens: 0,
        },
        cost_usd: Some(0.42),
        requests: 2,
        unpriced_requests: 0,
        route: Some(ModelRoute::new("openai", "gpt-5")),
        measurements: Default::default(),
    };
    store
        .record_usage_entry(&sid, &AgentId::main(), 1, "t1".into(), entry)
        .await
        .unwrap();

    let rollup = store.usage_rollup_since(Some(0)).await.unwrap();
    assert_eq!(rollup.input_tokens, 1200);
    assert_eq!(rollup.cache_read_tokens, 800);
    assert_eq!(rollup.requests, 2);

    let breakdown = store
        .usage_breakdown_since(UsagePeriod::AllTime, None)
        .await
        .unwrap();
    assert_eq!(breakdown.providers.len(), 1);
    assert_eq!(breakdown.providers[0].provider, "openai");
    assert_eq!(breakdown.projects.len(), 1);
    assert_eq!(breakdown.projects[0].cwd, "/workspace/app");

    let now = pled_harness_types::time::now_ms();
    let today = store
        .usage_breakdown(UsagePeriod::Today, now)
        .await
        .unwrap();
    assert_eq!(today.totals.input_tokens, 1200);
    store.close().await;
}
