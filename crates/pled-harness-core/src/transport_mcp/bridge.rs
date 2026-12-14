//! Live turn bridge pairing external transport streams with MCP `tools/call`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use pled_harness_types::{
    AgentStatus, CallId, ContentBlock, Event, Message, Role, TranscriptItem, TranscriptKind,
};
use serde_json::Value;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::pairing::{MAX_UNMATCHED_CALLS, resolve_tentative_adoptions, stub_stale_unmatched};
use super::step::{
    StepBuffer, StreamedTool, emit_building_tool_update, fail_building_tools,
    flush_and_close_text_cells,
};
use crate::CoreError;
use crate::agent::Agent;
use crate::session::Session;
use crate::turn::stream::finish_args;

/// Live state shared between `run_external_turn` and the agent's MCP server for
/// the duration of one external turn.
pub(crate) struct ActiveTurn {
    pub(super) session: Arc<Session>,
    pub(super) agent: Arc<Agent>,
    pub(super) cancel: CancellationToken,
    /// Serializes assistant-message commits between the stream task and MCP calls.
    pub(super) commit_lock: tokio::sync::Mutex<()>,
    /// Serializes synthetic (unstreamed) `ToolUse` commit + `execute_one` so two
    /// concurrent unstreamed calls never interleave `ToolUse` and `ToolResult`.
    pub(super) unstreamed_serial: tokio::sync::Mutex<()>,
    pub(super) step: Mutex<StepBuffer>,
    in_flight: AtomicUsize,
    idle_notify: Notify,
}

impl ActiveTurn {
    pub(crate) fn new(
        session: Arc<Session>,
        agent: Arc<Agent>,
        turn_cancel: &CancellationToken,
    ) -> Arc<Self> {
        Arc::new(Self {
            session,
            agent,
            cancel: turn_cancel.child_token(),
            commit_lock: tokio::sync::Mutex::new(()),
            unstreamed_serial: tokio::sync::Mutex::new(()),
            step: Mutex::new(StepBuffer::default()),
            in_flight: AtomicUsize::new(0),
            idle_notify: Notify::new(),
        })
    }

    /// Labels the agent with what the CLI's model is streaming, emitting only on a
    /// change. Skipped while an MCP call runs: that call's title (set by
    /// `precheck`) is the activity until [`InFlightGuard`] hands back `thinking`.
    pub(crate) fn note_stream_activity(&self, activity: &str) {
        if self.in_flight.load(Ordering::Acquire) > 0 || self.cancel.is_cancelled() {
            return;
        }
        if self.agent.set_stream_activity(activity) {
            self.session
                .events
                .emit(Event::AgentUpdated(self.agent.info()));
        }
    }

    pub(crate) fn next_flush_deadline(&self) -> Option<Instant> {
        let step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        let mut min_dl = [
            step.text_coalescer.deadline(),
            step.reasoning_coalescer.deadline(),
        ]
        .into_iter()
        .flatten()
        .min();
        for b in step.building_tools.values() {
            if let Some(dl) = b.coalescer.deadline() {
                min_dl = Some(min_dl.map_or(dl, |cur| cur.min(dl)));
            }
        }
        min_dl
    }

    pub(crate) fn flush_due(&self, now: Instant) {
        let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(flush) = step.text_coalescer.take_if_due(now)
            && let Some(seq) = step.assistant_item_seq
        {
            self.session.events.emit(Event::TextDelta {
                agent: self.agent.id(),
                item_seq: seq,
                text: flush,
            });
        }
        if let Some(flush) = step.reasoning_coalescer.take_if_due(now)
            && let Some(seq) = step.reasoning_item_seq
        {
            self.session.events.emit(Event::ReasoningDelta {
                agent: self.agent.id(),
                item_seq: seq,
                text: flush,
            });
        }
        for building in step.building_tools.values_mut() {
            if building.coalescer.take_if_due(now).is_some() {
                emit_building_tool_update(&self.session, &self.agent, building);
            }
        }
    }

    pub(crate) fn on_text_delta(&self, text: &str, now: Instant) {
        if text.is_empty() {
            return;
        }
        let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        if step.assistant_item_seq.is_none() {
            let item_seq = step.items.next(&self.agent);
            step.assistant_item_seq = Some(item_seq);
            let item = TranscriptItem {
                seq: item_seq,
                agent: self.agent.id(),
                ts_ms: pled_harness_types::now_ms(),
                kind: TranscriptKind::Assistant {
                    text: String::new(),
                    complete: false,
                },
            };
            self.agent
                .transcript
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .upsert(item.clone());
            self.session.events.emit(Event::ItemAdded(item));
        }
        step.text_acc.push_str(text);
        if let Some(flush) = step.text_coalescer.push(text, now)
            && let Some(seq) = step.assistant_item_seq
        {
            self.session.events.emit(Event::TextDelta {
                agent: self.agent.id(),
                item_seq: seq,
                text: flush,
            });
        }
    }

