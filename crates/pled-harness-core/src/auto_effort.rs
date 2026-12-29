//! Cache-safe automatic reasoning effort engine:
//! - stamps `MessageMeta::effort_before` on unsent messages so the top-level
//!   effort field stays pinned to the cached prefix;
//! - runs the one-shot `decider` model before fresh user turns when
//!   `AutoEffortMode::Decider` is active;
//! - backs the `set_effort` built-in tool for `AutoEffortMode::SelfTool`.

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use pled_harness_provider::effort_updates::pinned_initial_effort;
use pled_harness_provider::{CompletionRequest, Provider};
use pled_harness_types::{
    AutoEffortMode, Effort, EffortUpdate, Message, ModelRoute, Role, StreamEvent, Usage,
};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::agent::Agent;
use crate::session::Session;
use crate::session_usage::{SideRequest, update_snapshot};

const DECIDER_TIMEOUT: Duration = Duration::from_secs(8);
const DECIDER_MAX_OUTPUT_TOKENS: u32 = 256;
const DECIDER_RECENT_CHARS: usize = 512;
const DECIDER_USER_CHARS: usize = 2_048;

#[derive(Deserialize)]
struct DeciderReply {
    effort: String,
}

/// Prepare the effective top-level reasoning effort for the next model request
/// and stamp `meta.effort_before` on an unsent message if effort changed on a
/// cache-safe model. Returns `(effective_top_level, committed_effort)`; callers
/// must call `agent.set_last_sent_effort(committed_effort)` only once
/// `history.for_request()` commits the unsent message.
pub(crate) async fn prepare_step_effort(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &CancellationToken,
    provider: &Arc<dyn Provider>,
    route: &ModelRoute,
    is_fresh_user_turn: bool,
) -> (Effort, Effort) {
    let wire_kind = provider.effort_update_wire(&route.model);
    let Some(wire_kind) = wire_kind else {
        let effort = agent.info().effort;
        return (effort, effort);
    };

    if is_fresh_user_turn
        && agent.id().is_main()
        && session.meta().auto_effort == AutoEffortMode::Decider
        && let Some(chosen) = decide_effort(session, agent, cancel, provider, route).await
        && chosen != agent.info().effort
    {
        log::info!(
            "auto effort (decider): session={} {} -> {}",
            session.id,
            agent.info().effort,
            chosen
        );
        session.set_effort(chosen).await;
    }

    let desired = agent.info().effort;
    let mut persist: Option<(u64, Arc<Message>)> = None;
    let (effective_top_level, next_last_sent) = {
        let mut hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        let prev_sent = agent.last_sent_effort().or_else(|| {
            hist.messages
                .iter()
                .rev()
                .find_map(|msg| msg.meta.effort_before.map(|upd| upd.to))
        });

        let target_idx = if prev_sent.is_some() {
            if is_fresh_user_turn {
                hist.messages
                    .iter()
                    .enumerate()
                    .skip(hist.wire_len)
                    .find(|(idx, msg)| *idx > 0 && msg.role == Role::User)
                    .map(|(idx, _)| idx)
            } else if !wire_kind.applies_next_user_turn() {
                (hist.wire_len > 0 && hist.wire_len < hist.messages.len()).then_some(hist.wire_len)
            } else {
                None
            }
        } else {
            None
        };

        let mut stamped_applied = false;
        if let Some(prev) = prev_sent
            && let Some(idx) = target_idx
        {
            let desired_update = (desired != prev).then_some(EffortUpdate {
                from: prev,
                to: desired,
            });
            persist = hist.stamp_effort_before(idx, desired_update);
            stamped_applied = true;
        }

        let top_level = if let Some(prev) = prev_sent {
            let fallback = if stamped_applied { desired } else { prev };
            pinned_initial_effort(&hist.messages, fallback)
        } else {
            desired
        };
        let recorded = match prev_sent {
            Some(prev) if !stamped_applied => prev,
            Some(_) | None => desired,
        };
        (top_level, recorded)
    };

    if let Some((seq, msg)) = persist
        && let Err(err) = session
            .store
            .update_message_json(&session.id, &agent.id(), seq, msg)
            .await
    {
        log::warn!("failed to persist effort_before on seq={seq}: {err}");
    }

    (effective_top_level, next_last_sent)
}

