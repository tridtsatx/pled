//! Schema and migrations (spec §12). `user_version` pragma tracks the version.

use pled_harness_types::Message;
use rusqlite::{Connection, Transaction, params};

use crate::StoreError;

pub const SCHEMA_VERSION: i32 = 25;

const MESSAGE_TEXT_CHUNK: usize = 64;

fn add_column_if_missing(
    tx: &Transaction<'_>,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<bool, rusqlite::Error> {
    let mut stmt = tx.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    let mut exists = false;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            exists = true;
            break;
        }
    }
    drop(rows);
    drop(stmt);
    if !exists {
        tx.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition};"
        ))?;
    }
    // Whether it was added now (a backfill runs only then).
    Ok(!exists)
}

fn unsupported_schema(found: i32) -> StoreError {
    StoreError::Invalid(format!(
        "database schema v{found} is newer than supported v{SCHEMA_VERSION}"
    ))
}

fn plain_text_from_message_json(content_json: &str) -> String {
    match serde_json::from_str::<Message>(content_json) {
        Ok(message) => crate::queries::message::message_plain_text(&message),
        Err(_) => String::new(),
    }
}

/// Fills `messages.text` for rows that predate the column, so the search index can
/// be rebuilt from the table itself. Rows are taken by `id` in bounded chunks and
/// the cursor only ever moves forward, so a message whose text is legitimately
/// empty cannot keep the walk alive.
fn backfill_message_text(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let mut cursor = 0i64;
    loop {
        let chunk: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, content_json FROM messages
                 WHERE id > ?1 AND text = ''
                 ORDER BY id ASC
                 LIMIT ?2;",
            )?;
            let rows = stmt.query_map(params![cursor, MESSAGE_TEXT_CHUNK as i64], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut chunk = Vec::new();
            for row in rows {
                chunk.push(row?);
            }
            chunk
        };
        let Some(last_id) = chunk.last().map(|(id, _)| *id) else {
            return Ok(());
        };
        cursor = last_id;

        let mut stmt = tx.prepare("UPDATE messages SET text = ?1 WHERE id = ?2;")?;
        for (id, content_json) in &chunk {
            let text = plain_text_from_message_json(content_json);
            if text.is_empty() {
                continue;
            }
            stmt.execute(params![text, id])?;
        }
    }
}

pub fn schema_version(conn: &Connection) -> Result<i32, StoreError> {
    let version: i32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
    Ok(version)
}

/// Refuses a database written by a newer build: downgrading would let the old
/// writer corrupt tables it does not know about.
pub fn validate_schema_version(conn: &Connection) -> Result<(), StoreError> {
    let current_version = schema_version(conn)?;
    if current_version > SCHEMA_VERSION {
        return Err(unsupported_schema(current_version));
    }
    Ok(())
}

