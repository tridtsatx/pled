//! Seed rendering, wire-tool prompt notes, steer draining, and external-id
//! persistence helpers for [`super::external`].

use std::collections::BTreeSet;
use std::sync::Arc;

use pled_harness_store::ExternalSessionRef;
use pled_harness_transport::{ImageInput, TransportSession, UserInput};
use pled_harness_types::{
    ContentBlock, Message, Role, ToolDefinition, TurnId, estimate_tokens, truncate_head_tail,
};

use crate::CoreError;
use crate::admission_stop::AdmissionStop;
use crate::agent::Agent;
use crate::inject::Injection;
use crate::session::Session;
use crate::transport_mcp::load_image_b64;

/// Maximum mid-turn steering injections sent per active CLI turn before
/// falling back to post-turn [`drain_external_steer`].
pub(crate) const MAX_STEERS_PER_TURN: usize = 32;

pub(crate) enum MidTurnSteerOutcome {
    Delivered,
    NothingToSend,
    FallbackToPostTurn,
}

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

/// Whether native built-in web search is enabled in config for `transport_id`.
pub(crate) fn native_web_search_configured(
    cfg: &pled_harness_types::TransportsConfig,
    transport_id: &str,
) -> bool {
    match transport_id {
        pled_harness_transport::CLAUDE_ID => cfg.claude.native_web_search,
        pled_harness_transport::ANTIGRAVITY_ID => cfg.antigravity.native_web_search,
        _ => false,
    }
}

