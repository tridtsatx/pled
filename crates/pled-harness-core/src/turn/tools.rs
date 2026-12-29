//! Tool execution for the turn loop: concurrent/sequential grouping, permissions, cancellation.

use std::sync::Arc;

use pled_harness_types::{
    CallId, ContentBlock, Event, Message, Role, ToolStatus, TranscriptItem, TranscriptKind,
};
use tokio_util::sync::CancellationToken;

use crate::agent::Agent;
use crate::session::Session;
use crate::turn::stream::PendingToolCall;

mod budget;
mod call;

#[cfg(test)]
use budget::TurnBudget;
use budget::turn_budget;
pub(crate) use call::ToolOutcome;
pub(crate) use call::call_bounded;
#[cfg(test)]
use call::split_result_for_consumers;
use call::{Precheck, ToolCallInfo, precheck, run_single_tool};

async fn commit_tool_result(session: &Arc<Session>, agent: &Arc<Agent>, result: Message) {
    agent.commit_pending_user_messages();
    let (seq, message) = agent
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(result);
    let stored = session
        .append_agent_message(agent, seq, &message)
        .await
        .is_ok();
    let images = message.image_refs();
    if !images.is_empty() {
        let mut transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
        let item = TranscriptItem {
            seq: crate::transcript::store_item_seq(seq, 0),
            agent: agent.id(),
            ts_ms: message.meta.timestamp_ms,
            kind: TranscriptKind::Images { images },
        };
        if stored {
            transcript.upsert_message(item.clone(), seq);
        } else {
            transcript.upsert(item.clone());
        }
        drop(transcript);
        session.events.emit(Event::ItemAdded(item));
    }
}

async fn commit_tool_outcome(session: &Arc<Session>, agent: &Arc<Agent>, outcome: ToolOutcome) {
    commit_tool_result(session, agent, outcome.result).await;
}

/// Input keys that name what the tool acts on, in priority order — `path`
/// beats `content` for `write`, `pattern` beats `path` for `grep`.
pub(crate) const TITLE_KEYS: &[&str] = &[
    "command",
    "pattern",
    "query",
    "path",
    "file_path",
    "file",
    "url",
    "uri",
];

fn tool_title(name: &str, input: &serde_json::Value) -> String {
    crate::transcript::tool_title(name, input, TITLE_KEYS)
}

