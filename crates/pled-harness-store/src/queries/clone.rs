//! Cloning or branching a session into a new independent session (`Request::CloneSession`).

use std::collections::{BTreeSet, HashSet};

use pled_harness_types::{
    AgentId, CallId, ContentBlock, Message, NAME_MAX_CHARS, SessionId, SessionMeta,
};
use rusqlite::{Connection, params};

use crate::StoreError;
use crate::txn::Txn;

#[cfg(test)]
#[path = "clone_tests.rs"]
mod clone_tests;

const CANCELLED_TOOL_RESULT_TEXT: &str = "[cancelled: session branched before tool result]";

struct CopiedTranscript {
    max_source_seq: Option<u64>,
    call_ids: BTreeSet<String>,
    dangling_tool_uses: Vec<CallId>,
}

fn default_clone_name(source: &SessionMeta, is_branch: bool) -> String {
    let suffix = if is_branch { " (branch)" } else { " (clone)" };
    let base = match source.name.as_deref().filter(|s| !s.is_empty()) {
        Some(name) => name.to_string(),
        None => source.title(),
    };
    let max_base_chars = NAME_MAX_CHARS.saturating_sub(suffix.chars().count());
    let base_trimmed = if base.chars().count() > max_base_chars {
        base.chars().take(max_base_chars).collect()
    } else {
        base
    };
    format!("{base_trimmed}{suffix}")
}

fn inspect_copied_messages(
    conn: &Connection,
    session: &SessionId,
    agent: &AgentId,
) -> Result<CopiedTranscript, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, role, content_json FROM messages \
         WHERE session_id = ?1 AND agent_id = ?2 \
         ORDER BY seq ASC;",
    )?;
    let rows = stmt.query_map(params![session.as_str(), agent.as_str()], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;

    let mut max_source_seq: Option<u64> = None;
    let mut call_ids = BTreeSet::new();
    let mut answered = HashSet::new();
    // Only the trailing assistant message (immediately before any trailing tool
    // results) can receive synthetic `Role::Tool` replies without breaking role
    // alternation for providers.
    let mut tail_tool_uses: Vec<CallId> = Vec::new();
    let mut seen_tail_role = false;
    let mut in_trailing_tools = true;
    let mut collected = Vec::new();

    for row in rows {
        let (seq, role, content_json) = row?;
        let seq = u64::try_from(seq)
            .map_err(|_| StoreError::Invalid(format!("negative message seq {seq}")))?;
        max_source_seq = Some(seq);
        if content_json.contains("tool_use") || content_json.contains("tool_result") {
            let msg: Message = serde_json::from_str(&content_json)?;
            for block in &msg.content {
                match block {
                    ContentBlock::ToolUse { id, .. } => {
                        call_ids.insert(id.as_str().to_string());
                    }
                    ContentBlock::ToolResult { call_id, .. } => {
                        let id = call_id.as_str().to_string();
                        answered.insert(id.clone());
                        call_ids.insert(id);
                    }
                    ContentBlock::Text { .. }
                    | ContentBlock::Reasoning { .. }
                    | ContentBlock::Image { .. } => {}
                }
            }
            collected.push((role, Some(msg)));
        } else {
            collected.push((role, None));
        }
    }

    for (role, maybe_msg) in collected.into_iter().rev() {
        if role == "tool" && in_trailing_tools {
            continue;
        }
        in_trailing_tools = false;
        if seen_tail_role {
            break;
        }
        seen_tail_role = true;
        if role == "assistant"
            && let Some(msg) = maybe_msg
        {
            let mut seen = HashSet::new();
            for block in msg.content {
                if let ContentBlock::ToolUse { id, .. } = block
                    && !answered.contains(id.as_str())
                    && seen.insert(id.as_str().to_string())
                {
                    tail_tool_uses.push(id);
                }
            }
        }
    }

    Ok(CopiedTranscript {
        max_source_seq,
        call_ids,
        dangling_tool_uses: tail_tool_uses,
    })
}