/// Deterministic fingerprint of `(system_static, sorted tool names, native_web_search)`.
/// Any change invalidates a reused external CLI session (must close + reseed).
pub(crate) fn stable_prompt_and_tools_hash(
    system_static: &str,
    tools_def: &[ToolDefinition],
    native_web_search: bool,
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
    hash = fnv1a_update(hash, &[u8::from(native_web_search)]);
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
/// exposes Pled Harness tools under prefixed MCP names (`mcp__p__*` or `mcp_p_*`),
/// plus the unprefixed native web search tool when enabled.
pub(crate) fn append_wire_tool_note(
    dynamic: &mut String,
    provider: &dyn pled_harness_provider::Provider,
    native_web_search_tool: Option<&str>,
) {
    let sample = provider.wire_tool_name("read");
    if sample == "read" {
        if let Some(native_name) = native_web_search_tool {
            dynamic.push_str(&format!(
                "\n\n## Native Web Search\n\
                 For web searches, use the native `{native_name}` tool.\n"
            ));
        }
        return;
    }
    let prefix = sample.strip_suffix("read").unwrap_or("");
    dynamic.push_str(&format!(
        "\n\n## MCP Tool Names\n\
         All pled tools listed above are exposed via the pled MCP server with the `{prefix}` \
         prefix (for example, `{sample}` for `read`). Always invoke tools using those exact wire names.\n"
    ));
    if let Some(native_name) = native_web_search_tool {
        dynamic.push_str(&format!(
            "For web searches, use the native `{native_name}` tool (without the `{prefix}` prefix).\n"
        ));
    }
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
        pending_fork: None,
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

struct PartitionedInjections {
    cancelled: Vec<String>,
    steer_admissions: Vec<String>,
    has_unadmitted_steer: bool,
    renderable: Vec<Injection>,
    rollback: Vec<Injection>,
}

fn partition_injections(
    items: Vec<Injection>,
    agent: &Agent,
    current_admission: Option<&str>,
    consumed_admissions: &[String],
) -> PartitionedInjections {
    let mut out = PartitionedInjections {
        cancelled: Vec::new(),
        steer_admissions: Vec::new(),
        has_unadmitted_steer: false,
        renderable: Vec::new(),
        rollback: Vec::new(),
    };
    for item in items {
        match &item {
            Injection::UserSteer { admission } => match admission.as_deref() {
                None => {
                    out.has_unadmitted_steer = true;
                    out.rollback.push(item);
                }
                Some(id) => {
                    if current_admission == Some(id)
                        || consumed_admissions.iter().any(|seen| seen == id)
                    {
                        continue;
                    }
                    if agent.admission_is_cancelled(id) {
                        out.cancelled.push(id.to_string());
                    } else {
                        out.steer_admissions.push(id.to_string());
                        out.rollback.push(item);
                    }
                }
            },
            _ => {
                out.renderable.push(item.clone());
                out.rollback.push(item);
            }
        }
    }
    out
}

async fn load_admission_row(
    session: &Session,
    agent: &Agent,
    steer_id: &str,
) -> Result<Option<(u64, Arc<Message>)>, CoreError> {
    let Some(record) = session
        .store
        .get_message_admission(&session.id, steer_id)
        .await?
    else {
        return Ok(None);
    };
    let Some(seq) = record.message_seq else {
        return Ok(None);
    };
    {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        if let Ok(idx) = hist.message_seqs.binary_search(&seq)
            && let Some(msg) = hist.messages.get(idx)
        {
            return Ok(Some((seq, Arc::clone(msg))));
        }
    }
    let page = session
        .store
        .load_messages_after(&session.id, &agent.id(), seq.checked_sub(1), 1)
        .await?;
    Ok(page
        .rows
        .into_iter()
        .find(|r| r.seq == seq)
        .map(|r| (r.seq, Arc::new(r.message))))
}

fn restore_history_row_if_missing(agent: &Agent, seq: u64, msg: Arc<Message>) {
    let mut hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
    if hist.message_seqs.binary_search(&seq).is_err() {
        hist.restore_row(seq, msg);
    }
}

/// Attempt to deliver queued injections into an active external turn via
/// `TransportSession::steer`. Mutates admissions, history, and `sent_users` only
/// after `steer()` returns `Ok(())`; on any error restores `rollback` verbatim.
pub(crate) async fn try_deliver_mid_turn_steer(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    ext_session: &dyn TransportSession,
    transport_id: &str,
    current_admission: Option<&str>,
    turn_id: &TurnId,
    consumed_admissions: &mut Vec<String>,
) -> MidTurnSteerOutcome {
    let drained = agent.injections.drain();
    if drained.is_empty() {
        return MidTurnSteerOutcome::NothingToSend;
    }
    let part = partition_injections(drained, agent, current_admission, consumed_admissions);
    if !part.cancelled.is_empty() {
        session
            .mark_admissions_terminal(part.cancelled, AdmissionStop::Interrupted)
            .await;
    }
    if part.rollback.is_empty() {
        return MidTurnSteerOutcome::NothingToSend;
    }

    let mut seen_seqs = BTreeSet::new();
    let mut user_rows: Vec<(u64, Arc<Message>)> = Vec::new();
    for steer_id in &part.steer_admissions {
        match load_admission_row(session, agent, steer_id).await {
            Ok(Some((seq, msg))) if seen_seqs.insert(seq) => user_rows.push((seq, msg)),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                agent.injections.restore(part.rollback);
                return MidTurnSteerOutcome::FallbackToPostTurn;
            }
        }
    }
    if part.has_unadmitted_steer {
        let ext = agent.external.lock().await;
        let rows = agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .rows();
        for (seq, msg) in rows {
            let unsent = ext.as_ref().is_none_or(|st| !st.sent_users.contains(seq));
            if msg.role == Role::User && unsent && seen_seqs.insert(seq) {
                user_rows.push((seq, msg));
            }
        }
        drop(ext);
        if user_rows.is_empty() && part.renderable.is_empty() {
            agent.injections.restore(part.rollback);
            return MidTurnSteerOutcome::FallbackToPostTurn;
        }
    }

    let injection_msg = (!part.renderable.is_empty())
        .then(|| crate::inject::render_for(&session.config.context, &part.renderable));
    let mut combined_rows = user_rows.clone();
    if let Some(msg) = &injection_msg {
        combined_rows.push((0, Arc::new(msg.clone())));
    }
    let input = messages_to_user_input(&combined_rows);
    if input.text.is_empty() && input.images.is_empty() {
        if !part.steer_admissions.is_empty() || part.has_unadmitted_steer {
            agent.injections.restore(part.rollback);
            return MidTurnSteerOutcome::FallbackToPostTurn;
        }
        return MidTurnSteerOutcome::NothingToSend;
    }

    if let Err(err) = ext_session.steer(input).await {
        log::warn!(
            "mid-turn steer failed on {transport_id}: {err}; restoring {} injection(s) for post-turn delivery",
            part.rollback.len()
        );
        agent.injections.restore(part.rollback);
        return MidTurnSteerOutcome::FallbackToPostTurn;
    }

    for steer_id in part.steer_admissions {
        if let Err(err) = session
            .store
            .mark_message_admission_running(&session.id, &steer_id, turn_id.as_str())
            .await
        {
            log::warn!("failed to mark steered admission {steer_id} running: {err}");
        }
        consumed_admissions.push(steer_id);
    }
    agent.commit_pending_user_messages();
    for (seq, msg) in user_rows {
        restore_history_row_if_missing(agent, seq, msg);
    }
    if let Some(msg) = injection_msg {
        match super::persist_history_message(session, agent, msg).await {
            Ok(inj_seq) => {
                seen_seqs.insert(inj_seq);
                crate::rpc::mark_delivered(session, &part.renderable);
            }
            Err(err) => {
                crate::rpc::resolve_undeliverable(session, &part.renderable);
                log::warn!("failed to persist steered injection message: {err}");
            }
        }
    }
    if let Some(ext) = agent.external.lock().await.as_mut() {
        for seq in seen_seqs {
            ext.sent_users.mark(seq);
        }
    }
    MidTurnSteerOutcome::Delivered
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
    let drained = agent.injections.drain();
    if drained.is_empty() {
        return Ok(false);
    }
    let part = partition_injections(drained, agent, current_admission, consumed_admissions);
    if !part.cancelled.is_empty() {
        session
            .mark_admissions_terminal(part.cancelled, AdmissionStop::Interrupted)
            .await;
    }

    let mut has_follow_up = part.has_unadmitted_steer;
    for steer_id in part.steer_admissions {
        let _ = session
            .store
            .mark_message_admission_running(&session.id, &steer_id, turn_id.as_str())
            .await?;
        agent.commit_pending_user_messages();
        // If `hide_other_admission_messages` hid this row earlier, restore it from the store.
        if let Some((seq, msg)) = load_admission_row(session, agent, &steer_id).await? {
            restore_history_row_if_missing(agent, seq, msg);
        }
        consumed_admissions.push(steer_id);
        has_follow_up = true;
    }
    if !part.renderable.is_empty() {
        let injection_msg = crate::inject::render_for(&session.config.context, &part.renderable);
        if let Err(error) = super::persist_history_message(session, agent, injection_msg).await {
            crate::rpc::resolve_undeliverable(session, &part.renderable);
            return Err(error);
        }
        crate::rpc::mark_delivered(session, &part.renderable);
        has_follow_up = true;
    }
    Ok(has_follow_up)
}

pub(crate) async fn mark_consumed_admissions(
    session: &Session,
    consumed_admissions: &[String],
    terminal_stop: AdmissionStop,
) {
    if !consumed_admissions.is_empty() {
        session
            .mark_admissions_terminal(consumed_admissions.iter().cloned(), terminal_stop)
            .await;
    }
}
