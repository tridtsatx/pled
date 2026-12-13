//! Task persistence, ownership, and row decoding.

use std::path::PathBuf;

use pled_harness_types::{AgentId, SessionId, TaskId, TaskInfo, TaskProgress, TaskStatus};
use rusqlite::{Connection, params};

use crate::StoreError;

pub(crate) fn task_status_to_str(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Running => "running",
        TaskStatus::Completed => "completed",
        TaskStatus::Failed => "failed",
        TaskStatus::Killed => "killed",
    }
}

fn task_status_from_str(s: &str) -> TaskStatus {
    match s {
        "running" => TaskStatus::Running,
        "completed" => TaskStatus::Completed,
        "failed" => TaskStatus::Failed,
        "killed" => TaskStatus::Killed,
        _ => TaskStatus::Running,
    }
}

pub fn upsert_task(conn: &mut Connection, info: &TaskInfo) -> Result<(), StoreError> {
    upsert_task_checked(conn, info).map(|_| ())
}

pub fn upsert_task_checked(conn: &mut Connection, info: &TaskInfo) -> Result<bool, StoreError> {
    let cwd_str = info.cwd.to_string_lossy().to_string();
    let output_str = info.output_path.to_string_lossy().to_string();
    let status = task_status_to_str(info.status);
    let backgrounded = if info.backgrounded { 1 } else { 0 };
    let acked = if info.acked { 1 } else { 0 };
    let progress_json = info
        .progress
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;

    let changed = conn.execute(
        r#"
        INSERT INTO tasks (
            id, session_id, owner_agent, label, command, cwd, status,
            backgrounded, exit_code, started_at, ended_at, output_path, output_bytes,
            progress_json, warnings, errors, acked
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
        ON CONFLICT(id) DO UPDATE SET
            session_id = excluded.session_id,
            owner_agent = excluded.owner_agent,
            label = excluded.label,
            command = excluded.command,
            cwd = excluded.cwd,
            status = excluded.status,
            backgrounded = excluded.backgrounded,
            exit_code = excluded.exit_code,
            started_at = excluded.started_at,
            ended_at = excluded.ended_at,
            output_path = excluded.output_path,
            output_bytes = excluded.output_bytes,
            progress_json = excluded.progress_json,
            warnings = excluded.warnings,
            errors = excluded.errors,
            acked = excluded.acked
        WHERE tasks.session_id = excluded.session_id
          AND tasks.owner_agent = excluded.owner_agent
          AND (
              tasks.status NOT IN ('completed', 'failed', 'killed')
              OR excluded.status = tasks.status
          );
        "#,
        params![
            info.id.as_str(),
            info.session.as_str(),
            info.owner.as_str(),
            info.label.as_str(),
            info.command.as_str(),
            cwd_str,
            status,
            backgrounded,
            info.exit_code,
            info.started_at_ms as i64,
            info.ended_at_ms.map(|t| t as i64),
            output_str,
            info.output_bytes as i64,
            progress_json,
            info.warnings as i64,
            info.errors as i64,
            acked,
        ],
    )?;
    Ok(changed == 1)
}

const TASK_COLUMNS: &str = "id, session_id, owner_agent, label, command, cwd, status, \
                           backgrounded, exit_code, started_at, ended_at, output_path, \
                           output_bytes, progress_json, warnings, errors, acked";

pub fn reassign_task_owner(
    conn: &Connection,
    session: &SessionId,
    from: &AgentId,
    to: &AgentId,
) -> Result<Vec<TaskInfo>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        r#"
        UPDATE tasks SET owner_agent = ?1
        WHERE session_id = ?2 AND owner_agent = ?3
        RETURNING {TASK_COLUMNS};
        "#
    ))?;
    let rows = stmt.query_map(
        params![to.as_str(), session.as_str(), from.as_str()],
        task_info_from_row,
    )?;
    let mut changed = Vec::new();
    for row in rows {
        changed.push(row?);
    }
    Ok(changed)
}

fn task_info_from_row(row: &rusqlite::Row) -> Result<TaskInfo, rusqlite::Error> {
    let id_str: String = row.get(0)?;
    let session_str: String = row.get(1)?;
    let owner_str: String = row.get(2)?;
    let label: String = row.get(3)?;
    let command: String = row.get(4)?;
    let cwd_str: String = row.get(5)?;
    let status_str: String = row.get(6)?;
    let backgrounded: i64 = row.get(7)?;
    let exit_code: Option<i32> = row.get(8)?;
    let started_at: i64 = row.get(9)?;
    let ended_at: Option<i64> = row.get(10)?;
    let output_str: String = row.get(11)?;
    let output_bytes: i64 = row.get(12)?;
    let progress_str: Option<String> = row.get(13)?;
    let warnings: i64 = row.get(14)?;
    let errors: i64 = row.get(15)?;
    let acked: i64 = row.get(16)?;

    let progress = match progress_str {
        Some(text) => serde_json::from_str::<TaskProgress>(&text).ok(),
        None => None,
    };

    Ok(TaskInfo {
        id: TaskId::new(id_str),
        session: SessionId::new(session_str),
        owner: AgentId::new(owner_str),
        label,
        command,
        cwd: PathBuf::from(cwd_str),
        status: task_status_from_str(&status_str),
        backgrounded: backgrounded != 0,
        exit_code,
        started_at_ms: started_at as u64,
        ended_at_ms: ended_at.map(|value| value as u64),
        progress,
        warnings: warnings as u32,
        errors: errors as u32,
        output_path: PathBuf::from(output_str),
        output_bytes: output_bytes as u64,
        acked: acked != 0,
        timed_out: false,
    })
}

pub fn list_tasks(conn: &Connection, session: &SessionId) -> Result<Vec<TaskInfo>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        r#"
        SELECT {TASK_COLUMNS}
        FROM tasks
        WHERE session_id = ?1
        ORDER BY started_at ASC, id ASC;
        "#
    ))?;

    let rows = stmt.query_map(params![session.as_str()], task_info_from_row)?;

    let mut result = Vec::new();
    for r in rows {
        result.push(r?);
    }
    Ok(result)
}
