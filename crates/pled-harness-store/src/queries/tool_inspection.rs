//! Durable per-tool-call inspection records for `Request::GetToolCall`.
//!
//! One row per (session, agent, call): the actual arguments, the actual
//! (redacted) result, image refs and immutable file before/after snapshots.
//! Rows belong to the session: `clear_context` deletes them and the
//! `sessions` foreign key cascades on `delete_session`, so no inspection data
//! survives the conversation it describes. Payloads are bounded by the core
//! before they arrive (see `pled_harness_core::tool_inspection`); the store keeps
//! whatever strings it is handed.

use pled_harness_types::{AgentId, CallId, SessionId, TaskId};
use rusqlite::{OptionalExtension, params};

use crate::StoreError;

/// One persisted inspection record. `arguments_json`/`images_json`/
/// `patches_json` are JSON of the wire DTOs (`serde_json::Value`,
/// `Vec<ImageRef>`, `Vec<ToolFilePatch>`); `result` is the redacted full
/// result text, `None` when the call never produced one.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolInspectionRecord {
    pub session: SessionId,
    pub agent: AgentId,
    pub call_id: CallId,
    pub name: String,
    pub arguments_json: String,
    pub arguments_truncated: bool,
    pub result: Option<String>,
    pub is_error: bool,
    pub result_truncated: bool,
    pub images_json: String,
    pub patches_json: String,
    pub truncated: bool,
    /// The task whose spool holds the call's whole output, when it ran a command.
    pub output_task: Option<TaskId>,
    pub created_at_ms: u64,
}

fn row_to_record(row: &rusqlite::Row<'_>) -> Result<ToolInspectionRecord, rusqlite::Error> {
    Ok(ToolInspectionRecord {
        session: SessionId::from(row.get::<_, String>(0)?),
        agent: AgentId::from(row.get::<_, String>(1)?),
        call_id: CallId::from(row.get::<_, String>(2)?),
        name: row.get(3)?,
        arguments_json: row.get(4)?,
        arguments_truncated: row.get::<_, i64>(5)? != 0,
        result: row.get(6)?,
        is_error: row.get::<_, i64>(7)? != 0,
        result_truncated: row.get::<_, i64>(8)? != 0,
        images_json: row.get(9)?,
        patches_json: row.get(10)?,
        truncated: row.get::<_, i64>(11)? != 0,
        created_at_ms: row.get::<_, i64>(12)? as u64,
        output_task: row.get::<_, Option<String>>(13)?.map(TaskId::new),
    })
}

const COLUMNS: &str = "session_id, agent_id, call_id, name, arguments_json, arguments_truncated, \
     result, is_error, result_truncated, images_json, patches_json, truncated, created_at, \
     output_task";

/// Insert or replace the record for one call. A retry of the same call
/// overwrites rather than duplicating.
pub(crate) fn save_tool_inspection(
    conn: &rusqlite::Connection,
    record: &ToolInspectionRecord,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT OR REPLACE INTO tool_inspections (session_id, agent_id, call_id, name, \
         arguments_json, arguments_truncated, result, is_error, result_truncated, \
         images_json, patches_json, truncated, created_at, output_task) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14);",
        params![
            record.session.as_str(),
            record.agent.as_str(),
            record.call_id.as_str(),
            record.name,
            record.arguments_json,
            i64::from(record.arguments_truncated),
            record.result,
            i64::from(record.is_error),
            i64::from(record.result_truncated),
            record.images_json,
            record.patches_json,
            i64::from(record.truncated),
            record.created_at_ms as i64,
            record.output_task.as_ref().map(TaskId::as_str),
        ],
    )?;
    Ok(())
}

pub(crate) fn load_tool_inspection(
    conn: &rusqlite::Connection,
    session: &SessionId,
    agent: &AgentId,
    call_id: &CallId,
) -> Result<Option<ToolInspectionRecord>, StoreError> {
    let row = conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM tool_inspections \
                 WHERE session_id = ?1 AND agent_id = ?2 AND call_id = ?3;"
            ),
            params![session.as_str(), agent.as_str(), call_id.as_str()],
            row_to_record,
        )
        .optional()?;
    Ok(row)
}
