//! Agent lifecycle, history handover, and restoration queries.

use std::collections::BTreeSet;
use std::sync::Arc;

use pled_harness_types::{
    AgentId, AgentInfo, AgentKind, AgentStatus, Effort, Message, ModelRoute, SessionId,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::super::{AgentRestore, ExternalSessionRef, message};
use super::compaction::save_compaction;
use crate::StoreError;
use crate::txn::Txn;

fn agent_kind_to_str(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Main => "main",
        AgentKind::Sub => "sub",
    }
}

fn agent_kind_from_str(s: &str) -> AgentKind {
    match s {
        "main" => AgentKind::Main,
        _ => AgentKind::Sub,
    }
}

fn agent_status_to_str(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Idle => "idle",
        AgentStatus::Thinking => "thinking",
        AgentStatus::RunningTool => "running_tool",
        AgentStatus::WaitingApproval => "waiting_approval",
        AgentStatus::WaitingParent => "waiting_parent",
        AgentStatus::Finished => "finished",
        AgentStatus::Failed => "failed",
        AgentStatus::Stopped => "stopped",
    }
}

fn agent_status_from_str(s: &str) -> AgentStatus {
    match s {
        "idle" => AgentStatus::Idle,
        "thinking" => AgentStatus::Thinking,
        "running_tool" => AgentStatus::RunningTool,
        "waiting_approval" => AgentStatus::WaitingApproval,
        // `waiting_orchestrator` is what a pre-merge branch build stored.
        "waiting_parent" | "waiting_orchestrator" => AgentStatus::WaitingParent,
        "finished" => AgentStatus::Finished,
        "failed" => AgentStatus::Failed,
        "stopped" => AgentStatus::Stopped,
        _ => AgentStatus::Idle,
    }
}

/// A JSON array of `seq`, so detach predicates stay one statement per table
/// instead of one statement per message.
fn seq_set_json(seqs: &BTreeSet<u64>) -> String {
    let mut json = String::with_capacity(seqs.len() * 4 + 2);
    json.push('[');
    for (index, seq) in seqs.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str(&seq.to_string());
    }
    json.push(']');
    json
}

/// Rows past the compaction summary that the fresh agent did not retain, so they
/// belong to the detached agent. `seq` is never null in `messages`, while an
/// admission without a `message_seq` cannot be placed on either side of the
/// handover and stays with the old owner.
fn moved_seq_predicate(column: &str, summary_index: usize, retained_index: usize) -> String {
    format!(
        "(?{summary_index} IS NULL OR {column} > ?{summary_index}) \
         AND {column} NOT IN (SELECT value FROM json_each(?{retained_index}))"
    )
}

fn moved_message_predicate() -> String {
    format!(
        "session_id = ?1 AND agent_id = ?2 AND {}",
        moved_seq_predicate("seq", 3, 4)
    )
}

fn moved_admission_predicate() -> String {
    format!(
        "session_id = ?2 AND agent_id = ?3 AND message_seq IS NOT NULL AND {}",
        moved_seq_predicate("message_seq", 4, 5)
    )
}

pub fn upsert_agent(
    conn: &mut Connection,
    session: &SessionId,
    info: &AgentInfo,
    prompt: Option<&str>,
) -> Result<(), StoreError> {
    let tx = Txn::open(conn)?;
    upsert_agent_in_unit_of_work(&tx, session, info, prompt)?;
    tx.commit()?;
    Ok(())
}

/// A contiguous, unchanged parent window can be copied without serializing it again.
/// `rows` holds everything else, including the child's own prompt.
#[derive(Default)]
pub struct SpawnHistory {
    pub parent_window: Option<std::ops::RangeInclusive<u64>>,
    pub rows: Vec<(u64, Arc<Message>)>,
    pub summary: Option<(String, u64)>,
}

