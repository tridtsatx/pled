//! Seed rendering, wire-tool prompt notes, steer draining, and external-id
//! persistence helpers for [`super::external`].

use std::sync::Arc;
use std::time::Instant;

use pled_harness_store::ExternalSessionRef;
use pled_harness_transport::{ImageInput, UserInput};
use pled_harness_types::{
    ContentBlock, Message, Role, ToolDefinition, TurnId, estimate_tokens, truncate_head_tail,
};

use crate::CoreError;
use crate::agent::Agent;
use crate::notice_lock::DueOrigin;
use crate::session::Session;
use crate::transport_mcp::load_image_b64;

/// Bounds on the token budget used to seed a fresh external CLI session from
/// Pled Harness's own history (after compaction or model/provider switch).
const SEED_MIN_TOKENS: u32 = 4_000;
const SEED_MAX_TOKENS: u32 = 32_000;
const SEED_WINDOW_FRACTION: f32 = 0.40;

/// Cap on the `<context-update>` block prepended when only the dynamic prompt
/// changes on a reused external session (spec §6.4).
pub(crate) const CONTEXT_UPDATE_CAP: usize = 4_096;

/// Cap on dynamic prompt section fingerprints tracked in `ExternalState`.
const MAX_DYNAMIC_SECTIONS: usize = 32;

fn fnv1a_update(mut state: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x1000_0000_01b3);
    }
    state
}

fn fnv1a_hash(bytes: &[u8]) -> u64 {
    fnv1a_update(0xcbf2_9ce4_8422_2325, bytes)
}

/// Deterministic fingerprint of `(system_static, sorted tool names)`.
/// Any change invalidates a reused external CLI session (must close + reseed).
pub(crate) fn stable_prompt_and_tools_hash(
    system_static: &str,
    tools_def: &[ToolDefinition],
) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fnv1a_update(hash, &(system_static.len() as u64).to_le_bytes());
    hash = fnv1a_update(hash, system_static.as_bytes());
    let mut names: Vec<&str> = tools_def.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    hash = fnv1a_update(hash, &(names.len() as u64).to_le_bytes());
    for name in names {
        hash = fnv1a_update(hash, &(name.len() as u64).to_le_bytes());
        hash = fnv1a_update(hash, name.as_bytes());
    }
    hash
}

/// Deterministic fingerprint of `system_dynamic`.
pub(crate) fn dynamic_prompt_hash(system_dynamic: &str) -> u64 {
    fnv1a_hash(system_dynamic.as_bytes())
}

fn split_dynamic_sections(text: &str) -> Vec<(&str, &str)> {
    let mut starts: Vec<(usize, &str)> = Vec::new();
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.starts_with("## ") {
            starts.push((offset, trimmed));
        }
        offset += line.len();
    }

    if starts.is_empty() {
        let trimmed = text.trim();
        return if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![("", trimmed)]
        };
    }

    let mut sections = Vec::with_capacity(starts.len() + 1);
    if starts[0].0 > 0 {
        let preamble = text[..starts[0].0].trim();
        if !preamble.is_empty() {
            sections.push(("", preamble));
        }
    }
    for (idx, (start, heading)) in starts.iter().enumerate() {
        let end = starts.get(idx + 1).map_or(text.len(), |(next, _)| *next);
        let body = text[*start..end].trim();
        if !body.is_empty() {
            sections.push((*heading, body));
        }
    }
    sections
}

/// Bounded `(heading, hash)` fingerprints for `system_dynamic` sections.
pub(crate) fn dynamic_section_hashes(system_dynamic: &str) -> Vec<(String, u64)> {
    split_dynamic_sections(system_dynamic)
        .into_iter()
        .take(MAX_DYNAMIC_SECTIONS)
        .map(|(heading, body)| (heading.to_string(), fnv1a_hash(body.as_bytes())))
        .collect()
}

/// Render a bounded `<context-update>` block containing only the dynamic prompt
/// sections that changed, were added, or were removed since `prev_sections`.
pub(crate) fn build_dynamic_context_update(
    prev_sections: &[(String, u64)],
    new_dynamic: &str,
) -> Option<String> {
    let new_sections = split_dynamic_sections(new_dynamic);
    let mut changed: Vec<String> = Vec::new();

    for (heading, body) in &new_sections {
        let new_hash = fnv1a_hash(body.as_bytes());
        let unchanged = prev_sections
            .iter()
            .any(|(prev_heading, prev_hash)| prev_heading == heading && *prev_hash == new_hash);
        if !unchanged {
            changed.push((*body).to_string());
        }
    }
    for (prev_heading, _) in prev_sections {
        if !prev_heading.is_empty()
            && !new_sections
                .iter()
                .any(|(heading, _)| heading == prev_heading)
        {
            changed.push(format!("{prev_heading}\n(removed)"));
        }
    }

    if changed.is_empty() {
        let trimmed = new_dynamic.trim();
        if trimmed.is_empty() {
            return None;
        }
        changed.push(trimmed.to_string());
    }

    let joined = changed.join("\n\n");
    let bounded = truncate_head_tail(&joined, CONTEXT_UPDATE_CAP);
    Some(format!("<context-update>\n{bounded}\n</context-update>"))
}

