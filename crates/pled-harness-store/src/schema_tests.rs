//! Schema upgrades, version boundaries and preservation of legacy data.

use super::*;

fn index_names(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index';")
        .unwrap();
    stmt.query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1;",
        [name],
        |row| row.get::<_, i64>(0),
    )
    .is_ok()
}

fn trigger_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = ?1;",
        [name],
        |row| row.get::<_, i64>(0),
    )
    .is_ok()
}

fn table_sql(conn: &Connection, name: &str) -> String {
    conn.query_row(
        "SELECT COALESCE(sql, '') FROM sqlite_master WHERE type = 'table' AND name = ?1;",
        [name],
        |row| row.get::<_, String>(0),
    )
    .unwrap()
}

fn index_sql(conn: &Connection, name: &str) -> String {
    conn.query_row(
        "SELECT COALESCE(sql, '') FROM sqlite_master WHERE type = 'index' AND name = ?1;",
        [name],
        |row| row.get::<_, String>(0),
    )
    .unwrap()
}

fn legacy_usage_ledger(conn: &Connection, session: &str) -> Vec<(String, i64, i64, Option<f64>)> {
    let mut stmt = conn
        .prepare(
            "SELECT agent_id, turn, input, cost_usd FROM usage WHERE session_id = ?1 ORDER BY agent_id, turn;",
        )
        .unwrap();
    stmt.query_map([session], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, Option<f64>>(3)?,
        ))
    })
    .unwrap()
    .collect::<Result<Vec<_>, _>>()
    .unwrap()
}

fn insert_legacy_usage(
    conn: &Connection,
    session: &str,
    agent: &str,
    turn: i64,
    input: i64,
    cost: f64,
) {
    conn.execute(
        "INSERT OR IGNORE INTO sessions (id, cwd, created_at, updated_at, model, effort, mode) VALUES (?1, '.', 0, 0, 'mock/mock', 'low', 'build');",
        [session],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO usage (session_id, agent_id, turn, input, output, reasoning, cache_read, cache_write, cost_usd, created_at) VALUES (?1, ?2, ?3, ?4, 0, 0, 0, 0, ?5, 0);",
        rusqlite::params![session, agent, turn, input, cost],
    )
    .unwrap();
}

#[test]
fn measurements_upgrade_keeps_legacy_usage_without_inventing_requests() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    insert_legacy_usage(&conn, "old", "main", 1, 300_000, 0.25);
    conn.execute_batch("DROP TABLE IF EXISTS measurements; PRAGMA user_version = 21;")
        .unwrap();
    migrate(&mut conn).unwrap();
    assert!(table_exists(&conn, "measurements"));
    assert_eq!(
        legacy_usage_ledger(&conn, "old"),
        [("main".to_owned(), 1, 300_000, Some(0.25))]
    );
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM measurements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn migrate_creates_tables_and_sets_user_version() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();

    let v: i32 = conn
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, SCHEMA_VERSION);
}

#[test]
fn migrate_v6_rebuilds_session_scoped_agent_identity() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch("PRAGMA user_version = 6;").unwrap();
    migrate(&mut conn).unwrap();
    let columns = conn
        .prepare("PRAGMA table_info(agents);")
        .unwrap()
        .query_map([], |row| {
            Ok((row.get::<_, String>(1)?, row.get::<_, i64>(5)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        columns
            .iter()
            .find(|(name, _)| name == "session_id")
            .map(|(_, pk)| *pk),
        Some(1)
    );
    assert_eq!(
        columns
            .iter()
            .find(|(name, _)| name == "id")
            .map(|(_, pk)| *pk),
        Some(2)
    );
}

#[test]
fn migrate_twice_is_noop() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    migrate(&mut conn).unwrap();

    let v: i32 = conn
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, SCHEMA_VERSION);
}

