//! Stream↔MCP tool-call pairing, claim/synthesis, and late-stream adoption.
//!
//! Pairs streamed `ToolCallStart`/`ToolCallArgsDelta` hints with incoming MCP
//! `tools/call` requests in either arrival order:
//! - Stream first: `on_tool_call_start` creates a building cell and
//!   `claim_or_synthesize` pops the matching `StreamedTool`.
//! - MCP first (e.g. Antigravity ACP race): `claim_or_synthesize` synthesizes
//!   a `CallId` + `ToolUse` and records a [`SynthesizedTool`]; a later
//!   `ToolCallStart` (+ optional args) with the same name/args adopts it
//!   without creating a duplicate transcript cell or `ToolUse`.

use std::sync::Arc;
use std::time::Instant;

use pled_harness_types::{CallId, Event, Message, ToolStatus, TranscriptItem, TranscriptKind};
use serde_json::Value;

use super::bridge::ActiveTurn;
use super::step::{
    StepBuffer, StreamedTool, SynthesizedTool, TentativeAdoption, allocate_building_tool,
    emit_building_tool_update,
};
use crate::CoreError;
use crate::agent::Agent;
use crate::session::Session;
use crate::turn::stream::{PendingToolCall, RAW_ARGS_CAP};

/// Maximum unmatched/synthesized tool calls buffered for pairing in one turn.
/// Owner: [`StepBuffer`] inside [`ActiveTurn`]; cleared at turn end.
pub(super) const MAX_UNMATCHED_CALLS: usize = 256;

fn is_empty_args(val: &Value) -> bool {
    val.is_null() || val.as_object().is_some_and(|map| map.is_empty())
}

fn record_adopted_id(step: &mut StepBuffer, id: CallId) {
    if step.adopted_stream_ids.len() >= MAX_UNMATCHED_CALLS {
        step.adopted_stream_ids.pop_front();
    }
    step.adopted_stream_ids.push_back(id);
}

fn push_synthesized(step: &mut StepBuffer, name: String, input: Value) {
    if step.synthesized_calls.len() >= MAX_UNMATCHED_CALLS {
        step.synthesized_calls.pop_front();
    }
    step.synthesized_calls
        .push_back(SynthesizedTool { name, input });
}

/// Resolve all remaining `tentative_adoptions` before committing a step:
/// pass 1 matches exact `(name, parsed_args)` against `synthesized_calls`,
/// pass 2 falls back to matching by `name` when streamed args are empty/`{}`,
/// and anything still unmatched is promoted into `building_tools`.
pub(super) fn resolve_tentative_adoptions(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    step: &mut StepBuffer,
) {
    let tentative = std::mem::take(&mut step.tentative_adoptions);
    if tentative.is_empty() {
        return;
    }

    let mut remaining = Vec::with_capacity(tentative.len());
    for (index, cand) in tentative {
        let trimmed = cand.args.trim();
        if !trimmed.is_empty()
            && let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
            && let Some(pos) = step
                .synthesized_calls
                .iter()
                .position(|s| s.name == cand.name && s.input == parsed)
        {
            step.synthesized_calls.remove(pos);
            record_adopted_id(step, cand.call_id);
            continue;
        }
        remaining.push((index, cand));
    }

    for (index, cand) in remaining {
        let trimmed = cand.args.trim();
        let empty_or_trivial = trimmed.is_empty()
            || serde_json::from_str::<Value>(trimmed).is_ok_and(|val| is_empty_args(&val));
        if empty_or_trivial
            && let Some(pos) = step
                .synthesized_calls
                .iter()
                .position(|s| s.name == cand.name)
        {
            step.synthesized_calls.remove(pos);
            record_adopted_id(step, cand.call_id);
            continue;
        }

        let has_args = !cand.args.is_empty();
        allocate_building_tool(
            session,
            agent,
            step,
            index,
            cand.call_id,
            cand.name,
            cand.args,
            cand.args_capped,
        );
        if has_args && let Some(building) = step.building_tools.get(&index) {
            emit_building_tool_update(session, agent, building);
        }
    }
}