/// The preview the streamed cell already shows (raw args so far), kept across
/// the dispatch refresh so the row does not blink empty before the tool lands.
/// Empty when the cell is missing or belongs to a different seq.
fn streamed_args_preview(agent: &Agent, call_id: &CallId, seq: u64) -> String {
    agent
        .transcript
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .tool_item(call_id)
        .and_then(|item| match &item.kind {
            TranscriptKind::ToolCall { preview, .. } if item.seq == seq => Some(preview.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn prepare_tool_call(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    registry: &pled_harness_tools::ToolRegistry,
    mut call: PendingToolCall,
) -> ToolCallInfo {
    // A call through the lazy-tool dispatcher is the call it carries from here on: the
    // permission gate, hooks, the transcript and the tool all see the real tool. The
    // history keeps the call as the model made it; the result pairs with it by id.
    if call.parse_err.is_none() {
        let input = std::mem::take(&mut call.input);
        (call.name, call.input) = registry.unwrap_call(std::mem::take(&mut call.name), input);
    }
    let title = tool_title(&call.name, &call.input);
    let intent = pled_harness_tools::intent_of(&call.input);
    // Calls the stream announced at `ToolCallStart` already have a cell
    // (its preview shows the raw args): refresh it in place — real
    // title/intent now, the args preview stays until the tool output
    // replaces it. A call that arrived without a start event gets a fresh
    // cell. On a JSON parse error the existing cell is updated to
    // "Invalid JSON" by `run_single_tool` — no second cell appears.
    let (item_seq, preview, streamed) = match call.item_seq {
        Some(seq) => (seq, streamed_args_preview(agent, &call.call_id, seq), true),
        None => (
            agent
                .transcript
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .next_seq(),
            String::new(),
            false,
        ),
    };
    let item = TranscriptItem {
        seq: item_seq,
        agent: agent.id(),
        ts_ms: pled_harness_types::now_ms(),
        kind: TranscriptKind::ToolCall {
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            title: title.clone(),
            intent: intent.clone(),
            status: ToolStatus::Running,
            preview,
            diff: None,
            duration_ms: None,
            task: None,
        },
    };
    agent
        .transcript
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .upsert(item.clone());
    if streamed {
        session.events.emit(Event::ItemUpdated(item));
    } else {
        session.events.emit(Event::ItemAdded(item));
    }

    ToolCallInfo {
        call_id: call.call_id,
        name: call.name,
        input: call.input,
        parse_err: call.parse_err,
        item_seq,
        title,
        intent,
    }
}

/// Execute a single tool call through Pled Harness's full precheck, permission gate,
/// execution, transcript updates, and history commit path, returning the
/// committed [`ToolOutcome`] so an external MCP server can relay the model-visible
/// result back to the transport CLI.
pub(crate) async fn execute_one(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &CancellationToken,
    call: PendingToolCall,
) -> ToolOutcome {
    let registry_snapshot = session.offered_tools(agent);
    let budget = turn_budget(session, agent);
    let mut info = prepare_tool_call(session, agent, &registry_snapshot, call);
    let step_sig = info
        .parse_err
        .is_none()
        .then(|| budget::step_signature(&[(info.name.as_str(), &info.input)]));
    budget.begin_step(step_sig);
    let checks = precheck(session, agent, cancel, &budget, &mut info).await;
    let outcome = run_single_tool(
        session.clone(),
        agent.clone(),
        cancel.clone(),
        registry_snapshot,
        info,
        checks,
    )
    .await;
    commit_tool_result(session, agent, outcome.result.clone()).await;
    outcome
}

/// Why the turn guard ended the turn after a tool step.
pub(crate) enum TurnGuardStop {
    /// Repeated polling, sleeping, or filler commands while live work will wake the agent.
    SleepForWake,
    /// Repeated idle no-op or identical tool-call steps with no progress.
    StopSpin,
}

/// Whether the turn should end now: either to sleep until live work wakes `agent`,
/// or to stop a turn stuck spinning on no-op or identical calls.
pub(crate) fn turn_guard_stop(session: &Arc<Session>, agent: &Arc<Agent>) -> Option<TurnGuardStop> {
    let budget = turn_budget(session, agent);
    if budget.should_force_sleep() && session.has_wake_source_for(agent) {
        Some(TurnGuardStop::SleepForWake)
    } else if budget.should_stop_spin() {
        Some(TurnGuardStop::StopSpin)
    } else {
        None
    }
}

pub async fn execute_tool_calls(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &CancellationToken,
    tool_calls: Vec<PendingToolCall>,
) -> bool {
    let registry_snapshot = session.offered_tools(agent);
    let budget = turn_budget(session, agent);
    let mut prepared_calls = Vec::with_capacity(tool_calls.len());
    for call in tool_calls {
        prepared_calls.push(prepare_tool_call(session, agent, &registry_snapshot, call));
    }
    let step_sig = (!prepared_calls.is_empty()
        && prepared_calls.iter().all(|call| call.parse_err.is_none()))
    .then(|| {
        let pairs: Vec<(&str, &serde_json::Value)> = prepared_calls
            .iter()
            .map(|call| (call.name.as_str(), &call.input))
            .collect();
        budget::step_signature(&pairs)
    });
    budget.begin_step(step_sig);

    // Consecutive calls that may run side by side form a group; any other
    // call runs alone, in call order. Each call's pre-dispatch checks
    // (anti-poll guard, plugin and user hooks) run before it joins: a plugin hook may
    // rewrite the input, so whether it runs alongside its neighbours is
    // decided on the input it will actually run. A call that runs alone
    // first lets the reads queued before it finish, so its hooks still run
    // right before it.
    let cwd = session.meta().cwd;
    let runs_concurrently = |call: &ToolCallInfo| {
        registry_snapshot
            .get(&call.name)
            .is_some_and(|tool| tool.runs_concurrently(&call.input, &cwd))
    };
    let run = Run {
        session,
        agent,
        cancel,
        registry: &registry_snapshot,
    };
    let mut interrupted = false;
    let mut group: Vec<(ToolCallInfo, Precheck)> = Vec::new();
    for mut call in prepared_calls {
        if !runs_concurrently(&call) {
            interrupted |= run.group(std::mem::take(&mut group)).await;
        }
        let checks = precheck(session, agent, cancel, &budget, &mut call).await;
        if runs_concurrently(&call) {
            group.push((call, checks));
        } else {
            interrupted |= run.group(std::mem::take(&mut group)).await;
            interrupted |= run.one(call, checks).await;
        }
    }
    interrupted |= run.group(group).await;
    interrupted
}

/// What every call of one step is dispatched with.
struct Run<'a> {
    session: &'a Arc<Session>,
    agent: &'a Arc<Agent>,
    cancel: &'a CancellationToken,
    registry: &'a pled_harness_tools::ToolRegistry,
}

impl Run<'_> {
    /// Run one call and commit its result; whether it was interrupted.
    async fn one(&self, call: ToolCallInfo, checks: Precheck) -> bool {
        let outcome = run_single_tool(
            self.session.clone(),
            self.agent.clone(),
            self.cancel.clone(),
            self.registry.clone(),
            call,
            checks,
        )
        .await;
        let interrupted = outcome.interrupted;
        commit_tool_outcome(self.session, self.agent, outcome).await;
        interrupted
    }

    /// Run a group side by side and commit the results in call order, applying a fair
    /// aggregate step output budget across the group while preserving full outputs in
    /// `ToolInspection` (written inside `run_single_tool` before this returns).
    async fn group(&self, group: Vec<(ToolCallInfo, Precheck)>) -> bool {
        let futures = group.into_iter().map(|(call, checks)| {
            run_single_tool(
                self.session.clone(),
                self.agent.clone(),
                self.cancel.clone(),
                self.registry.clone(),
                call,
                checks,
            )
        });
        let mut outcomes: Vec<ToolOutcome> = futures::future::join_all(futures).await;
        if outcomes.len() > 1 {
            cap_group_outcomes(
                &mut outcomes,
                self.session.config.context.tool_output_cap_chars,
            );
        }
        let mut interrupted = false;
        for outcome in outcomes {
            interrupted |= outcome.interrupted;
            commit_tool_outcome(self.session, self.agent, outcome).await;
        }
        interrupted
    }
}

/// Max-min fair split of `budget` chars across results of `lens` chars: shortest first,
/// each takes its full length or an equal share of what remains, whichever is smaller.
fn fair_shares(lens: &[usize], budget: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lens.len()).collect();
    order.sort_by_key(|&index| lens[index]);
    let mut shares = vec![0; lens.len()];
    let mut left = budget;
    for (done, &index) in order.iter().enumerate() {
        let share = (left / (lens.len() - done)).min(lens[index]);
        shares[index] = share;
        left -= share;
    }
    shares
}

/// Aggregate char budget for a parallel tool group of `count` calls with per-call `cap`.
fn group_step_budget(count: usize, cap: usize) -> usize {
    cap.saturating_mul(2)
        .min(cap.saturating_add(count.saturating_sub(1).saturating_mul(cap / 4)))
}

/// Trim oversized `ToolResult` messages in a parallel step so the group's combined
/// model-facing char count stays within [`group_step_budget`], appending a footer
/// pointing at `ReadToolOutput` for the full output saved in `ToolInspection`.
pub(super) fn cap_group_outcomes(outcomes: &mut [ToolOutcome], cap_chars: usize) {
    if cap_chars == 0 || outcomes.len() <= 1 {
        return;
    }
    let budget = group_step_budget(outcomes.len(), cap_chars);
    let lens: Vec<usize> = outcomes
        .iter()
        .map(|o| {
            o.result
                .content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolResult { content, .. } => Some(content.chars().count()),
                    ContentBlock::Text { .. }
                    | ContentBlock::Reasoning { .. }
                    | ContentBlock::ToolUse { .. }
                    | ContentBlock::Image { .. } => None,
                })
                .sum()
        })
        .collect();
    if lens.iter().copied().sum::<usize>() <= budget {
        return;
    }
    let shares = fair_shares(&lens, budget);
    for (outcome, (&len, &share)) in outcomes.iter_mut().zip(lens.iter().zip(&shares)) {
        if len <= share {
            continue;
        }
        let mut trimmed = false;
        for block in &mut outcome.result.content {
            let ContentBlock::ToolResult {
                call_id, content, ..
            } = block
            else {
                continue;
            };
            let next = trim_for_group_share(content, call_id, share);
            if next != *content {
                *content = next;
                trimmed = true;
            }
        }
        if trimmed {
            outcome.result.meta.full_reads.clear();
        }
    }
}