#[test]
fn migrate_v4_adds_attach_admissions() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch("DROP TABLE attach_admissions; PRAGMA user_version = 4;")
        .unwrap();

    migrate(&mut conn).unwrap();

    let table: String = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'attach_admissions';",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(table, "attach_admissions");
    let version: i32 = conn
        .query_row("PRAGMA user_version;", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn migrate_v3_adds_message_admissions() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch("DROP TABLE message_admissions; PRAGMA user_version = 3;")
        .unwrap();

    migrate(&mut conn).unwrap();

    let table: String = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'message_admissions';",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(table, "message_admissions");
    let version: i32 = conn
        .query_row("PRAGMA user_version;", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn migrate_refuses_newer_schema() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION + 1))
        .unwrap();

    let error = migrate(&mut conn).unwrap_err();
    assert!(
        matches!(&error, StoreError::Invalid(message) if message.contains("newer")),
        "unexpected error: {error}"
    );
    let error = validate_schema_version(&conn).unwrap_err();
    assert!(
        matches!(&error, StoreError::Invalid(message) if message.contains("newer")),
        "unexpected error: {error}"
    );
}

#[test]
fn validate_schema_version_accepts_supported_and_missing_version() {
    let mut conn = Connection::open_in_memory().unwrap();
    validate_schema_version(&conn).unwrap();

    migrate(&mut conn).unwrap();
    validate_schema_version(&conn).unwrap();
}

fn table_columns(conn: &Connection, table: &str) -> Vec<String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    stmt.query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn agent_columns(conn: &Connection) -> Vec<String> {
    table_columns(conn, "agents")
}

/// A v9 agents table gains the stop origin and the spawn-time tool set as
/// NULL — no stop on record, the default tools — and keeps its rows.
#[test]
fn migrate_v10_adds_the_subagent_restore_columns() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch(
        r#"
            ALTER TABLE agents DROP COLUMN stopped_by;
            ALTER TABLE agents DROP COLUMN tools_json;
            INSERT INTO sessions (id, cwd, created_at, updated_at, model, effort, mode)
            VALUES ('ses_v9', '.', 0, 0, 'mock/mock', 'low', 'build');
            INSERT INTO agents (id, session_id, name, kind, status, model, effort, started_at)
            VALUES ('agt_sub', 'ses_v9', 'sub', 'sub', 'stopped', 'mock/mock', 'low', 0);
            PRAGMA user_version = 9;
            "#,
    )
    .unwrap();

    migrate(&mut conn).unwrap();
    migrate(&mut conn).unwrap();

    assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    let columns = agent_columns(&conn);
    assert!(columns.iter().any(|c| c == "stopped_by"), "{columns:?}");
    assert!(columns.iter().any(|c| c == "tools_json"), "{columns:?}");
    let (stopped_by, tools): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT stopped_by, tools_json FROM agents WHERE id = 'agt_sub';",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((stopped_by, tools), (None, None));
}

#[test]
fn migrate_from_every_version_boundary_is_idempotent() {
    for start in 0..=SCHEMA_VERSION {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute_batch(&format!("PRAGMA user_version = {start};"))
            .unwrap();

        migrate(&mut conn).unwrap();
        migrate(&mut conn).unwrap();

        assert_eq!(
            schema_version(&conn).unwrap(),
            SCHEMA_VERSION,
            "boundary {start} did not converge"
        );
        assert!(table_exists(&conn, "task_admissions"), "boundary {start}");
        let columns = agent_columns(&conn);
        for expected in ["stopped_by", "tools_json"] {
            assert!(
                columns.iter().any(|c| c == expected),
                "boundary {start} is missing agents.{expected}"
            );
        }
        let admission_columns = table_columns(&conn, "message_admissions");
        assert!(
            admission_columns.iter().any(|c| c == "terminal_error"),
            "boundary {start} is missing message_admissions.terminal_error"
        );
        let indices = index_names(&conn);
        for expected in [
            "idx_usage_legacy_turn",
            "idx_message_admissions_session_agent_state",
            "idx_message_admissions_page",
            "idx_message_admissions_unresolved",
            "idx_sessions_updated_id",
            "idx_sessions_cwd_updated",
            "idx_agents_session_started",
            "idx_tasks_session_started",
            "idx_task_admissions_task",
            "idx_task_admissions_created",
        ] {
            assert!(
                indices.iter().any(|name| name == expected),
                "boundary {start} is missing {expected}"
            );
        }
        assert!(
            !indices.iter().any(|name| name == "idx_sessions_updated_at"),
            "boundary {start} kept the superseded index"
        );
        assert!(
            !indices.iter().any(|name| name == "idx_agents_session"),
            "boundary {start} kept the superseded agent index"
        );
        let index_sql = table_sql(&conn, "messages_fts");
        assert!(
            index_sql.contains("content='messages'") && index_sql.contains("content_rowid='id'"),
            "boundary {start} kept a message index that is not backed by messages: {index_sql}"
        );
        for trigger in ["messages_fts_ai", "messages_fts_au", "messages_fts_ad"] {
            assert!(
                trigger_exists(&conn, trigger),
                "boundary {start} is missing {trigger}"
            );
        }
    }
}