    pub(crate) fn on_reasoning_delta(&self, text: &str, now: Instant) {
        if text.is_empty() {
            return;
        }
        let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        if step.reasoning_item_seq.is_none() {
            let item_seq = step.items.next(&self.agent);
            step.reasoning_item_seq = Some(item_seq);
            let item = TranscriptItem {
                seq: item_seq,
                agent: self.agent.id(),
                ts_ms: pled_harness_types::now_ms(),
                kind: TranscriptKind::Reasoning {
                    text: String::new(),
                    complete: false,
                },
            };
            self.agent
                .transcript
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .upsert(item.clone());
            self.session.events.emit(Event::ItemAdded(item));
        }
        step.reasoning_acc.push_str(text);
        if let Some(flush) = step.reasoning_coalescer.push(text, now)
            && let Some(seq) = step.reasoning_item_seq
        {
            self.session.events.emit(Event::ReasoningDelta {
                agent: self.agent.id(),
                item_seq: seq,
                text: flush,
            });
        }
    }

    pub(crate) fn on_reasoning_signature(&self, signature: String) {
        let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
        step.reasoning_signature = Some(signature);
    }

    /// Commit any buffered assistant text, reasoning, and streamed tool calls as
    /// one `Role::Assistant` history message and finalize their transcript cells.
    pub(crate) async fn commit_step(&self) -> Result<(), CoreError> {
        let _guard = self.commit_lock.lock().await;
        self.commit_step_locked(None, None).await.map(|_| ())
    }

    pub(super) async fn commit_step_locked(
        &self,
        fallback_args: Option<(&str, &Value)>,
        synthetic_tool: Option<(CallId, String, Value)>,
    ) -> Result<Option<u64>, CoreError> {
        let is_stream_boundary = fallback_args.is_none() && synthetic_tool.is_none();
        let (
            stale_unmatched,
            msg,
            assistant_text,
            finished_tools,
            text_cells,
            items,
            synthetic_seq,
        ) = {
            let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            if synthetic_tool.is_none() {
                resolve_tentative_adoptions(&self.session, &self.agent, &mut step);
            }
            let text_cells = [step.reasoning_item_seq, step.assistant_item_seq];
            flush_and_close_text_cells(&self.session, &self.agent, &mut step);

            let text = std::mem::take(&mut step.text_acc);
            let reasoning = std::mem::take(&mut step.reasoning_acc);
            let reasoning_signature = step.reasoning_signature.take();
            let building_tools = std::mem::take(&mut step.building_tools);

            if text.is_empty()
                && reasoning.is_empty()
                && reasoning_signature.is_none()
                && building_tools.is_empty()
                && synthetic_tool.is_none()
            {
                return Ok(None);
            }

            // If a new assistant step is committing at a stream boundary while
            // an earlier step left unclaimed ToolUses and no MCP call is running,
            // stub them first so history never strands an unanswered ToolUse.
            let stale_unmatched = if is_stream_boundary
                && self.in_flight.load(Ordering::Acquire) == 0
                && !step.unmatched_calls.is_empty()
            {
                step.unmatched_calls.drain(..).collect()
            } else {
                Vec::new()
            };

            let mut blocks = Vec::new();
            if !reasoning.is_empty() || reasoning_signature.is_some() {
                blocks.push(ContentBlock::Reasoning {
                    text: reasoning,
                    signature: reasoning_signature,
                });
            }
            if !text.is_empty() {
                blocks.push(ContentBlock::Text { text: text.clone() });
            }

            let mut finished_tools = Vec::with_capacity(building_tools.len());
            let mut used_fallback = false;
            for (_, building) in building_tools {
                let input = if building.args.trim().is_empty() {
                    if !used_fallback
                        && let Some((fb_name, fb_args)) = fallback_args
                        && fb_name == building.name
                    {
                        used_fallback = true;
                        fb_args.clone()
                    } else {
                        serde_json::json!({})
                    }
                } else {
                    let (_, val) = finish_args(&building.args, building.args_capped, false);
                    val
                };
                blocks.push(ContentBlock::ToolUse {
                    id: building.call_id.clone(),
                    name: building.name.clone(),
                    input: input.clone(),
                });
                finished_tools.push(StreamedTool {
                    call_id: building.call_id,
                    name: building.name,
                    input,
                    item_seq: building.item_seq,
                });
            }
            let synthetic_seq = synthetic_tool.map(|(call_id, name, input)| {
                let seq = super::step::add_tool_cell(
                    &self.session,
                    &self.agent,
                    &mut step,
                    &call_id,
                    &name,
                );
                blocks.push(ContentBlock::ToolUse {
                    id: call_id,
                    name,
                    input,
                });
                seq
            });

            (
                stale_unmatched,
                Message::new(Role::Assistant, blocks),
                text,
                finished_tools,
                text_cells,
                std::mem::take(&mut step.items),
                synthetic_seq,
            )
        };

        if !stale_unmatched.is_empty() {
            stub_stale_unmatched(&self.session, &self.agent, stale_unmatched).await;
        }

        items
            .persist(
                &self.session,
                &self.agent,
                msg,
                text_cells,
                finished_tools
                    .iter()
                    .map(|tool| tool.item_seq)
                    .chain(synthetic_seq),
            )
            .await?;
        if !assistant_text.is_empty() {
            let _ = self
                .session
                .plugins
                .run_hooks(&pled_harness_plugin::HookEvent::OnMessage {
                    role: "assistant".to_string(),
                    text: assistant_text,
                })
                .await;
        }

        if !finished_tools.is_empty() {
            let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            for tool in finished_tools {
                if step.unmatched_calls.len() >= MAX_UNMATCHED_CALLS {
                    step.unmatched_calls.pop_front();
                }
                step.unmatched_calls.push_back(tool);
            }
        }

        Ok(synthetic_seq)
    }