/// Create the agent, tool set and snapshot atomically. `false` means a parent
/// write hasn't landed: nothing was committed, supply the in-memory rows instead.
pub fn create_agent_with_history(
    conn: &mut Connection,
    session: &SessionId,
    info: &AgentInfo,
    prompt: Option<&str>,
    tools: &[String],
    history: &SpawnHistory,
) -> Result<bool, StoreError> {
    let tx = Txn::open(conn)?;
    upsert_agent_in_unit_of_work(&tx, session, info, prompt)?;
    if let Some(window) = &history.parent_window {
        let parent = info
            .parent
            .as_ref()
            .ok_or_else(|| StoreError::Invalid("cannot copy a history without a parent".into()))?;
        let start = i64::try_from(*window.start())
            .map_err(|_| StoreError::Invalid("message seq overflows i64".into()))?;
        let end = i64::try_from(*window.end())
            .map_err(|_| StoreError::Invalid("message seq overflows i64".into()))?;
        let copied = tx.execute(
            "INSERT INTO messages (session_id, agent_id, seq, role, content_json, text, hidden, created_at)
             SELECT session_id, ?1, seq, role, content_json, text, hidden, created_at
             FROM messages WHERE session_id = ?2 AND agent_id = ?3 AND seq BETWEEN ?4 AND ?5",
            params![info.id.as_str(), session.as_str(), parent.as_str(), start, end],
        )?;
        if window.is_empty() || copied as u64 != window.end() - window.start() + 1 {
            return Ok(false);
        }
    }
    if let Some((summary, upto)) = &history.summary {
        save_compaction(&tx, session, &info.id, summary, *upto)?;
    }
    tx.execute(
        "UPDATE agents SET tools_json = ?3 WHERE session_id = ?1 AND id = ?2;",
        params![
            session.as_str(),
            info.id.as_str(),
            serde_json::to_string(tools)?
        ],
    )?;
    for (seq, message) in &history.rows {
        message::append_message_in_unit_of_work(&tx, session, &info.id, *seq, message)?;
    }
    tx.commit()?;
    Ok(true)
}