fn copy_main_messages(
    conn: &Connection,
    source: &SessionId,
    new_id: &SessionId,
    main: &AgentId,
    cutoff: Option<(i64, bool)>,
) -> Result<(), StoreError> {
    match cutoff {
        None => {
            conn.execute(
                "INSERT INTO messages (session_id, agent_id, seq, role, content_json, text, hidden, created_at)
                 SELECT ?1, agent_id, seq, role, content_json, text, hidden, created_at
                 FROM messages
                 WHERE session_id = ?2 AND agent_id = ?3
                   AND NOT EXISTS (
                       SELECT 1 FROM message_admissions AS admission
                       WHERE admission.session_id = ?2
                         AND admission.agent_id = ?3
                         AND admission.message_seq = messages.seq
                         AND admission.state = 'terminal'
                         AND admission.terminal_stop IN ('interrupted', 'cancelled', 'skipped')
                   )
                 ORDER BY seq ASC;",
                params![new_id.as_str(), source.as_str(), main.as_str()],
            )?;
        }
        Some((seq, false)) => {
            conn.execute(
                "INSERT INTO messages (session_id, agent_id, seq, role, content_json, text, hidden, created_at)
                 SELECT ?1, agent_id, seq, role, content_json, text, hidden, created_at
                 FROM messages
                 WHERE session_id = ?2 AND agent_id = ?3 AND seq <= ?4
                   AND NOT EXISTS (
                       SELECT 1 FROM message_admissions AS admission
                       WHERE admission.session_id = ?2
                         AND admission.agent_id = ?3
                         AND admission.message_seq = messages.seq
                         AND admission.state = 'terminal'
                         AND admission.terminal_stop IN ('interrupted', 'cancelled', 'skipped')
                   )
                 ORDER BY seq ASC;",
                params![new_id.as_str(), source.as_str(), main.as_str(), seq],
            )?;
        }
        Some((seq, true)) => {
            conn.execute(
                "INSERT INTO messages (session_id, agent_id, seq, role, content_json, text, hidden, created_at)
                 SELECT ?1, agent_id, seq, role, content_json, text, hidden, created_at
                 FROM messages
                 WHERE session_id = ?2 AND agent_id = ?3 AND seq < ?4
                   AND NOT EXISTS (
                       SELECT 1 FROM message_admissions AS admission
                       WHERE admission.session_id = ?2
                         AND admission.agent_id = ?3
                         AND admission.message_seq = messages.seq
                         AND admission.state = 'terminal'
                         AND admission.terminal_stop IN ('interrupted', 'cancelled', 'skipped')
                   )
                 ORDER BY seq ASC;",
                params![new_id.as_str(), source.as_str(), main.as_str(), seq],
            )?;
        }
    }
    Ok(())
}