    /// Flush partial text/reasoning on interrupt and fail any still-building tool cells.
    pub(crate) async fn finish_interrupted(&self) {
        self.cancel.cancel();
        let _guard = self.commit_lock.lock().await;
        let (partial, building) = {
            let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            let text_cells = [step.reasoning_item_seq, step.assistant_item_seq];
            flush_and_close_text_cells(&self.session, &self.agent, &mut step);
            let building = std::mem::take(&mut step.building_tools);
            step.unmatched_calls.clear();
            step.synthesized_calls.clear();
            step.tentative_adoptions.clear();

            let text = std::mem::take(&mut step.text_acc);
            let reasoning = std::mem::take(&mut step.reasoning_acc);
            let signature = step.reasoning_signature.take();
            let partial = if text.is_empty() && reasoning.is_empty() && signature.is_none() {
                None
            } else {
                let mut blocks = Vec::new();
                if !reasoning.is_empty() || signature.is_some() {
                    blocks.push(ContentBlock::Reasoning {
                        text: reasoning,
                        signature,
                    });
                }
                if !text.is_empty() {
                    blocks.push(ContentBlock::Text { text });
                }
                Some((
                    Message::new(Role::Assistant, blocks),
                    text_cells,
                    std::mem::take(&mut step.items),
                ))
            };
            (partial, building)
        };
        fail_building_tools(&self.session, &self.agent, building).await;
        if let Some((msg, cells, items)) = partial
            && let Err(error) = items
                .persist(&self.session, &self.agent, msg, cells, std::iter::empty())
                .await
        {
            log::warn!("partial assistant message: {error}");
        }
    }

    /// Fail any still-building tool cells on stream/transport error.
    pub(crate) async fn finish_failed(&self) {
        self.cancel.cancel();
        let building = {
            let mut step = self.step.lock().unwrap_or_else(|p| p.into_inner());
            flush_and_close_text_cells(&self.session, &self.agent, &mut step);
            step.unmatched_calls.clear();
            step.synthesized_calls.clear();
            step.tentative_adoptions.clear();
            std::mem::take(&mut step.building_tools)
        };
        fail_building_tools(&self.session, &self.agent, building).await;
    }

    /// Cancel any in-flight MCP calls and wait for their handlers to unwind
    /// before releasing the turn so no late write lands after `TurnEnded`.
    pub(crate) async fn cancel_and_drain_inflight(&self) {
        self.cancel.cancel();
        while self.in_flight.load(Ordering::Acquire) > 0 {
            let notified = self.idle_notify.notified();
            if self.in_flight.load(Ordering::Acquire) == 0 {
                break;
            }
            notified.await;
        }
    }
}

/// Shared turn slot connecting [`super::TransportMcpEndpoint`] to the currently
/// running external turn (or `None` while idle / compacting).
#[derive(Default)]
pub(crate) struct TurnBridge {
    active: RwLock<Option<Arc<ActiveTurn>>>,
}

impl TurnBridge {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(crate) fn set_active(&self, active: Arc<ActiveTurn>) {
        *self.active.write().unwrap_or_else(|p| p.into_inner()) = Some(active);
    }

    pub(crate) fn clear_active(&self) -> Option<Arc<ActiveTurn>> {
        self.active
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .take()
    }

    pub(super) fn current(&self) -> Option<Arc<ActiveTurn>> {
        self.active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

pub(super) struct InFlightGuard {
    active: Arc<ActiveTurn>,
}

impl InFlightGuard {
    pub(super) fn enter(active: Arc<ActiveTurn>) -> Self {
        active.in_flight.fetch_add(1, Ordering::AcqRel);
        Self { active }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let prev = self.active.in_flight.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            if !self.active.cancel.is_cancelled() && !self.active.agent.stop_requested() {
                self.active
                    .agent
                    .set_status(AgentStatus::Thinking, Some("thinking".to_string()));
                self.active
                    .session
                    .events
                    .emit(Event::AgentUpdated(self.active.agent.info()));
            }
            self.active.idle_notify.notify_waiters();
        }
    }
}