/// Ask the configured decider model (or role tier / active model fallback) which
/// reasoning effort fits the incoming user turn. Returns `None` on timeout,
/// cancellation, error, or unparseable output so turns never fail on the decider.
pub(crate) async fn decide_effort(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &CancellationToken,
    active_provider: &Arc<dyn Provider>,
    active_route: &ModelRoute,
) -> Option<Effort> {
    let supported = {
        let levels = session.supported_efforts(active_route).await;
        if levels.is_empty() {
            Effort::ALL.to_vec()
        } else {
            levels
        }
    };
    let (latest_user, recent_context) = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        let user_idx = hist.messages.iter().rposition(|m| m.role == Role::User)?;
        let latest = truncate_chars(&hist.messages[user_idx].text(), DECIDER_USER_CHARS);
        let mut recent = Vec::new();
        for msg in hist.messages[..user_idx].iter().rev().take(2).rev() {
            let role = match msg.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::Tool => "tool",
                Role::System => "system",
            };
            let snippet = truncate_chars(&msg.text(), DECIDER_RECENT_CHARS);
            if !snippet.is_empty() {
                recent.push(format!("{role}: {snippet}"));
            }
        }
        (latest, recent.join("\n"))
    };
    if latest_user.trim().is_empty() {
        return None;
    }

    let decider_route = match session
        .config
        .session
        .effort_decider_model
        .as_deref()
        .map(str::trim)
    {
        Some(configured) if !configured.is_empty() => session
            .providers
            .parse_route(configured)
            .unwrap_or_else(|| active_route.clone()),
        Some(_) | None => session
            .role_route(
                session.config.roles.effort_decider,
                active_route,
                None,
                &|_| true,
            )
            .unwrap_or_else(|| active_route.clone()),
    };

    let decider_provider = if decider_route == *active_route {
        Arc::clone(active_provider)
    } else {
        match session.resolve_model(&decider_route).await {
            Ok(p) => p,
            Err(err) => {
                log::warn!("auto effort decider resolve failed for {decider_route}: {err}");
                return None;
            }
        }
    };

    let levels_list = supported
        .iter()
        .map(|e| e.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let system_static = format!(
        "Pick the reasoning effort level for the next coding-agent turn. \
         Allowed levels: {levels_list}.\n\
         Guidelines: low for greetings, simple edits, renaming, or quick lookups; \
         medium for standard implementation and straightforward debugging; \
         high for complex multi-file changes, subtle bugs, or architecture; \
         xhigh/max only for exceptionally hard proofs, races, or deep system design.\n\
         Respond with ONLY JSON: {{\"effort\":\"<level>\"}}."
    );
    let user_prompt = if recent_context.is_empty() {
        format!("User message:\n{latest_user}")
    } else {
        format!("Recent context:\n{recent_context}\n\nUser message:\n{latest_user}")
    };

    let req = CompletionRequest {
        cache_breakpoints: Vec::new(),
        history_cut_at: None,
        model: decider_route.model.clone(),
        system_static,
        system_dynamic: String::new(),
        messages: vec![Arc::new(Message::user(user_prompt))],
        tools: Vec::new(),
        effort: Some(Effort::Low),
        max_output_tokens: Some(DECIDER_MAX_OUTPUT_TOKENS),
        cache_key: None,
        wait_observer: Default::default(),
    };

    let started = std::time::Instant::now();
    let deadline = tokio::time::Instant::now() + DECIDER_TIMEOUT;
    let mut stream = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        res = tokio::time::timeout_at(deadline, decider_provider.complete(req)) => {
            match res {
                Ok(Ok(stream)) => stream,
                Ok(Err(err)) => {
                    log::warn!("auto effort decider request failed: {err}");
                    return None;
                }
                Err(_) => {
                    log::warn!("auto effort decider timed out after {}s", DECIDER_TIMEOUT.as_secs());
                    return None;
                }
            }
        }
    };

    let mut raw = String::new();
    let mut usage = Usage::default();
    let read_result = tokio::time::timeout_at(deadline, async {
        while let Some(ev) = stream.next().await {
            match ev {
                Ok(StreamEvent::TextDelta { text }) => raw.push_str(&text),
                Ok(StreamEvent::Usage(snapshot)) => update_snapshot(&mut usage, snapshot),
                Ok(
                    StreamEvent::MessageStart { .. }
                    | StreamEvent::ReasoningDelta { .. }
                    | StreamEvent::ReasoningSignature { .. }
                    | StreamEvent::ToolCallStart { .. }
                    | StreamEvent::ToolCallArgsDelta { .. }
                    | StreamEvent::MessageEnd { .. },
                ) => {}
                Err(err) => {
                    log::warn!("auto effort decider stream failed: {err}");
                    break;
                }
            }
        }
    });
    tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        _ = read_result => {}
    }

    if !usage.is_empty() {
        session
            .record_side_request(
                agent,
                &decider_route,
                usage,
                SideRequest::EffortDecider,
                crate::measurements::Observation::reported(started.elapsed()),
            )
            .await;
    }

    parse_decider_effort(&raw).and_then(|effort| effort.clamp_to(&supported))
}

/// Parse `{"effort":"high"}` (optionally fenced) or a bare effort word.
pub(crate) fn parse_decider_effort(raw: &str) -> Option<Effort> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<DeciderReply>(trimmed) {
        return Effort::parse(&parsed.effort);
    }
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}'))
        && end > start
        && let Ok(parsed) = serde_json::from_str::<DeciderReply>(&trimmed[start..=end])
    {
        return Effort::parse(&parsed.effort);
    }
    let first_word = trimmed
        .split(|ch: char| !ch.is_ascii_alphabetic() && ch != '-')
        .find(|word| !word.is_empty())?;
    Effort::parse(first_word)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((idx, _)) => text[..idx].to_owned(),
        None => text.to_owned(),
    }
}

#[cfg(test)]
#[path = "auto_effort_tests.rs"]
mod auto_effort_tests;