fn trim_for_group_share(content: &str, call_id: &CallId, share: usize) -> String {
    // Keep a trailing economy handle/counter line (`\n[pled #c...]`) when it fits.
    let (body, tag) = match content.rfind("\n[pled #c") {
        Some(at) => (&content[..at], &content[at..]),
        None => (content, ""),
    };
    let body_chars = body.chars().count();
    let tag_chars = tag.chars().count();
    let max_footer = format!(
        "\n[... truncated for parallel step budget ({body_chars} chars omitted); call ReadToolOutput with call_id=\"{call_id}\" for full output ...]"
    );
    let max_footer_chars = max_footer.chars().count();
    if share >= max_footer_chars + tag_chars {
        let keep = share - max_footer_chars - tag_chars;
        let head_len = keep * 2 / 3;
        let tail_len = keep - head_len;
        let omitted = body_chars.saturating_sub(keep);
        let footer = format!(
            "\n[... truncated for parallel step budget ({omitted} chars omitted); call ReadToolOutput with call_id=\"{call_id}\" for full output ...]"
        );
        let head: String = body.chars().take(head_len).collect();
        let tail: String = if tail_len > 0 {
            body.chars()
                .skip(body_chars.saturating_sub(tail_len))
                .collect()
        } else {
            String::new()
        };
        format!("{head}{footer}{tail}{tag}")
    } else if share >= max_footer_chars {
        let keep = share - max_footer_chars;
        let omitted = content.chars().count().saturating_sub(keep);
        let footer = format!(
            "\n[... truncated for parallel step budget ({omitted} chars omitted); call ReadToolOutput with call_id=\"{call_id}\" for full output ...]"
        );
        let head: String = content.chars().take(keep).collect();
        format!("{head}{footer}")
    } else {
        content.chars().take(share).collect()
    }
}