/// Clone `source` (full copy when `upto_seq` is `None`, or branch when `Some(seq)`)
/// into `new_id` in a single SQLite transaction.
///
/// Lineage contract:
/// - Full clone (`upto_seq == None`): copies all non-cancelled `main` messages,
///   `main`'s compaction row, `plans`, and matching `tool_inspections` (with
///   `output_task = NULL`); stores `branched_from_seq = None`.
/// - Inclusive branch (`upto_seq == Some(seq), exclusive == false`): copies
///   non-cancelled `main` messages with `seq <= seq`; stores `branched_from_seq = Some(seq)`.
/// - Exclusive branch (`upto_seq == Some(seq), exclusive == true`): copies
///   non-cancelled `main` messages with `seq < seq`; stores `branched_from_seq` as
///   the highest copied source `seq` (or `None` when zero messages qualify).
/// - On any branch, `plans` are dropped and `compaction` is copied only when
///   `compaction.upto_seq <= max_copied_source_seq`.
/// - Trailing unanswered `ToolUse` blocks in the copied `main` transcript are healed
///   with synthetic error `Role::Tool` messages using sequential `seq` values right
///   after the last copied message.
/// - Subagents, `usage`, `tasks`, `task_admissions`, `cron_jobs`,
///   `message_admissions`, `attach_admissions`, and `measurements` are never copied.
/// - FTS (`messages_fts`) stays in sync via the `messages_fts_ai` insert trigger.
pub fn clone_session(
    conn: &mut Connection,
    source: &SessionId,
    new_id: &SessionId,
    upto_seq: Option<u64>,
    exclusive: bool,
    name: Option<&str>,
) -> Result<SessionMeta, StoreError> {
    if source == new_id {
        return Err(StoreError::Invalid(
            "cannot clone a session onto itself".to_string(),
        ));
    }

    let cutoff = upto_seq
        .map(|seq| {
            i64::try_from(seq)
                .map(|v| (v, exclusive))
                .map_err(|_| StoreError::Invalid("branch seq overflows i64".to_string()))
        })
        .transpose()?;

    let tx = Txn::open(conn)?;
    let source_meta = super::session::get_session(&tx, source)?
        .ok_or_else(|| StoreError::NotFound(format!("session {}", source.as_str())))?;

    let is_branch = upto_seq.is_some();
    let clone_name = name
        .map(str::to_string)
        .unwrap_or_else(|| default_clone_name(&source_meta, is_branch));
    let now_ms = pled_harness_types::now_ms() as i64;

    // Insert session header first so foreign keys on child rows hold; lineage
    // (`branched_from_seq`) is finalized below once we know `max_source_seq`.
    tx.execute(
        "INSERT INTO sessions (
             id, name, cwd, git_branch, created_at, updated_at, model, effort, mode,
             first_prompt, meta_json, zdr, archived, pinned, parent_session_id, branched_from_seq
         )
         SELECT
             ?1, ?2, cwd, git_branch, ?3, ?3, model, effort, mode,
             first_prompt, meta_json, zdr, 0, 0, ?4, NULL
         FROM sessions
         WHERE id = ?5;",
        params![
            new_id.as_str(),
            clone_name,
            now_ms,
            source.as_str(),
            source.as_str(),
        ],
    )?;

    let main = AgentId::main();
    // For full clones (upto_seq == None), preserve Antigravity external sessions as a
    // deferred native `session/fork` (`pending_fork`). Partial branches stay NULL (text-seed).
    let cloned_external_json: Option<String> = if upto_seq.is_none() {
        let raw: Option<String> = tx
            .query_row(
                "SELECT external_session_json FROM agents WHERE session_id = ?1 AND id = ?2;",
                params![source.as_str(), main.as_str()],
                |row| row.get(0),
            )
            .ok()
            .flatten();
        raw.and_then(|json| {
            let ext: super::ExternalSessionRef = serde_json::from_str(&json).ok()?;
            if ext.transport != "antigravity" {
                return None;
            }
            let src = ext.resume_id().or_else(|| ext.fork_source_id())?;
            serde_json::to_string(&super::ExternalSessionRef::pending_fork("antigravity", src)).ok()
        })
    } else {
        None
    };
    tx.execute(
        "INSERT INTO agents (
             id, session_id, name, kind, status, activity, parent_id, prompt,
             model, effort, started_at, finished_at, tokens_in, tokens_out,
             summary, error, stopped_by, tools_json, external_session_json
         )
         SELECT
             id, ?1, name, kind, 'idle', NULL, parent_id, prompt,
             model, effort, started_at, NULL, 0, 0,
             NULL, NULL, NULL, tools_json, ?4
         FROM agents
         WHERE session_id = ?2 AND id = ?3;",
        params![
            new_id.as_str(),
            source.as_str(),
            main.as_str(),
            cloned_external_json,
        ],
    )?;

    copy_main_messages(&tx, source, new_id, &main, cutoff)?;
    let transcript = inspect_copied_messages(&tx, new_id, &main)?;

    let branched_from_seq = match upto_seq {
        None => None,
        Some(seq) if !exclusive => Some(seq),
        Some(_) => transcript.max_source_seq,
    };
    if let Some(seq) = branched_from_seq {
        let seq_i64 = i64::try_from(seq)
            .map_err(|_| StoreError::Invalid("branched_from_seq overflows i64".to_string()))?;
        tx.execute(
            "UPDATE sessions SET branched_from_seq = ?2 WHERE id = ?1;",
            params![new_id.as_str(), seq_i64],
        )?;
    }

    if let Some(last_seq) = transcript.max_source_seq
        && !transcript.dangling_tool_uses.is_empty()
    {
        let mut next_seq = last_seq;
        for call_id in transcript.dangling_tool_uses {
            next_seq = next_seq
                .checked_add(1)
                .ok_or_else(|| StoreError::Invalid("message seq overflows u64".to_string()))?;
            let synthetic = Message::tool_result(call_id, CANCELLED_TOOL_RESULT_TEXT, true);
            super::message::append_message_in_unit_of_work(
                &tx, new_id, &main, next_seq, &synthetic,
            )?;
        }
    }

    match upto_seq {
        None => {
            tx.execute(
                "INSERT INTO compaction (session_id, agent_id, summary, upto_seq, method, tokens_before, tokens_after)
                 SELECT ?1, agent_id, summary, upto_seq, method, tokens_before, tokens_after
                 FROM compaction
                 WHERE session_id = ?2 AND agent_id = ?3;",
                params![new_id.as_str(), source.as_str(), main.as_str()],
            )?;
            tx.execute(
                "INSERT INTO plans (session_id, version, json)
                 SELECT ?1, version, json
                 FROM plans
                 WHERE session_id = ?2;",
                params![new_id.as_str(), source.as_str()],
            )?;
        }
        Some(_) => {
            if let Some(max_seq) = transcript.max_source_seq {
                let max_seq_i64 = i64::try_from(max_seq).map_err(|_| {
                    StoreError::Invalid("max message seq overflows i64".to_string())
                })?;
                tx.execute(
                    "INSERT INTO compaction (session_id, agent_id, summary, upto_seq, method, tokens_before, tokens_after)
                     SELECT ?1, agent_id, summary, upto_seq, method, tokens_before, tokens_after
                     FROM compaction
                     WHERE session_id = ?2 AND agent_id = ?3 AND upto_seq <= ?4;",
                    params![new_id.as_str(), source.as_str(), main.as_str(), max_seq_i64],
                )?;
            }
        }
    }

    if !transcript.call_ids.is_empty() {
        let call_ids_json = serde_json::to_string(&transcript.call_ids)?;
        tx.execute(
            "INSERT INTO tool_inspections (
                 session_id, agent_id, call_id, name, arguments_json, arguments_truncated,
                 result, is_error, result_truncated, images_json, patches_json,
                 truncated, created_at, output_task
             )
             SELECT
                 ?1, agent_id, call_id, name, arguments_json, arguments_truncated,
                 result, is_error, result_truncated, images_json, patches_json,
                 truncated, created_at, NULL
             FROM tool_inspections
             WHERE session_id = ?2 AND agent_id = ?3
               AND call_id IN (SELECT value FROM json_each(?4));",
            params![
                new_id.as_str(),
                source.as_str(),
                main.as_str(),
                call_ids_json,
            ],
        )?;
    }

    let created = super::session::get_session(&tx, new_id)?
        .ok_or_else(|| StoreError::NotFound(format!("cloned session {}", new_id.as_str())))?;
    tx.commit()?;
    Ok(created)
}