/// Rewinds a migrated database to the v8 shape: a contentless index, no `text`
/// column, and a message that only the contentless index knows about.
fn rewind_to_v8_messages(conn: &Connection, text: &str) -> i64 {
    conn.execute_batch(
        r#"
            DROP TRIGGER messages_fts_ai;
            DROP TRIGGER messages_fts_au;
            DROP TRIGGER messages_fts_ad;
            DROP TABLE messages_fts;
            ALTER TABLE messages DROP COLUMN text;
            CREATE VIRTUAL TABLE messages_fts USING fts5(
                text,
                content='',
                tokenize='unicode61'
            );
            PRAGMA user_version = 8;
            "#,
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sessions (id, cwd, created_at, updated_at, model, effort, mode) VALUES ('ses_v8', '.', 0, 0, 'mock/mock', 'low', 'build');",
        [],
    )
    .unwrap();
    let json = serde_json::to_string(&Message::user(text)).unwrap();
    conn.execute(
        "INSERT INTO messages (session_id, agent_id, seq, role, content_json, hidden, created_at) VALUES ('ses_v8', 'agt_main', 0, 'user', ?1, 0, 0);",
        [&json],
    )
    .unwrap();
    let rowid = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO messages_fts (rowid, text) VALUES (?1, ?2);",
        rusqlite::params![rowid, text],
    )
    .unwrap();
    rowid
}

#[test]
fn migrate_v9_moves_the_message_index_onto_the_messages_table() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    let rowid = rewind_to_v8_messages(&conn, "Разработка persistence на Rust");

    migrate(&mut conn).unwrap();

    let index_sql = table_sql(&conn, "messages_fts");
    assert!(index_sql.contains("content='messages'"), "{index_sql}");
    assert!(index_sql.contains("content_rowid='id'"), "{index_sql}");
    let text: String = conn
        .query_row("SELECT text FROM messages WHERE id = ?1;", [rowid], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(text, "Разработка persistence на Rust");
    let hits = crate::queries::search(&conn, "Разработка", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].seq, 0);
    assert!(hits[0].snippet.contains("[Разработка]"));
}

#[test]
fn migrate_v9_backfills_only_the_messages_it_has_to() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    rewind_to_v8_messages(&conn, "первое сообщение");
    conn.execute(
        "INSERT INTO messages (session_id, agent_id, seq, role, content_json, hidden, created_at) VALUES ('ses_v8', 'agt_main', 1, 'user', '{\"role\":\"user\"}', 0, 0);",
        [],
    )
    .unwrap();

    migrate(&mut conn).unwrap();
    migrate(&mut conn).unwrap();

    let text: String = conn
        .query_row(
            "SELECT text FROM messages WHERE session_id = 'ses_v8' AND seq = 1;",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(text, "", "a message that is not a message stays empty");
    let indexed: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages_fts_docsize;", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(indexed, 1, "only the readable message belongs in the index");
}