pub(crate) fn prepend_context_update(input: &mut UserInput, update: &str) {
    if input.text.is_empty() {
        input.text = update.to_string();
    } else {
        input.text = format!("{update}\n\n{}", input.text);
    }
}

/// Compute the token budget for seeding a fresh external session given the
/// active model's context window.
pub(crate) fn seed_token_cap(context_window: u32) -> u32 {
    let scaled = (context_window as f32 * SEED_WINDOW_FRACTION) as u32;
    scaled.clamp(SEED_MIN_TOKENS, SEED_MAX_TOKENS)
}

/// Append a concise note explaining the wire prefix when a loop transport
/// exposes Pled Harness tools under prefixed MCP names (`mcp__p__*` or `mcp_p_*`).
pub(crate) fn append_wire_tool_note(
    dynamic: &mut String,
    provider: &dyn pled_harness_provider::Provider,
) {
    let sample = provider.wire_tool_name("read");
    if sample == "read" {
        return;
    }
    let prefix = sample.strip_suffix("read").unwrap_or("");
    dynamic.push_str(&format!(
        "\n\n## MCP Tool Names\n\
         All pled tools listed above are exposed via the pled MCP server with the `{prefix}` \
         prefix (for example, `{sample}` for `read`). Always invoke tools using those exact wire names.\n"
    ));
}

pub(crate) type HistoryRow = (u64, Arc<Message>);

/// Split `rows` into `(prior, current)` where `current` is the trailing run of
/// `Role::User` messages to send via `TransportSession::send`, and `prior` is
/// everything before them (used to seed a fresh external session).
pub(crate) fn split_prior_and_current(rows: &[HistoryRow]) -> (&[HistoryRow], &[HistoryRow]) {
    let last_non_user = rows.iter().rposition(|(_, msg)| msg.role != Role::User);
    match last_non_user {
        Some(idx) => (&rows[..=idx], &rows[idx + 1..]),
        None => (&[], rows),
    }
}

/// Build a bounded seed prompt from an existing compaction summary and the
/// newest tail of `prior_rows` that fits within `token_cap`. No model calls.
pub(crate) fn build_history_seed(
    summary: Option<&str>,
    prior_rows: &[(u64, Arc<Message>)],
    token_cap: u32,
) -> Option<String> {
    let mut sections: Vec<String> = Vec::new();
    let mut used_tokens: u32 = 0;

    if let Some(summary) = summary.map(str::trim).filter(|s| !s.is_empty()) {
        let block = format!("[Previous conversation summary]\n{summary}");
        used_tokens = used_tokens.saturating_add(estimate_tokens(&block));
        sections.push(block);
    }

    let remaining = token_cap.saturating_sub(used_tokens);
    if remaining > 0 && !prior_rows.is_empty() {
        let mut tail_chunks: Vec<String> = Vec::new();
        let mut tail_tokens: u32 = 0;
        for (_, msg) in prior_rows.iter().rev() {
            let rendered = crate::compaction::render_transcript(std::slice::from_ref(msg));
            if rendered.trim().is_empty() {
                continue;
            }
            let cost = estimate_tokens(&rendered);
            if tail_tokens.saturating_add(cost) > remaining && !tail_chunks.is_empty() {
                break;
            }
            tail_tokens = tail_tokens.saturating_add(cost);
            tail_chunks.push(rendered);
            if tail_tokens >= remaining {
                break;
            }
        }
        if !tail_chunks.is_empty() {
            tail_chunks.reverse();
            let mut block = String::from("[Recent conversation history]\n");
            for chunk in tail_chunks {
                block.push_str(&chunk);
            }
            sections.push(block);
        }
    }

    if sections.is_empty() {
        None
    } else {
        Some(sections.join("\n\n"))
    }
}

