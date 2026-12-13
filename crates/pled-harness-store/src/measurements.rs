//! Prompt-free detail behind `usage`. The newest 8192 records per session survive
//! `/clear` like the totals, and are cascaded on session deletion. Export flags a
//! missing prefix; pruning never changes billing or the resumed request count.

use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;

use pled_harness_types::{AgentId, SessionId};
use rusqlite::{Connection, OpenFlags, params};
use serde::Serialize;

use crate::{Store, StoreError, txn::Txn};

const LIMIT: usize = 8192;

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename = "request")]
pub struct Request {
    pub at_ms: u64,
    pub kind: &'static str,
    pub route: String,
    pub transport: &'static str,
    /// Inclusive of both cache counters, just like `usage.input`.
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
    pub requests: u32,
    /// Exclusive threshold of the selected step; zero for base, null if unknown.
    pub price_tier: Option<u32>,
    pub price_source: &'static str,
    pub cost_usd: Option<f64>,
    pub estimated: bool,
    pub duration_ms: Option<u64>,
}

/// Held by the live turn until settlement, then committed once with its usage row.
#[derive(Debug, Default)]
pub struct Requests(VecDeque<Request>);

impl Requests {
    pub fn push(&mut self, request: Request) {
        // One extra entry makes even a single overlong turn trip the truncation marker.
        if self.0.len() > LIMIT {
            self.0.pop_front();
        }
        self.0.push_back(request);
    }

    pub(crate) fn save(
        &self,
        conn: &Connection,
        session: &SessionId,
        agent: &AgentId,
        turn_id: Option<&str>,
    ) -> Result<(), StoreError> {
        #[derive(Serialize)]
        struct Row<'a> {
            turn_id: Option<&'a str>,
            #[serde(flatten)]
            request: &'a Request,
        }
        for request in &self.0 {
            let record = serde_json::to_string(&Row { turn_id, request })?;
            append(conn, session.as_str(), agent.as_str(), &record)?;
        }
        Ok(())
    }
}

impl Store {
    pub async fn record_decision(
        &self,
        session: &SessionId,
        agent: &AgentId,
        decision: impl Serialize,
    ) -> Result<(), StoreError> {
        let record = serde_json::to_string(&decision)?;
        let session = session.clone();
        let agent = agent.clone();
        self.call(move |conn| {
            let tx = Txn::open(conn)?;
            append(&tx, session.as_str(), agent.as_str(), &record)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }
}

// The composite primary key supports both the last-sequence lookup and pruning
// without scanning the retained window on each write.
fn append(conn: &Connection, session: &str, agent: &str, record: &str) -> Result<(), StoreError> {
    let seq: i64 = conn
        .prepare_cached(
            "INSERT INTO measurements(session_id, seq, agent_id, record)
         SELECT ?1, COALESCE(MAX(seq), 0) + 1, ?2, ?3 FROM measurements WHERE session_id=?1
         RETURNING seq",
        )?
        .query_row(params![session, agent, record], |r| r.get(0))?;
    if seq > LIMIT as i64 {
        conn.prepare_cached("DELETE FROM measurements WHERE session_id=?1 AND seq<=?2")?
            .execute(params![session, seq - LIMIT as i64])?;
    }
    Ok(())
}

/// Stream a read-only snapshot as JSONL without starting a writer or running migrations.
pub fn export(path: &Path, mut out: impl Write) -> Result<(), StoreError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    crate::schema::validate_schema_version(&conn)?;
    let mut stmt = conn.prepare(
        "SELECT session_id, seq, json_set(record, '$.session_id', session_id, '$.agent_id', agent_id)
         FROM measurements ORDER BY session_id, seq",
    )?;
    let mut rows = stmt.query([])?;
    let mut previous = String::new();
    while let Some(row) = rows.next()? {
        let session = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
        if previous != session {
            if row.get::<_, i64>(1)? > 1 {
                writeln!(
                    out,
                    "{}",
                    serde_json::json!({"type":"truncated", "session_id":session})
                )?;
            }
            previous.clear();
            previous.push_str(session);
        }
        writeln!(
            out,
            "{}",
            row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?
        )?;
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
#[path = "measurements_tests.rs"]
mod measurements_tests;