/// Create or upgrade the schema. Idempotent.
pub fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    let current_version = schema_version(conn)?;
    if current_version > SCHEMA_VERSION {
        return Err(unsupported_schema(current_version));
    }
    if current_version < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                name TEXT,
                cwd TEXT NOT NULL,
                git_branch TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                model TEXT NOT NULL,
                effort TEXT NOT NULL,
                mode TEXT NOT NULL,
                first_prompt TEXT,
                meta_json TEXT,
                parent_session_id TEXT,
                branched_from_seq INTEGER
            );

            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                agent_id TEXT NOT NULL,
                seq INTEGER NOT NULL,
                role TEXT NOT NULL,
                content_json TEXT NOT NULL,
                hidden INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                UNIQUE(session_id, agent_id, seq)
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                text,
                content='',
                tokenize='unicode61'
            );

            CREATE TABLE IF NOT EXISTS agents (
                id TEXT NOT NULL,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                status TEXT NOT NULL,
                activity TEXT,
                parent_id TEXT,
                prompt TEXT,
                model TEXT NOT NULL,
                effort TEXT NOT NULL,
                started_at INTEGER NOT NULL,
                finished_at INTEGER,
                tokens_in INTEGER NOT NULL DEFAULT 0,
                tokens_out INTEGER NOT NULL DEFAULT 0,
                summary TEXT,
                error TEXT,
                PRIMARY KEY (session_id, id)
            );

            CREATE TABLE IF NOT EXISTS tasks (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                owner_agent TEXT NOT NULL,
                label TEXT NOT NULL,
                command TEXT NOT NULL,
                cwd TEXT NOT NULL,
                status TEXT NOT NULL,
                backgrounded INTEGER NOT NULL DEFAULT 0,
                exit_code INTEGER,
                started_at INTEGER NOT NULL,
                ended_at INTEGER,
                output_path TEXT NOT NULL,
                output_bytes INTEGER NOT NULL DEFAULT 0,
                progress_json TEXT,
                warnings INTEGER NOT NULL DEFAULT 0,
                errors INTEGER NOT NULL DEFAULT 0,
                acked INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS plans (
                session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
                version INTEGER NOT NULL DEFAULT 0,
                json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS usage (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                agent_id TEXT NOT NULL,
                turn INTEGER NOT NULL,
                input INTEGER NOT NULL,
                output INTEGER NOT NULL,
                reasoning INTEGER NOT NULL DEFAULT 0,
                cache_read INTEGER NOT NULL DEFAULT 0,
                cache_write INTEGER NOT NULL DEFAULT 0,
                cost_usd REAL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS compaction (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                agent_id TEXT NOT NULL,
                summary TEXT NOT NULL,
                upto_seq INTEGER NOT NULL,
                PRIMARY KEY(session_id, agent_id)
            );

            CREATE INDEX IF NOT EXISTS idx_messages_lookup ON messages(session_id, agent_id, seq);
            CREATE INDEX IF NOT EXISTS idx_sessions_updated_at ON sessions(updated_at);
            CREATE INDEX IF NOT EXISTS idx_sessions_cwd ON sessions(cwd);
            CREATE INDEX IF NOT EXISTS idx_tasks_session ON tasks(session_id);
            CREATE INDEX IF NOT EXISTS idx_agents_session ON agents(session_id);
            CREATE INDEX IF NOT EXISTS idx_usage_session ON usage(session_id);

            PRAGMA user_version = 1;
            "#,
        )?;
        tx.commit()?;
    }

    if current_version < 2 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS cron_jobs (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                schedule TEXT NOT NULL,
                prompt TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL,
                last_run_at INTEGER,
                next_run_at INTEGER,
                last_status TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_cron_jobs_session ON cron_jobs(session_id);

            PRAGMA user_version = 2;
            "#,
        )?;
        tx.commit()?;
    }

    // v3 and v4 also run for v3/v4 databases: a pre-merge branch build used
    // those two numbers for other steps (compaction audit columns, now v11; an
    // FTS rebuild, superseded by v9). Both steps are idempotent, so rerunning
    // v3-v5 for every database below v5 treats such a database as v2 without
    // having to tell the two lineages apart; v6-v11 then run as usual.
    if current_version < 5 {
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "sessions", "zdr", "INTEGER NOT NULL DEFAULT 0")?;
        tx.execute_batch("PRAGMA user_version = 3;")?;
        tx.commit()?;
    }
    if current_version < 5 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS message_admissions (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                message_id TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                terminal_error TEXT,
                PRIMARY KEY(session_id, message_id)
            );

            PRAGMA user_version = 4;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 5 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS attach_admissions (
                client_id TEXT NOT NULL,
                idempotency_key TEXT NOT NULL,
                session_id TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                allow_create INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                PRIMARY KEY(client_id, idempotency_key)
            );

            CREATE INDEX IF NOT EXISTS idx_attach_admissions_session
                ON attach_admissions(session_id);

            PRAGMA user_version = 5;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 6 {
        let tx = conn.transaction()?;
        add_column_if_missing(
            &tx,
            "message_admissions",
            "agent_id",
            "TEXT NOT NULL DEFAULT 'main'",
        )?;
        add_column_if_missing(&tx, "message_admissions", "message_seq", "INTEGER")?;
        add_column_if_missing(
            &tx,
            "message_admissions",
            "state",
            "TEXT NOT NULL DEFAULT 'admitted'",
        )?;
        add_column_if_missing(&tx, "message_admissions", "turn_id", "TEXT")?;
        add_column_if_missing(&tx, "message_admissions", "terminal_stop", "TEXT")?;
        add_column_if_missing(&tx, "usage", "turn_id", "TEXT")?;
        tx.execute_batch(
            r#"
            CREATE INDEX IF NOT EXISTS idx_message_admissions_session_state
                ON message_admissions(session_id, state, message_seq);
            CREATE UNIQUE INDEX IF NOT EXISTS idx_usage_turn_id
                ON usage(session_id, turn_id)
                WHERE turn_id IS NOT NULL;

            PRAGMA user_version = 6;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 7 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE agents_v7 (
                id TEXT NOT NULL,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                status TEXT NOT NULL,
                activity TEXT,
                parent_id TEXT,
                prompt TEXT,
                model TEXT NOT NULL,
                effort TEXT NOT NULL,
                started_at INTEGER NOT NULL,
                finished_at INTEGER,
                tokens_in INTEGER NOT NULL DEFAULT 0,
                tokens_out INTEGER NOT NULL DEFAULT 0,
                summary TEXT,
                error TEXT,
                PRIMARY KEY (session_id, id)
            );
            INSERT INTO agents_v7 (
                id, session_id, name, kind, status, activity, parent_id, prompt,
                model, effort, started_at, finished_at, tokens_in, tokens_out, summary, error
            )
            SELECT id, session_id, name, kind, status, activity, parent_id, prompt,
                model, effort, started_at, finished_at, tokens_in, tokens_out, summary, error
            FROM agents;
            DROP TABLE agents;
            ALTER TABLE agents_v7 RENAME TO agents;
            CREATE INDEX IF NOT EXISTS idx_agents_session ON agents(session_id);
            PRAGMA user_version = 7;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 8 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS task_admissions (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                idempotency_key TEXT NOT NULL,
                task_id TEXT NOT NULL,
                owner_agent TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                PRIMARY KEY(session_id, idempotency_key)
            );

            CREATE UNIQUE INDEX IF NOT EXISTS idx_task_admissions_task
                ON task_admissions(task_id);
            CREATE INDEX IF NOT EXISTS idx_task_admissions_created
                ON task_admissions(session_id, created_at);

            CREATE TEMP TABLE usage_legacy_group AS
            SELECT
                MIN(id) AS keeper_id,
                session_id,
                agent_id,
                turn,
                SUM(input) AS input,
                SUM(output) AS output,
                SUM(reasoning) AS reasoning,
                SUM(cache_read) AS cache_read,
                SUM(cache_write) AS cache_write,
                SUM(cost_usd) AS cost_usd,
                COUNT(cost_usd) AS cost_rows
            FROM usage
            WHERE turn_id IS NULL
            GROUP BY session_id, agent_id, turn
            HAVING COUNT(*) > 1;

            CREATE TEMP TABLE usage_legacy_dup AS
            SELECT usage.id AS id
            FROM usage
            JOIN usage_legacy_group AS group_totals
              ON group_totals.session_id = usage.session_id
             AND group_totals.agent_id = usage.agent_id
             AND group_totals.turn = usage.turn
            WHERE usage.turn_id IS NULL
              AND usage.id <> group_totals.keeper_id;

            UPDATE usage SET
                input = (SELECT group_totals.input
                         FROM usage_legacy_group AS group_totals
                         WHERE group_totals.keeper_id = usage.id),
                output = (SELECT group_totals.output
                          FROM usage_legacy_group AS group_totals
                          WHERE group_totals.keeper_id = usage.id),
                reasoning = (SELECT group_totals.reasoning
                             FROM usage_legacy_group AS group_totals
                             WHERE group_totals.keeper_id = usage.id),
                cache_read = (SELECT group_totals.cache_read
                              FROM usage_legacy_group AS group_totals
                              WHERE group_totals.keeper_id = usage.id),
                cache_write = (SELECT group_totals.cache_write
                               FROM usage_legacy_group AS group_totals
                               WHERE group_totals.keeper_id = usage.id),
                cost_usd = (SELECT CASE WHEN group_totals.cost_rows = 0 THEN NULL
                                       ELSE group_totals.cost_usd END
                            FROM usage_legacy_group AS group_totals
                            WHERE group_totals.keeper_id = usage.id)
            WHERE id IN (SELECT keeper_id FROM usage_legacy_group);

            DELETE FROM usage
            WHERE id IN (SELECT id FROM usage_legacy_dup);

            DROP TABLE usage_legacy_group;
            DROP TABLE usage_legacy_dup;

            CREATE UNIQUE INDEX IF NOT EXISTS idx_usage_legacy_turn
                ON usage(session_id, agent_id, turn)
                WHERE turn_id IS NULL;

            DROP INDEX IF EXISTS idx_message_admissions_session_agent_state;
            CREATE INDEX idx_message_admissions_session_agent_state
                ON message_admissions(session_id, agent_id, state, message_seq);
            DROP INDEX IF EXISTS idx_message_admissions_page;
            CREATE INDEX idx_message_admissions_page
                ON message_admissions(session_id, message_seq, message_id);
            DROP INDEX IF EXISTS idx_message_admissions_unresolved;
            CREATE INDEX idx_message_admissions_unresolved
                ON message_admissions(session_id, agent_id, message_seq, message_id)
                WHERE state <> 'terminal';

            DROP INDEX IF EXISTS idx_sessions_updated_at;
            DROP INDEX IF EXISTS idx_sessions_cwd;
            DROP INDEX IF EXISTS idx_sessions_updated_id;
            DROP INDEX IF EXISTS idx_sessions_cwd_updated;
            CREATE INDEX idx_sessions_updated_id
                ON sessions(updated_at DESC, id ASC);
            CREATE INDEX idx_sessions_cwd_updated
                ON sessions(cwd, updated_at DESC, id ASC);

            DROP INDEX IF EXISTS idx_agents_session;
            DROP INDEX IF EXISTS idx_agents_session_started;
            CREATE INDEX idx_agents_session_started
                ON agents(session_id, started_at, id);

            DROP INDEX IF EXISTS idx_tasks_session;
            DROP INDEX IF EXISTS idx_tasks_session_started;
            CREATE INDEX idx_tasks_session_started
                ON tasks(session_id, started_at, id);

            PRAGMA user_version = 8;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 9 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            DROP TRIGGER IF EXISTS messages_fts_ai;
            DROP TRIGGER IF EXISTS messages_fts_au;
            DROP TRIGGER IF EXISTS messages_fts_ad;
            DROP TABLE IF EXISTS messages_fts;
            "#,
        )?;
        add_column_if_missing(&tx, "messages", "text", "TEXT NOT NULL DEFAULT ''")?;
        backfill_message_text(&tx)?;
        tx.execute_batch(
            r#"
            CREATE VIRTUAL TABLE messages_fts USING fts5(
                text,
                content='messages',
                content_rowid='id',
                tokenize='unicode61'
            );

            INSERT INTO messages_fts (rowid, text)
            SELECT id, text FROM messages WHERE text <> '';

            CREATE TRIGGER messages_fts_ai AFTER INSERT ON messages
            WHEN new.text <> '' BEGIN
                INSERT INTO messages_fts (rowid, text) VALUES (new.id, new.text);
            END;

            CREATE TRIGGER messages_fts_au AFTER UPDATE ON messages
            WHEN old.text <> new.text BEGIN
                INSERT INTO messages_fts (messages_fts, rowid, text)
                VALUES ('delete', old.id, old.text);
                INSERT INTO messages_fts (rowid, text) VALUES (new.id, new.text);
            END;

            CREATE TRIGGER messages_fts_ad AFTER DELETE ON messages
            WHEN old.text <> '' BEGIN
                INSERT INTO messages_fts (messages_fts, rowid, text)
                VALUES ('delete', old.id, old.text);
            END;

            PRAGMA user_version = 9;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 10 {
        // What a reopened subagent must come back with that `AgentInfo` does
        // not carry: who stopped it (`'user'` / `'orchestrator'`) and the tool
        // names it was spawned with (a JSON array). NULL — every row written
        // before — means no stop on record and the default subagent set.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "agents", "stopped_by", "TEXT")?;
        add_column_if_missing(&tx, "agents", "tools_json", "TEXT")?;
        tx.execute_batch("PRAGMA user_version = 10;")?;
        tx.commit()?;
    }
    if current_version < 11 {
        // Compaction audit columns: which stage produced the row and token counts.
        let tx = conn.transaction()?;
        add_column_if_missing(
            &tx,
            "compaction",
            "method",
            "TEXT NOT NULL DEFAULT 'summary'",
        )?;
        add_column_if_missing(
            &tx,
            "compaction",
            "tokens_before",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        add_column_if_missing(
            &tx,
            "compaction",
            "tokens_after",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        tx.execute_batch("PRAGMA user_version = 11;")?;
        tx.commit()?;
    }
    if current_version < 12 {
        // Durable per-tool-call inspection (`Request::GetToolCall`): one row per
        // (session, agent, call). Session-scoped with a cascade delete, and
        // purged by `clear_context`, so no record survives the conversation it
        // describes. Payload TEXT is capped by the core with explicit flags.
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS tool_inspections (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                agent_id TEXT NOT NULL,
                call_id TEXT NOT NULL,
                name TEXT NOT NULL,
                arguments_json TEXT NOT NULL,
                arguments_truncated INTEGER NOT NULL DEFAULT 0,
                result TEXT,
                is_error INTEGER NOT NULL DEFAULT 0,
                result_truncated INTEGER NOT NULL DEFAULT 0,
                images_json TEXT NOT NULL,
                patches_json TEXT NOT NULL,
                truncated INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (session_id, agent_id, call_id)
            );

            CREATE INDEX IF NOT EXISTS idx_tool_inspections_session
                ON tool_inspections(session_id);

            PRAGMA user_version = 12;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 13 {
        // Loop-transport external session handle (`{transport, external_id}`)
        // so a resumed agent can pass `resume` after a daemon restart. NULL
        // for API-backed agents or before the transport assigns an id.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "agents", "external_session_json", "TEXT")?;
        tx.execute_batch("PRAGMA user_version = 13;")?;
        tx.commit()?;
    }
    if current_version < 14 {
        // Measured output speed per model (`crate::throughput`): one row per
        // (provider, model), a running mean capped at `MEAN_SAMPLE_CAP` samples;
        // the table itself is capped at `throughput::MAX_ROWS` rows.
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS model_throughput (
                provider TEXT NOT NULL,
                model TEXT NOT NULL,
                tps REAL NOT NULL,
                samples INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (provider, model)
            );

            PRAGMA user_version = 14;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 15 {
        // `ArchiveSession`: an archived session leaves `ListSessions` and keeps
        // its history. A column of its own, so `upsert_session` never resets it.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "sessions", "archived", "INTEGER NOT NULL DEFAULT 0")?;
        tx.execute_batch("PRAGMA user_version = 15;")?;
        tx.commit()?;
    }
    if current_version < 16 {
        // `PinSession`: a pinned session rides at the top of the list. Its own column, like
        // `archived`, so `upsert_session` never resets it.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "sessions", "pinned", "INTEGER NOT NULL DEFAULT 0")?;
        tx.execute_batch("PRAGMA user_version = 16;")?;
        tx.commit()?;
    }
    if current_version < 17 {
        // The task whose spool holds a call's whole output (`ReadToolOutput`): NULL for a
        // call that ran no command, and for every record written before this column.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "tool_inspections", "output_task", "TEXT")?;
        tx.execute_batch("PRAGMA user_version = 17;")?;
        tx.commit()?;
    }
    if current_version < 18 {
        // What real traffic taught about each route's prompt cache (`crate::cache_evidence`):
        // one aggregated row per (provider, model), the table capped at `cache_evidence::MAX_ROWS`.
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS cache_evidence (
                provider TEXT NOT NULL,
                model TEXT NOT NULL,
                p_hit REAL NOT NULL,
                p_samples INTEGER NOT NULL,
                ttl_lo INTEGER,
                ttl_hi INTEGER,
                cuts INTEGER NOT NULL,
                cuts_exact INTEGER NOT NULL,
                cuts_none INTEGER NOT NULL,
                cut_lost_max INTEGER NOT NULL,
                observations INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (provider, model)
            );

            PRAGMA user_version = 18;
            "#,
        )?;
        tx.commit()?;
    }
    if current_version < 19 {
        // The share of the kept prefix that cuts read back (`CacheEvidence::cut_share`).
        // Old rows: the cuts that read anything read most of it, the "none" ones nothing.
        let tx = conn.transaction()?;
        if add_column_if_missing(
            &tx,
            "cache_evidence",
            "cut_share",
            "REAL NOT NULL DEFAULT 1.0",
        )? {
            tx.execute_batch(
                "UPDATE cache_evidence SET cut_share = CAST(cuts - cuts_none AS REAL) / cuts
                 WHERE cuts > 0;",
            )?;
        }
        tx.execute_batch("PRAGMA user_version = 19;")?;
        tx.commit()?;
    }
    if current_version < 20 {
        // sessions.model is mutable. Older turns have no trustworthy route snapshot.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "usage", "economy_route", "TEXT")?;
        add_column_if_missing(&tx, "usage", "economy_requests", "INTEGER")?;
        tx.execute_batch("PRAGMA user_version = 20;")?;
        tx.commit()?;
    }
    if current_version < 21 {
        // Old turn rows have no breakdown. Keep their unpriced-row fallback, not
        // a made-up request count. A side request can name its exact route.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "usage", "requests", "INTEGER NOT NULL DEFAULT 0")?;
        add_column_if_missing(&tx, "usage", "unpriced_requests", "INTEGER")?;
        add_column_if_missing(&tx, "usage", "route", "TEXT")?;
        tx.execute_batch("PRAGMA user_version = 21;")?;
        tx.commit()?;
    }
    if current_version < 22 {
        // Turn totals cannot be split retrospectively. Start the bounded detail ledger empty.
        let tx = conn.transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS measurements (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                agent_id TEXT NOT NULL,
                record TEXT NOT NULL CHECK(json_valid(record)),
                PRIMARY KEY(session_id, seq)
             ) WITHOUT ROWID;
             PRAGMA user_version = 22;",
        )?;
        tx.commit()?;
    }
    if current_version < 23 {
        // Persist the failure detail alongside `terminal_stop = 'failed'` so
        // restart recovery reports the original error instead of a generic one.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "message_admissions", "terminal_error", "TEXT")?;
        tx.execute_batch("PRAGMA user_version = 23;")?;
        tx.commit()?;
    }
    if current_version < 24 {
        // Session cloning lineage (`CloneSession`): nullable so existing sessions
        // remain root sessions. Omitted from `upsert_session`'s update list so
        // ordinary metadata writes never clear lineage.
        let tx = conn.transaction()?;
        add_column_if_missing(&tx, "sessions", "parent_session_id", "TEXT")?;
        add_column_if_missing(&tx, "sessions", "branched_from_seq", "INTEGER")?;
        tx.execute_batch("PRAGMA user_version = 24;")?;
        tx.commit()?;
    }
    if current_version < 25 {
        // Indexes supporting cross-session `/usage` spend and token rollups by period and route.
        let tx = conn.transaction()?;
        tx.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_usage_created_at ON usage(created_at);
             CREATE INDEX IF NOT EXISTS idx_usage_route_created ON usage(route, created_at);
             PRAGMA user_version = 25;",
        )?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "schema_tests.rs"]
mod schema_tests;