#[test]
fn migrate_v8_merges_duplicate_legacy_usage_rows() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch("DROP INDEX IF EXISTS idx_usage_legacy_turn; PRAGMA user_version = 7;")
        .unwrap();
    insert_legacy_usage(&conn, "ses_legacy", "agt_main", 1, 10, 0.01);
    insert_legacy_usage(&conn, "ses_legacy", "agt_main", 1, 20, 0.02);
    insert_legacy_usage(&conn, "ses_legacy", "agt_main", 1, 30, 0.03);
    insert_legacy_usage(&conn, "ses_legacy", "agt_sub", 1, 5, 0.5);
    insert_legacy_usage(&conn, "ses_legacy", "agt_main", 2, 7, 0.7);
    let before: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM usage WHERE session_id = 'ses_legacy';",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(before, 5);

    migrate(&mut conn).unwrap();

    let rows = conn
        .prepare(
            "SELECT agent_id, turn, input, cost_usd FROM usage WHERE session_id = 'ses_legacy' ORDER BY agent_id, turn;",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<f64>>(3)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, "agt_main");
    assert_eq!(rows[0].1, 1);
    assert_eq!(rows[0].2, 60);
    assert!((rows[0].3.unwrap() - 0.06).abs() < 1e-9);
    assert_eq!(
        (rows[1].0.as_str(), rows[1].1, rows[1].2),
        ("agt_main", 2, 7)
    );
    assert!((rows[1].3.unwrap() - 0.7).abs() < 1e-9);
    assert_eq!(
        (rows[2].0.as_str(), rows[2].1, rows[2].2),
        ("agt_sub", 1, 5)
    );
    assert!((rows[2].3.unwrap() - 0.5).abs() < 1e-9);

    conn.execute(
        "INSERT INTO usage (session_id, agent_id, turn, input, output, reasoning, cache_read, cache_write, created_at) VALUES ('ses_legacy', 'agt_main', 1, 1, 0, 0, 0, 0, 0);",
        [],
    )
    .unwrap_err();
    let after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM usage WHERE session_id = 'ses_legacy';",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(after, 3);
}

#[test]
fn migrate_v8_keeps_missing_legacy_cost_null() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch("DROP INDEX IF EXISTS idx_usage_legacy_turn; PRAGMA user_version = 7;")
        .unwrap();
    insert_legacy_usage(&conn, "ses_cost", "agt_main", 1, 10, 0.0);
    conn.execute(
        "UPDATE usage SET cost_usd = NULL WHERE session_id = 'ses_cost';",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO usage (session_id, agent_id, turn, input, output, reasoning, cache_read, cache_write, cost_usd, created_at) VALUES ('ses_cost', 'agt_main', 1, 5, 0, 0, 0, 0, NULL, 0);",
        [],
    )
    .unwrap();

    migrate(&mut conn).unwrap();

    let row = conn
        .prepare("SELECT input, cost_usd FROM usage WHERE session_id = 'ses_cost';")
        .unwrap()
        .query_row([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Option<f64>>(1)?))
        })
        .unwrap();
    assert_eq!(row, (15, None));
}

fn seed_legacy_duplicates(conn: &Connection, session: &str) {
    insert_legacy_usage(conn, session, "agt_main", 1, 10, 0.01);
    insert_legacy_usage(conn, session, "agt_main", 1, 20, 0.02);
    insert_legacy_usage(conn, session, "agt_main", 1, 30, 0.03);
    insert_legacy_usage(conn, session, "agt_main", 1, 40, 0.04);
    insert_legacy_usage(conn, session, "agt_main", 2, 5, 0.05);
    insert_legacy_usage(conn, session, "agt_main", 2, 6, 0.06);
    insert_legacy_usage(conn, session, "agt_sub", 7, 7, 0.07);
}