/// Upserts inside a unit of work the caller already owns, for the same reason
/// [`message::append_message_in_unit_of_work`] does not open one.
fn upsert_agent_in_unit_of_work(
    conn: &Connection,
    session: &SessionId,
    info: &AgentInfo,
    prompt: Option<&str>,
) -> Result<(), StoreError> {
    let kind = agent_kind_to_str(info.kind);
    let status = agent_status_to_str(info.status);
    let model = format!("{}/{}", info.model.provider, info.model.model);
    let parent = info.parent.as_ref().map(|p| p.as_str());

    conn.execute(
        r#"
        INSERT INTO agents (
            id, session_id, name, kind, status, activity, parent_id, prompt,
            model, effort, started_at, finished_at, tokens_in, tokens_out, summary, error
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
        ON CONFLICT(session_id, id) DO UPDATE SET
            name = excluded.name,
            kind = excluded.kind,
            status = excluded.status,
            activity = excluded.activity,
            parent_id = excluded.parent_id,
            prompt = COALESCE(excluded.prompt, agents.prompt),
            model = excluded.model,
            effort = excluded.effort,
            started_at = excluded.started_at,
            finished_at = excluded.finished_at,
            tokens_in = excluded.tokens_in,
            tokens_out = excluded.tokens_out,
            summary = excluded.summary,
            error = excluded.error;
        "#,
        params![
            info.id.as_str(),
            session.as_str(),
            info.name.as_str(),
            kind,
            status,
            info.activity.as_deref(),
            parent,
            prompt,
            model,
            info.effort.as_str(),
            info.started_at_ms as i64,
            info.finished_at_ms.map(|t| t as i64),
            info.tokens_in as i64,
            info.tokens_out as i64,
            info.summary.as_deref(),
            info.error.as_deref(),
        ],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn detach_agent(
    conn: &mut Connection,
    session: &SessionId,
    info: &AgentInfo,
    prompt: Option<&str>,
    rows: &[(u64, Arc<Message>)],
    retained_seqs: &[u64],
    summary_upto: Option<u64>,
    old_owner: &AgentId,
    new_owner: &AgentId,
) -> Result<(), StoreError> {
    let tx = Txn::open(conn)?;
    upsert_agent_in_unit_of_work(&tx, session, info, prompt)?;

    let retained_seqs = retained_seqs.iter().copied().collect::<BTreeSet<_>>();
    let retained_json = seq_set_json(&retained_seqs);
    let summary_upto = summary_upto.map(|upto| upto as i64);

    message::purge_messages(
        &tx,
        &moved_message_predicate(),
        &[
            Value::Text(session.as_str().to_string()),
            Value::Text(old_owner.as_str().to_string()),
            summary_upto.map_or(Value::Null, Value::Integer),
            Value::Text(retained_json.clone()),
        ],
    )?;

    tx.execute(
        &format!(
            "UPDATE message_admissions SET agent_id = ?1 WHERE {};",
            moved_admission_predicate()
        ),
        params![
            new_owner.as_str(),
            session.as_str(),
            old_owner.as_str(),
            summary_upto,
            retained_json,
        ],
    )?;

    for (seq, message) in rows {
        message::append_message_in_unit_of_work(&tx, session, &info.id, *seq, message.as_ref())?;
    }

    if let Some((summary, upto_seq)) = tx
        .query_row(
            "SELECT summary, upto_seq FROM compaction WHERE session_id = ?1 AND agent_id = ?2;",
            params![session.as_str(), old_owner.as_str()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?
    {
        tx.execute(
            "INSERT INTO compaction (session_id, agent_id, summary, upto_seq) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(session_id, agent_id) DO UPDATE SET summary = excluded.summary, upto_seq = excluded.upto_seq;",
            params![session.as_str(), new_owner.as_str(), summary, upto_seq],
        )?;
    }
    tx.execute(
        "UPDATE tasks SET owner_agent = ?1 WHERE session_id = ?2 AND owner_agent = ?3;",
        params![new_owner.as_str(), session.as_str(), old_owner.as_str()],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn rollback_detach(
    conn: &mut Connection,
    session: &SessionId,
    detached: &AgentId,
    rows: &[(u64, Arc<Message>)],
    old_owner: &AgentId,
) -> Result<(), StoreError> {
    let tx = Txn::open(conn)?;
    message::purge_messages(
        &tx,
        "session_id = ?1 AND agent_id = ?2",
        &[
            Value::Text(session.as_str().to_string()),
            Value::Text(detached.as_str().to_string()),
        ],
    )?;
    tx.execute(
        "DELETE FROM agents WHERE session_id = ?1 AND id = ?2;",
        params![session.as_str(), detached.as_str()],
    )?;
    tx.execute(
        "DELETE FROM compaction WHERE session_id = ?1 AND agent_id = ?2;",
        params![session.as_str(), detached.as_str()],
    )?;
    for (seq, message) in rows {
        message::append_message_in_unit_of_work(&tx, session, old_owner, *seq, message.as_ref())?;
    }
    tx.execute(
        "UPDATE message_admissions SET agent_id = ?1 WHERE session_id = ?2 AND agent_id = ?3;",
        params![old_owner.as_str(), session.as_str(), detached.as_str()],
    )?;
    tx.execute(
        "UPDATE tasks SET owner_agent = ?1 WHERE session_id = ?2 AND owner_agent = ?3;",
        params![old_owner.as_str(), session.as_str(), detached.as_str()],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn list_agents(conn: &Connection, session: &SessionId) -> Result<Vec<AgentInfo>, StoreError> {
    let mut stmt = conn.prepare_cached(
        r#"
        SELECT id, name, kind, status, activity, parent_id, model, effort, started_at, finished_at, tokens_in, tokens_out, summary, error
        FROM agents
        WHERE session_id = ?1
        ORDER BY started_at ASC, id ASC;
        "#,
    )?;
    let rows = stmt.query_map(params![session.as_str()], read_info)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn agents_with_restore(
    conn: &Connection,
    session: &SessionId,
) -> Result<Vec<(AgentInfo, AgentRestore)>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, name, kind, status, activity, parent_id, model, effort, started_at, finished_at,
                tokens_in, tokens_out, summary, error, prompt, stopped_by, tools_json, external_session_json
         FROM agents WHERE session_id = ?1 ORDER BY started_at ASC, id ASC",
    )?;
    let mut rows = stmt.query(params![session.as_str()])?;
    let mut agents = Vec::new();
    while let Some(row) = rows.next()? {
        agents.push((read_info(row)?, read_restore(row, 14)?));
    }
    Ok(agents)
}

fn read_info(row: &Row<'_>) -> rusqlite::Result<AgentInfo> {
    let id_str: String = row.get(0)?;
    let name: String = row.get(1)?;
    let kind_str: String = row.get(2)?;
    let status_str: String = row.get(3)?;
    let activity: Option<String> = row.get(4)?;
    let parent_str: Option<String> = row.get(5)?;
    let model_str: String = row.get(6)?;
    let effort_str: String = row.get(7)?;
    let started_at: i64 = row.get(8)?;
    let finished_at: Option<i64> = row.get(9)?;
    let tokens_in: i64 = row.get(10)?;
    let tokens_out: i64 = row.get(11)?;
    let summary: Option<String> = row.get(12)?;
    let error: Option<String> = row.get(13)?;

    let model = ModelRoute::parse_lossy(&model_str)
        .unwrap_or_else(|| ModelRoute::new("unknown", model_str));
    let effort = Effort::parse(&effort_str).unwrap_or_default();
    let kind = agent_kind_from_str(&kind_str);
    let status = agent_status_from_str(&status_str);

    Ok(AgentInfo {
        id: AgentId::new(id_str),
        name,
        kind,
        status,
        activity,
        parent: parent_str.map(AgentId::new),
        started_at_ms: started_at as u64,
        finished_at_ms: finished_at.map(|t| t as u64),
        tokens_in: tokens_in as u64,
        tokens_out: tokens_out as u64,
        model,
        effort,
        summary,
        error,
    })
}

/// What a reopen restores an agent with beyond its `AgentInfo`; all `None`
/// for an agent with no row.
pub fn agent_restore(
    conn: &Connection,
    session: &SessionId,
    agent: &AgentId,
) -> Result<AgentRestore, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT prompt, stopped_by, tools_json, external_session_json FROM agents WHERE session_id = ?1 AND id = ?2;",
    )?;
    let mut rows = stmt.query(params![session.as_str(), agent.as_str()])?;
    match rows.next()? {
        Some(row) => read_restore(row, 0),
        None => Ok(AgentRestore::default()),
    }
}

fn read_restore(row: &Row<'_>, start: usize) -> Result<AgentRestore, StoreError> {
    let tools: Option<String> = row.get(start + 2)?;
    let external_session: Option<String> = row.get(start + 3)?;
    Ok(AgentRestore {
        prompt: row.get(start)?,
        stopped_by: row.get(start + 1)?,
        tools: tools.map(|json| serde_json::from_str(&json)).transpose()?,
        external_session: external_session
            .map(|json| serde_json::from_str(&json))
            .transpose()?,
    })
}

/// Record who stopped `agent` (`None`: the stop no longer stands). Only this
/// writes the column: an `AgentInfo` upsert leaves it as it is.
pub fn set_agent_stopped_by(
    conn: &Connection,
    session: &SessionId,
    agent: &AgentId,
    stopped_by: Option<&str>,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE agents SET stopped_by = ?3 WHERE session_id = ?1 AND id = ?2;",
        params![session.as_str(), agent.as_str(), stopped_by],
    )?;
    Ok(())
}

/// Persist or clear the external CLI session reference for `agent`. Only this
/// and `clear_context` write the column; normal `AgentInfo` upserts leave it alone.
pub fn set_agent_external_session(
    conn: &Connection,
    session: &SessionId,
    agent: &AgentId,
    external_session: Option<&ExternalSessionRef>,
) -> Result<(), StoreError> {
    let json = external_session.map(serde_json::to_string).transpose()?;
    conn.execute(
        "UPDATE agents SET external_session_json = ?3 WHERE session_id = ?1 AND id = ?2;",
        params![session.as_str(), agent.as_str(), json],
    )?;
    Ok(())
}