/// Append+persist a synthetic error `tool_result` for every `tool_use` in the
/// trailing assistant message that never got one.
///
/// `run_single_tool` and the interrupted-chunk loop stub the calls they can
/// reach; what they cannot cover is the turn task dying mid-dispatch — a tool
/// panic unwinds `execute_tool_calls` before results land, and an abort drops
/// it outright — leaving persisted `tool_use`s unanswered so every later
/// request 400s (`tool_use ids found without tool_result`). Runs once per turn
/// end from the spawn supervisor; an intact tail makes it a no-op.
///
/// Only the tail is repaired: a `tool_use` stranded deeper in history (e.g.
/// behind a later user message, or loaded corrupted) is healed wire-side by
/// `History::for_model`'s pairing pass instead — history is append-only and
/// the store is too.
pub(crate) async fn stub_dangling_tool_calls(session: &Arc<Session>, agent: &Arc<Agent>) {
    let (last, answered) = {
        let hist = agent.history.lock().unwrap_or_else(|p| p.into_inner());
        let mut idx = hist.messages.len();
        let mut answered: Vec<CallId> = Vec::new();
        while idx > 0 && hist.messages[idx - 1].role == Role::Tool {
            for block in &hist.messages[idx - 1].content {
                if let ContentBlock::ToolResult { call_id, .. } = block {
                    answered.push(call_id.clone());
                }
            }
            idx -= 1;
        }
        let Some(last) = idx.checked_sub(1).map(|i| &hist.messages[i]) else {
            return;
        };
        if last.role != Role::Assistant {
            return;
        }
        (last.clone(), answered)
    };
    let missing: Vec<_> = last
        .tool_uses()
        .filter(|(id, _, _)| !answered.contains(id))
        .collect();
    if missing.is_empty() {
        return;
    }
    log::warn!(
        "turn ended with {} unanswered tool call(s), writing stubs: session={} agent={}",
        missing.len(),
        session.id,
        agent.id()
    );
    for (call_id, raw_name, input) in missing {
        let stub =
            Message::tool_result(call_id.clone(), crate::agent::INTERRUPTED_TOOL_RESULT, true);
        let (seq, arc_stub) = agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(stub);
        let _ = session
            .append_agent_message(agent.as_ref(), seq, &arc_stub)
            .await;
        let (name, input) = crate::compaction::history_call(raw_name, input);
        crate::tool_inspection::record_unrun_call(
            session,
            &agent.id(),
            call_id,
            name,
            &input,
            crate::agent::INTERRUPTED_TOOL_RESULT,
        )
        .await;
        // The cell allocated at `ToolCallStart` must not stay `Running`.
        let prev = agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .tool_item(call_id)
            .cloned();
        if let Some(prev) = prev
            && let TranscriptKind::ToolCall {
                title,
                intent,
                duration_ms,
                task,
                ..
            } = prev.kind
        {
            // A cancellation before dispatch leaves the stream's provisional `tool` title.
            let (title, intent) = if name != raw_name {
                (
                    tool_title(name, &input),
                    pled_harness_tools::intent_of(&input),
                )
            } else {
                (title, intent)
            };
            let item = TranscriptItem {
                seq: prev.seq,
                agent: agent.id(),
                ts_ms: pled_harness_types::now_ms(),
                kind: TranscriptKind::ToolCall {
                    call_id: call_id.clone(),
                    name: name.to_owned(),
                    title,
                    intent,
                    status: ToolStatus::Error,
                    preview: crate::agent::INTERRUPTED_TOOL_RESULT.to_string(),
                    diff: None,
                    duration_ms,
                    task,
                },
            };
            agent
                .transcript
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .upsert(item.clone());
            session.events.emit(Event::ItemUpdated(item));
        }
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tools_tests;

#[cfg(test)]
#[path = "tools_bash_tests.rs"]
mod tools_bash_tests;

#[cfg(test)]
#[path = "tools_secrets_tests.rs"]
mod tools_secrets_tests;