#[test]
fn migrate_v8_merges_legacy_usage_the_same_whatever_order_rows_are_read() {
    fn merge(session: &str, pragma: &str) -> Vec<(String, i64, i64, Option<f64>)> {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute_batch("DROP INDEX IF EXISTS idx_usage_legacy_turn; PRAGMA user_version = 7;")
            .unwrap();
        seed_legacy_duplicates(&conn, session);
        conn.execute_batch(pragma).unwrap();

        migrate(&mut conn).unwrap();

        legacy_usage_ledger(&conn, session)
    }

    let forward = merge(
        "ses_order_forward",
        "PRAGMA reverse_unordered_selects = OFF;",
    );
    let reversed = merge(
        "ses_order_reversed",
        "PRAGMA reverse_unordered_selects = ON;",
    );

    assert_eq!(forward, reversed);
    assert_eq!(forward.len(), 3);
    assert_eq!(
        (forward[0].0.as_str(), forward[0].1, forward[0].2),
        ("agt_main", 1, 100)
    );
    assert!((forward[0].3.unwrap() - 0.1).abs() < 1e-9);
    assert_eq!(
        (forward[1].0.as_str(), forward[1].1, forward[1].2),
        ("agt_main", 2, 11)
    );
    assert!((forward[1].3.unwrap() - 0.11).abs() < 1e-9);
    assert_eq!(
        (forward[2].0.as_str(), forward[2].1, forward[2].2),
        ("agt_sub", 7, 7)
    );
    assert!((forward[2].3.unwrap() - 0.07).abs() < 1e-9);
}

#[test]
fn migrate_v8_leaves_single_row_legacy_groups_untouched() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch("DROP INDEX IF EXISTS idx_usage_legacy_turn; PRAGMA user_version = 7;")
        .unwrap();
    insert_legacy_usage(&conn, "ses_single", "agt_main", 1, 42, 0.42);
    let keeper: i64 = conn
        .query_row(
            "SELECT id FROM usage WHERE session_id = 'ses_single';",
            [],
            |row| row.get(0),
        )
        .unwrap();

    migrate(&mut conn).unwrap();

    let (id, input) = conn
        .prepare("SELECT id, input FROM usage WHERE session_id = 'ses_single';")
        .unwrap()
        .query_row([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
        .unwrap();
    assert_eq!((id, input), (keeper, 42));
}

#[test]
fn migrate_v8_keeps_turn_id_ledgers_out_of_the_legacy_merge() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch("DROP INDEX IF EXISTS idx_usage_legacy_turn; PRAGMA user_version = 7;")
        .unwrap();
    insert_legacy_usage(&conn, "ses_mixed", "agt_main", 1, 10, 0.1);
    insert_legacy_usage(&conn, "ses_mixed", "agt_main", 1, 20, 0.2);
    conn.execute(
        "INSERT INTO usage (session_id, agent_id, turn, turn_id, input, output, reasoning, cache_read, cache_write, cost_usd, created_at) VALUES ('ses_mixed', 'agt_main', 1, 'trn-1', 3, 0, 0, 0, 0, 0.3, 0);",
        [],
    )
    .unwrap();

    migrate(&mut conn).unwrap();

    let mut stmt = conn
        .prepare(
            "SELECT turn_id, input, cost_usd FROM usage WHERE session_id = 'ses_mixed' ORDER BY turn_id IS NOT NULL, id;",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<f64>>(2)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, None);
    assert_eq!(rows[0].1, 30);
    assert!((rows[0].2.unwrap() - 0.3).abs() < 1e-9);
    assert_eq!(rows[1].0.as_deref(), Some("trn-1"));
    assert_eq!(rows[1].1, 3);
}

#[test]
fn keyset_indexes_match_the_order_the_paging_queries_ask_for() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();

    let sessions = index_sql(&conn, "idx_sessions_updated_id");
    assert!(
        sessions.contains("updated_at DESC"),
        "session paging orders by updated_at DESC: {sessions}"
    );
    assert!(
        sessions.contains("id ASC"),
        "session paging breaks ties by id: {sessions}"
    );

    let scoped_sessions = index_sql(&conn, "idx_sessions_cwd_updated");
    assert!(
        scoped_sessions.contains("updated_at DESC"),
        "{scoped_sessions}"
    );
    assert!(scoped_sessions.contains("id ASC"), "{scoped_sessions}");

    let admissions = index_sql(&conn, "idx_message_admissions_page");
    assert!(
        admissions.contains("session_id, message_seq, message_id"),
        "{admissions}"
    );

    let unresolved = index_sql(&conn, "idx_message_admissions_unresolved");
    assert!(
        unresolved.contains("message_seq, message_id"),
        "{unresolved}"
    );
    assert!(unresolved.contains("state <> 'terminal'"), "{unresolved}");
}