/// Pack one or more user/injected [`Message`] rows into a single [`UserInput`]
/// carrying combined text and base64-encoded image attachments.
pub(crate) fn messages_to_user_input(rows: &[(u64, Arc<Message>)]) -> UserInput {
    let mut texts: Vec<String> = Vec::new();
    let mut images: Vec<ImageInput> = Vec::new();

    for (_, msg) in rows {
        for block in &msg.content {
            match block {
                ContentBlock::Text { text } => {
                    if !text.is_empty() {
                        texts.push(text.clone());
                    }
                }
                ContentBlock::Image { source } => match load_image_b64(source) {
                    Some((media_type, data_base64)) => {
                        images.push(ImageInput {
                            media_type,
                            data_base64,
                        });
                    }
                    None => {
                        texts.push(pled_harness_provider::image::image_fallback_text(source));
                    }
                },
                ContentBlock::Reasoning { .. }
                | ContentBlock::ToolUse { .. }
                | ContentBlock::ToolResult { .. } => {}
            }
        }
    }

    UserInput {
        text: texts.join("\n\n"),
        images,
    }
}

/// Persist `{transport, external_id}` in memory and SQLite only when it changed.
pub(crate) async fn persist_external_id_if_changed(
    session: &Session,
    agent: &Agent,
    transport_id: &str,
    external_id: String,
) {
    if external_id.trim().is_empty() {
        return;
    }
    let next = ExternalSessionRef {
        transport: transport_id.to_string(),
        external_id,
    };
    if agent.persisted_external_session().as_ref() == Some(&next) {
        return;
    }
    agent.set_persisted_external_session(Some(next.clone()));
    if let Err(err) = session
        .store
        .set_agent_external_session(&session.id, &agent.id(), Some(&next))
        .await
    {
        log::warn!(
            "failed to persist external session id: session={} agent={}: {err}",
            session.id,
            agent.id()
        );
    }
}

/// Drain any steer or notice injections queued while an external turn ran so
/// they can be sent as a follow-up user message within the same Pled Harness turn.
pub(crate) async fn drain_external_steer(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    current_admission: Option<&str>,
    turn_id: &TurnId,
    consumed_admissions: &mut Vec<String>,
) -> Result<bool, CoreError> {
    let Some(taken) = agent.take_due(Instant::now()) else {
        return Ok(false);
    };
    if taken
        .items
        .iter()
        .any(|item| item.origin == DueOrigin::Held)
    {
        session.emit_notice_lock(agent, agent.notice_lock.held());
    }

    let mut cancelled_admissions = Vec::new();
    let mut steer_admissions = Vec::new();
    let mut has_unadmitted_steer = false;
    let mut renderable = Vec::new();

    for item in taken.items {
        match item.injection {
            crate::inject::Injection::UserSteer {
                admission: Some(id),
            } => {
                if current_admission == Some(id.as_str())
                    || consumed_admissions.iter().any(|seen| seen == &id)
                {
                    continue;
                }
                if agent.admission_is_cancelled(&id) {
                    cancelled_admissions.push(id);
                } else {
                    steer_admissions.push(id);
                }
            }
            crate::inject::Injection::UserSteer { admission: None } => {
                has_unadmitted_steer = true;
            }
            other => renderable.push(other),
        }
    }

    if !cancelled_admissions.is_empty() {
        session
            .mark_admissions_terminal(cancelled_admissions, "interrupted")
            .await;
    }

    let mut has_follow_up = has_unadmitted_steer;

    for steer_id in steer_admissions {
        let _ = session
            .store
            .mark_message_admission_running(&session.id, &steer_id, turn_id.as_str())
            .await?;
        agent.commit_pending_user_messages();
        // If `hide_other_admission_messages` hid this row earlier, restore it from the store.
        if let Some(record) = session
            .store
            .get_message_admission(&session.id, &steer_id)
            .await?
            && let Some(seq) = record.message_seq
        {
            let already_present = agent
                .history
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .message_seqs
                .binary_search(&seq)
                .is_ok();
            if !already_present {
                let page = session
                    .store
                    .load_messages_after(&session.id, &agent.id(), seq.checked_sub(1), 1)
                    .await?;
                if let Some(row) = page.rows.into_iter().find(|r| r.seq == seq) {
                    agent
                        .history
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .restore_row(row.seq, Arc::new(row.message));
                }
            }
        }
        consumed_admissions.push(steer_id);
        has_follow_up = true;
    }

    if !renderable.is_empty() {
        let injection_msg = crate::inject::render_for(&session.config.context, &renderable);
        if let Err(error) = super::persist_history_message(session, agent, injection_msg).await {
            crate::rpc::resolve_undeliverable(session, &renderable);
            return Err(error);
        }
        crate::rpc::mark_delivered(session, &renderable);
        has_follow_up = true;
    }

    Ok(has_follow_up)
}

pub(crate) async fn mark_consumed_admissions(
    session: &Session,
    consumed_admissions: &[String],
    terminal_stop: &str,
) {
    if !consumed_admissions.is_empty() {
        session
            .mark_admissions_terminal(consumed_admissions.iter().cloned(), terminal_stop)
            .await;
    }
}