/// Write error `ToolResult` stubs for any streamed calls committed in an earlier
/// step that never received an MCP `tools/call` before the next assistant step.
pub(super) async fn stub_stale_unmatched(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    stale: Vec<StreamedTool>,
) {
    for tool in stale {
        let stub = Message::tool_result(
            tool.call_id.clone(),
            crate::agent::INTERRUPTED_TOOL_RESULT,
            true,
        );
        let (seq, arc_stub) = agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(stub);
        let _ = session
            .append_agent_message(agent.as_ref(), seq, &arc_stub)
            .await;
        crate::tool_inspection::record_unrun_call(
            session,
            &agent.id(),
            &tool.call_id,
            &tool.name,
            &tool.input,
            crate::agent::INTERRUPTED_TOOL_RESULT,
        )
        .await;

        let item = TranscriptItem {
            seq: tool.item_seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::ToolCall {
                call_id: tool.call_id,
                name: tool.name.clone(),
                title: tool.name,
                intent: None,
                status: ToolStatus::Error,
                preview: crate::agent::INTERRUPTED_TOOL_RESULT.to_string(),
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
        session.events.emit(Event::ItemUpdated(item));
    }
}

impl ActiveTurn {
    pub(crate) fn on_tool_call_start(&self, index: u32, id: CallId, name: String) {
        let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        if step.adopted_stream_ids.iter().any(|seen| seen == &id) {
            return;
        }
        if step.synthesized_calls.iter().any(|s| s.name == name)
            && step.tentative_adoptions.len() < MAX_UNMATCHED_CALLS
        {
            step.tentative_adoptions.retain(|_, t| t.call_id != id);
            step.tentative_adoptions.insert(
                index,
                TentativeAdoption {
                    call_id: id,
                    name,
                    args: String::new(),
                    args_capped: false,
                },
            );
            return;
        }
        allocate_building_tool(
            &self.session,
            &self.agent,
            &mut step,
            index,
            id,
            name,
            String::new(),
            false,
        );
    }

    pub(crate) fn on_tool_call_args_delta(&self, index: u32, delta: &str, now: Instant) {
        let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(tentative) = step.tentative_adoptions.get_mut(&index) {
            if tentative.args.len() + delta.len() > RAW_ARGS_CAP {
                tentative.args_capped = true;
            } else {
                tentative.args.push_str(delta);
            }
            let trimmed = tentative.args.trim();
            let decision = if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                let name = tentative.name.clone();
                if let Some(pos) = step
                    .synthesized_calls
                    .iter()
                    .position(|s| s.name == name && s.input == parsed)
                {
                    TentativeDeltaAction::Adopt(pos)
                } else if is_empty_args(&parsed)
                    && step.synthesized_calls.iter().any(|s| s.name == name)
                {
                    // Empty `{}` may still match by name at step commit unless an
                    // exact-args sibling claims the synthesized entry first.
                    TentativeDeltaAction::KeepWaiting
                } else {
                    TentativeDeltaAction::Promote
                }
            } else if tentative.args_capped {
                TentativeDeltaAction::Promote
            } else {
                TentativeDeltaAction::KeepWaiting
            };

            match decision {
                TentativeDeltaAction::Adopt(pos) => {
                    step.synthesized_calls.remove(pos);
                    if let Some(adopted) = step.tentative_adoptions.remove(&index) {
                        record_adopted_id(&mut step, adopted.call_id);
                    }
                }
                TentativeDeltaAction::Promote => {
                    if let Some(cand) = step.tentative_adoptions.remove(&index) {
                        allocate_building_tool(
                            &self.session,
                            &self.agent,
                            &mut step,
                            index,
                            cand.call_id,
                            cand.name,
                            cand.args,
                            cand.args_capped,
                        );
                        if let Some(building) = step.building_tools.get(&index) {
                            emit_building_tool_update(&self.session, &self.agent, building);
                        }
                    }
                }
                TentativeDeltaAction::KeepWaiting => {}
            }
            return;
        }

        if let Some(building) = step.building_tools.get_mut(&index) {
            if building.args.len() + delta.len() > RAW_ARGS_CAP {
                if !building.args_capped {
                    building.args_capped = true;
                    emit_building_tool_update(&self.session, &self.agent, building);
                }
            } else {
                building.args.push_str(delta);
                if building.coalescer.push(delta, now).is_some() {
                    emit_building_tool_update(&self.session, &self.agent, building);
                }
            }
        }
    }

    /// True when a streamed call (already committed or still building) exists
    /// with `name`, so it can run concurrently without the unstreamed serializer.
    pub(super) fn has_streamed_candidate(&self, name: &str) -> bool {
        let step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        step.unmatched_calls.iter().any(|c| c.name == name)
            || step.building_tools.values().any(|b| b.name == name)
    }

    /// Pair an incoming MCP `tools/call` with the first matching streamed call
    /// (committing still-building calls if `MessageEnd` has not arrived yet), or
    /// synthesize a `CallId` + `ToolUse` block if the CLI has not streamed it yet.
    pub(super) async fn claim_or_synthesize(
        &self,
        name: &str,
        args: &Value,
    ) -> Result<PendingToolCall, CoreError> {
        let _guard = self.commit_lock.lock().await;

        if let Some(matched) = self.pop_unmatched(name, args) {
            return Ok(PendingToolCall {
                call_id: matched.call_id,
                name: matched.name,
                input: args.clone(),
                parse_err: None,
                item_seq: Some(matched.item_seq),
            });
        }

        let has_building = {
            let step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            step.building_tools.values().any(|b| b.name == name)
        };
        if has_building {
            self.commit_step_locked(Some((name, args)), None, false)
                .await?;
            if let Some(matched) = self.pop_unmatched(name, args) {
                return Ok(PendingToolCall {
                    call_id: matched.call_id,
                    name: matched.name,
                    input: args.clone(),
                    parse_err: None,
                    item_seq: Some(matched.item_seq),
                });
            }
        }

        let call_id = CallId::generate();
        let item_seq = self
            .commit_step_locked(
                None,
                Some((call_id.clone(), name.to_string(), args.clone())),
                false,
            )
            .await?;
        {
            let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            push_synthesized(&mut step, name.to_string(), args.clone());
        }
        Ok(PendingToolCall {
            call_id,
            name: name.to_string(),
            input: args.clone(),
            parse_err: None,
            item_seq,
        })
    }

    /// Record the result of a tool executed natively by the external CLI
    /// (e.g. `WebSearch` or `search_web`), committing its `ToolUse` first if
    /// no `MessageEnd` arrived yet.
    pub(crate) async fn on_native_tool_result(
        &self,
        call_id: CallId,
        output: String,
        is_error: bool,
    ) -> Result<(), CoreError> {
        let _guard = self.commit_lock.lock().await;
        let is_building = {
            let step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            step.building_tools.values().any(|b| b.call_id == call_id)
        };
        if is_building {
            self.commit_step_locked(None, None, false).await?;
        }
        let tool = {
            let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            step.unmatched_calls
                .iter()
                .position(|c| c.call_id == call_id)
                .and_then(|pos| step.unmatched_calls.remove(pos))
        };
        let Some(tool) = tool else {
            return Ok(());
        };
        let msg = Message::tool_result(tool.call_id.clone(), output.clone(), is_error);
        let (seq, arc_msg) = self
            .agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(msg);
        let _ = self
            .session
            .append_agent_message(&self.agent, seq, &arc_msg)
            .await;
        if let Err(error) = crate::tool_inspection::record_tool_call(
            &self.session,
            &self.agent.id(),
            &tool.call_id,
            &tool.name,
            &tool.input,
            Some(output.as_str()),
            is_error,
            &[],
            &[],
            None,
        )
        .await
        {
            log::warn!("tool inspection: {error}");
        }
        let title =
            crate::transcript::tool_title(&tool.name, &tool.input, crate::turn::tools::TITLE_KEYS);
        let preview =
            pled_harness_types::truncate_head_tail(&output, pled_harness_types::PREVIEW_CAP_CHARS);
        let duration_ms = tool.started_at.elapsed().as_millis() as u64;
        let status = if is_error {
            ToolStatus::Error
        } else {
            ToolStatus::Ok
        };
        let item = TranscriptItem {
            seq: tool.item_seq,
            agent: self.agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::ToolCall {
                call_id: tool.call_id,
                name: tool.name,
                title,
                intent: None,
                status,
                preview,
                diff: None,
                duration_ms: Some(duration_ms),
                task: None,
            },
        };
        self.agent
            .transcript
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .upsert(item.clone());
        self.session.events.emit(Event::ItemUpdated(item));
        self.maybe_restore_thinking();
        Ok(())
    }

    fn pop_unmatched(&self, name: &str, args: &Value) -> Option<StreamedTool> {
        let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(pos) = step
            .unmatched_calls
            .iter()
            .position(|c| c.name == name && &c.input == args)
        {
            return step.unmatched_calls.remove(pos);
        }
        if let Some(pos) = step.unmatched_calls.iter().position(|c| c.name == name) {
            return step.unmatched_calls.remove(pos);
        }
        None
    }
}

enum TentativeDeltaAction {
    Adopt(usize),
    Promote,
    KeepWaiting,
}