#[test]
fn migrate_v16_adds_the_pinned_column_defaulting_to_unpinned() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    // A v15 database: no `pinned` column, one existing session.
    conn.execute_batch("ALTER TABLE sessions DROP COLUMN pinned; PRAGMA user_version = 15;")
        .unwrap();
    conn.execute(
        "INSERT INTO sessions (id, cwd, created_at, updated_at, model, effort, mode) \
             VALUES ('ses_old', '.', 0, 0, 'mock/m', 'medium', 'build');",
        [],
    )
    .unwrap();

    migrate(&mut conn).unwrap();

    assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    let pinned: i64 = conn
        .query_row(
            "SELECT pinned FROM sessions WHERE id = 'ses_old';",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned, 0);
}

#[test]
fn migrate_v13_persists_and_clears_agent_external_session() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);

    let session = pled_harness_types::SessionId::new("ses_ext");
    let meta = pled_harness_types::SessionMeta::new(
        session.clone(),
        std::path::PathBuf::from("."),
        pled_harness_types::ModelRoute::new("claude-sub", "claude-sonnet-5-5"),
    );
    crate::queries::upsert_session(&mut conn, &meta).unwrap();
    let main_info = pled_harness_types::AgentInfo {
        id: pled_harness_types::AgentId::main(),
        name: "main".into(),
        kind: pled_harness_types::AgentKind::Main,
        status: pled_harness_types::AgentStatus::Idle,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: meta.model.clone(),
        effort: pled_harness_types::Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    };
    crate::queries::upsert_agent(&mut conn, &session, &main_info, None).unwrap();

    let ext = crate::ExternalSessionRef {
        transport: "claude-sub".into(),
        external_id: "ext-uuid-42".into(),
        pending_fork: None,
    };
    crate::queries::set_agent_external_session(
        &conn,
        &session,
        &pled_harness_types::AgentId::main(),
        Some(&ext),
    )
    .unwrap();

    // Subsequent normal upsert_agent must preserve external_session_json.
    crate::queries::upsert_agent(&mut conn, &session, &main_info, None).unwrap();
    let restore =
        crate::queries::agent_restore(&conn, &session, &pled_harness_types::AgentId::main())
            .unwrap();
    assert_eq!(restore.external_session, Some(ext));

    // clear_context wipes external_session_json on main.
    crate::queries::clear_context(&mut conn, &session).unwrap();
    let restore =
        crate::queries::agent_restore(&conn, &session, &pled_harness_types::AgentId::main())
            .unwrap();
    assert_eq!(restore.external_session, None);
}

#[test]
fn migrate_v23_adds_terminal_error_column_idempotently() {
    let mut conn = Connection::open_in_memory().unwrap();
    migrate(&mut conn).unwrap();
    conn.execute_batch(
        r#"
        ALTER TABLE message_admissions DROP COLUMN terminal_error;
        INSERT INTO sessions (id, cwd, created_at, updated_at, model, effort, mode)
        VALUES ('ses_v22', '.', 0, 0, 'mock/mock', 'low', 'build');
        INSERT INTO message_admissions (
            session_id, message_id, fingerprint, agent_id, message_seq, state, turn_id, terminal_stop, created_at
        )
        VALUES ('ses_v22', 'msg-v22', '42', 'main', 0, 'terminal', 'trn_v22', 'failed', 0);
        PRAGMA user_version = 22;
        "#,
    )
    .unwrap();

    migrate(&mut conn).unwrap();
    migrate(&mut conn).unwrap();

    assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    let columns = table_columns(&conn, "message_admissions");
    assert!(columns.iter().any(|c| c == "terminal_error"), "{columns:?}");
    let session = pled_harness_types::SessionId::new("ses_v22");
    let legacy = crate::queries::get_message_admission(&conn, &session, "msg-v22")
        .unwrap()
        .unwrap();
    assert_eq!(legacy.terminal_stop.as_deref(), Some("failed"));
    assert_eq!(legacy.terminal_error, None);
}
