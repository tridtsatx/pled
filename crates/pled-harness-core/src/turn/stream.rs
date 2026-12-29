//! Stream consumption for the turn loop: delta coalescing, live transcript updates.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

use futures::{Stream, StreamExt};
use pled_harness_provider::{EventStream, ProviderError};
use pled_harness_types::{
    CallId, ContentBlock, Event, Message, Role, StopReason, StreamEvent, ToolStatus,
    TranscriptItem, TranscriptKind, Usage, truncate_head_tail,
};
use tokio_util::sync::CancellationToken;

use crate::agent::{Agent, STREAMING_REASONING, STREAMING_TEXT};
use crate::session::Session;
use crate::transcript::DeltaCoalescer;

/// Labels the agent with what its model is streaming, emitting `AgentUpdated` only
/// when the label changed (almost every delta finds it already set).
fn note_stream_activity(session: &Arc<Session>, agent: &Arc<Agent>, activity: &str) {
    if agent.set_stream_activity(activity) {
        session.events.emit(Event::AgentUpdated(agent.info()));
    }
}

/// Update the live transcript item and broadcast the matching delta atomically
/// under `agent.transcript` so `optimistic_snapshot` never drops or duplicates chunks.
pub(crate) fn emit_stream_delta(
    session: &Session,
    agent: &Agent,
    item_seq: u64,
    text: String,
    reasoning: bool,
) {
    if text.is_empty() {
        return;
    }
    let mut transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
    transcript.append_delta(item_seq, &text, reasoning);
    let event = if reasoning {
        Event::ReasoningDelta {
            agent: agent.id(),
            item_seq,
            text,
        }
    } else {
        Event::TextDelta {
            agent: agent.id(),
            item_seq,
            text,
        }
    };
    session.events.emit(event);
}

/// Raw argument bytes kept per in-flight call — a provider emitting unbounded
/// args must not grow memory without bound. Past it the buffer stops growing
/// and the cell preview carries a truncation note.
pub(crate) const RAW_ARGS_CAP: usize = 1024 * 1024;
/// The same cap in MiB, for the error text a capped call returns.
const RAW_ARGS_CAP_MIB: usize = RAW_ARGS_CAP / (1024 * 1024);
/// The streamed-args cell preview shows head+tail only; the parsed tool
/// output replaces it when the call lands.
const ARGS_PREVIEW_CAP: usize = 6_000;

/// A tool call still streaming: raw args accumulate under a cap while the
/// transcript cell created at `ToolCallStart` shows them live.
struct BuildingToolCall {
    call_id: CallId,
    name: String,
    /// Raw JSON args received so far (bounded by `RAW_ARGS_CAP`).
    args: String,
    /// Set once the cap was hit — the cell notes the truncation exactly once.
    args_capped: bool,
    /// The transcript cell allocated at `ToolCallStart`; reused by dispatch.
    item_seq: u64,
    /// Coalesces `ItemUpdated` emissions for the args preview.
    coalescer: DeltaCoalescer,
}

/// A fully received tool call handed to dispatch.
pub struct PendingToolCall {
    pub call_id: CallId,
    pub name: String,
    pub input: serde_json::Value,
    pub parse_err: Option<String>,
    /// Transcript cell seq created at `ToolCallStart`; `None` only when the
    /// call arrived without a start event — dispatch creates the cell then.
    pub item_seq: Option<u64>,
}

#[derive(Debug)]
pub(crate) struct StreamFailure {
    pub error: ProviderError,
    pub emitted: bool,
}

pub struct StreamOutcome {
    pub(super) items: crate::agent::StreamItems,
    pub(super) text_cells: [Option<u64>; 2],
    pub text: String,
    pub reasoning: String,
    pub reasoning_signature: Option<String>,
    pub tool_calls: Vec<PendingToolCall>,
    pub usage: Usage,
    pub interrupted: bool,
    /// Milliseconds from the first output token of any kind (text, reasoning,
    /// tool-call arguments) to the end of the stream: the streaming time a
    /// tokens/second figure divides by (`pled_harness_types::throughput`). `None`
    /// when nothing was output.
    pub output_ms: Option<u64>,
}

/// Start of the model-facing text of a call that was cut off mid-arguments. The
/// dispatcher keys on it to report the call as cut off instead of as bad JSON.
pub(crate) const CUT_OFF_PREFIX: &str = "tool call cut off: ";

/// What the model is told about a call whose arguments never finished.
fn cut_off_message(cause: &str) -> String {
    format!(
        "{CUT_OFF_PREFIX}{cause}, so the call was NOT executed and nothing was written. \
         Re-issue it in smaller pieces: create the file with the first part, then append the \
         rest with `edit`, or move the bulk into several smaller calls."
    )
}

/// Decide the dispatchable input for a finished streaming call.
///
/// `hit_output_limit`: the provider ended the response at the output-token limit
/// (`finish_reason: length`) and this is the call that was still streaming.
/// Valid JSON proves nothing then: some gateways close a torn string and the
/// object themselves, so a file would be written with a tear in it.
///
/// Four cases, in this order.
///
/// 1. The args were cut at `RAW_ARGS_CAP`. The buffer holds a JSON *prefix* —
///    an unclosed string, or a missing `}` or `,`, whatever the cut landed
///    inside — so parsing it would report a syntax error that describes the cut
///    rather than what the model actually sent. It is not a parse failure; it
///    is a call Pled Harness refused to dispatch, and saying so plainly is what lets
///    the model retry with smaller arguments instead of concluding its own
///    output was malformed. The input is `{}` and no tool ever sees it.
/// 2. The response was cut at the output limit while this call streamed: whatever
///    parses is a prefix of what the model meant, so it is refused too.
/// 3. Complete args that do not parse — a real error, reported as one. A parse
///    that failed at end of input is a cut (dropped connection), not a typo.
/// 4. Complete args that parse.
pub(crate) fn finish_args(
    args: &str,
    args_capped: bool,
    hit_output_limit: bool,
) -> (Option<String>, serde_json::Value) {
    if hit_output_limit {
        return (
            Some(cut_off_message(
                "the response hit the output token limit while the arguments were streaming",
            )),
            serde_json::json!({}),
        );
    }
    if args_capped {
        return (
            Some(format!(
                "arguments exceeded the {RAW_ARGS_CAP_MIB} MiB streaming cap and were not parsed; \
                 they are incomplete JSON by construction. Re-issue the call with smaller \
                 arguments (write long content to a file and pass its path)."
            )),
            serde_json::json!({}),
        );
    }
    match serde_json::from_str::<serde_json::Value>(args) {
        Ok(v) => (None, v),
        Err(e) if e.is_eof() => (
            Some(cut_off_message(
                "the arguments ended before the JSON did (the stream was cut)",
            )),
            serde_json::json!({}),
        ),
        Err(e) => (Some(e.to_string()), serde_json::json!({})),
    }
}

/// The transcript cell for a streaming call: `ItemUpdated` with the raw args
/// received so far as the preview (display-capped). Title/intent stay
/// provisional until dispatch parses the args.
fn emit_tool_call_update(session: &Arc<Session>, agent: &Arc<Agent>, building: &BuildingToolCall) {
    let mut preview = truncate_head_tail(&building.args, ARGS_PREVIEW_CAP);
    if building.args_capped {
        preview.push_str("\n…[arguments truncated at 1 MiB]");
    }
    let item = TranscriptItem {
        seq: building.item_seq,
        agent: agent.id(),
        ts_ms: pled_harness_types::now_ms(),
        kind: TranscriptKind::ToolCall {
            call_id: building.call_id.clone(),
            name: building.name.clone(),
            title: building.name.clone(),
            intent: None,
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
    session.events.emit(Event::ItemUpdated(item));
}

/// The stream died (interrupt or provider failure) before these calls could
/// dispatch: their cells must not stay `Running` forever.
fn fail_streaming_tool_calls(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    tool_calls_building: &BTreeMap<u32, BuildingToolCall>,
) {
    for building in tool_calls_building.values() {
        let item = TranscriptItem {
            seq: building.item_seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::ToolCall {
                call_id: building.call_id.clone(),
                name: building.name.clone(),
                title: building.name.clone(),
                intent: None,
                status: ToolStatus::Error,
                preview: "cancelled".to_string(),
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

/// The flush timer fired while the stream was quiet.
struct FlushDue;

/// Next stream item, or `Err(FlushDue)` once `deadline` passes. With no deadline (nothing
/// buffered in either coalescer) no timer exists, so a silent stream causes no wakeups.
/// Cancel-safe: dropping it between polls loses no item.
async fn next_or_flush<S: Stream + Unpin>(
    stream: &mut S,
    deadline: Option<Instant>,
) -> Result<Option<S::Item>, FlushDue> {
    match deadline {
        None => Ok(stream.next().await),
        Some(at) => tokio::select! {
            item = stream.next() => Ok(item),
            _ = tokio::time::sleep_until(tokio::time::Instant::from_std(at)) => Err(FlushDue),
        },
    }
}

pub(crate) async fn consume_stream(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    cancel: &CancellationToken,
    mut stream: EventStream,
    reported_model: &mut Option<String>,
) -> Result<StreamOutcome, StreamFailure> {
    let mut text_coalescer = DeltaCoalescer::new();
    let mut reasoning_coalescer = DeltaCoalescer::new();
    let mut items = crate::agent::StreamItems::default();
    let mut assistant_item_seq: Option<u64> = None;
    let mut reasoning_item_seq: Option<u64> = None;
    let mut text_acc = String::new();
    let mut reasoning_acc = String::new();
    let mut reasoning_signature: Option<String> = None;
    let mut tool_calls_building: BTreeMap<u32, BuildingToolCall> = BTreeMap::new();
    // call_id → cell seq, for provider retries that re-issue `ToolCallStart`.
    let mut tool_call_seqs: HashMap<CallId, u64> = HashMap::new();
    let mut turn_usage = Usage::default();
    // How the provider ended the response; `MaxTokens` tears the last call.
    let mut stop_reason: Option<StopReason> = None;
    // Style guard: `mode: stream` rules scan write/edit arguments as they arrive. On a
    // hit the stream is dropped and the offending call comes back as a tool error that
    // carries the rule (index of the call, error text).
    let mut style_guard = crate::style_guard::StreamGuard::new(session).await;
    let mut style_stop: Option<(u32, String)> = None;
    // Recorded once, on the first event of any kind. This is the stage that
    // separates "the spawn path is slow" from "the provider is slow", and it is
    // measurable only here: only the stream loop sees the first event, and only
    // the agent knows when it was spawned.
    let mut first_event_recorded = false;
    let mut first_output_at: Option<Instant> = None;
    let mut failure = None;

    let stream_interrupted = loop {
        // Biased: an interrupt that is already in ends the stream even when
        // the rest of the answer is ready — never a coin flip per event.
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                break true;
            }
            res = next_or_flush(
                &mut stream,
                [text_coalescer.deadline(), reasoning_coalescer.deadline()]
                    .into_iter()
                    .flatten()
                    .min(),
            ) => {
                let now = Instant::now();
                match res {
                    Err(FlushDue) => {
                        if let Some(flush) = text_coalescer.take_if_due(now)
                            && let Some(seq) = assistant_item_seq
                        {
                            emit_stream_delta(session, agent, seq, flush, false);
                        }
                        if let Some(flush) = reasoning_coalescer.take_if_due(now)
                            && let Some(seq) = reasoning_item_seq
                        {
                            emit_stream_delta(session, agent, seq, flush, true);
                        }
                        for building in tool_calls_building.values_mut() {
                            if building.coalescer.take_if_due(now).is_some() {
                                emit_tool_call_update(session, agent, building);
                            }
                        }
                    }
                    Ok(None) => {
                        break false;
                    }
                    Ok(Some(event_res)) => {
                        if first_output_at.is_none()
                            && matches!(
                                event_res,
                                Ok(StreamEvent::TextDelta { .. }
                                    | StreamEvent::ReasoningDelta { .. }
                                    | StreamEvent::ToolCallStart { .. }
                                    | StreamEvent::ToolCallArgsDelta { .. })
                            )
                        {
                            first_output_at = Some(now);
                        }
                        if !first_event_recorded {
                            first_event_recorded = true;
                            if let Some(elapsed) = agent.since_spawn() {
                                pled_harness_types::record_launch_prompt_to_first(elapsed);
                            }
                        }
                        match event_res {
                            Ok(StreamEvent::TextDelta { text }) => {
                                if text.is_empty() {
                                    continue;
                                }
                                note_stream_activity(session, agent, STREAMING_TEXT);
                                if assistant_item_seq.is_none() {
                                    let item_seq = items.next(agent);
                                    assistant_item_seq = Some(item_seq);
                                    let item = TranscriptItem {
                                        seq: item_seq,
                                        agent: agent.id(),
                                        ts_ms: pled_harness_types::now_ms(),
                                        kind: TranscriptKind::Assistant {
                                            text: String::new(),
                                            complete: false,
                                        },
                                    };
                                    {
                                        let mut transcript = agent
                                            .transcript
                                            .lock()
                                            .unwrap_or_else(|p| p.into_inner());
                                        transcript.upsert(item.clone());
                                        session.events.emit(Event::ItemAdded(item));
                                    }
                                }
                                text_acc.push_str(&text);
                                if let Some(flush) = text_coalescer.push(&text, now)
                                    && let Some(seq) = assistant_item_seq
                                {
                                    emit_stream_delta(session, agent, seq, flush, false);
                                }
                            }
                            Ok(StreamEvent::ReasoningDelta { text }) => {
                                if text.is_empty() {
                                    continue;
                                }
                                note_stream_activity(session, agent, STREAMING_REASONING);
                                if reasoning_item_seq.is_none() {
                                    let item_seq = items.next(agent);
                                    reasoning_item_seq = Some(item_seq);
                                    let item = TranscriptItem {
                                        seq: item_seq,
                                        agent: agent.id(),
                                        ts_ms: pled_harness_types::now_ms(),
                                        kind: TranscriptKind::Reasoning {
                                            text: String::new(),
                                            complete: false,
                                        },
                                    };
                                    {
                                        let mut transcript = agent
                                            .transcript
                                            .lock()
                                            .unwrap_or_else(|p| p.into_inner());
                                        transcript.upsert(item.clone());
                                        session.events.emit(Event::ItemAdded(item));
                                    }
                                }
                                reasoning_acc.push_str(&text);
                                if let Some(flush) = reasoning_coalescer.push(&text, now)
                                    && let Some(seq) = reasoning_item_seq
                                {
                                    emit_stream_delta(session, agent, seq, flush, true);
                                }
                            }
                            Ok(StreamEvent::ReasoningSignature { signature, kind: _ }) => {
                                reasoning_signature = Some(signature);
                            }
                            Ok(StreamEvent::ToolCallStart { index, id, name }) => {
                                note_stream_activity(
                                    session,
                                    agent,
                                    &format!("preparing {name}"),
                                );
                                // Create the transcript cell immediately so the
                                // call is visible while its arguments stream in.
                                // A provider-internal retry can re-issue the same
                                // call id (usually at the same index): reuse that
                                // cell rather than stacking a duplicate.
                                let item_seq = match tool_call_seqs.get(&id) {
                                    Some(seq) => *seq,
                                    None => {
                                        let seq = items.next(agent);
                                        tool_call_seqs.insert(id.clone(), seq);
                                        let item = TranscriptItem {
                                            seq,
                                            agent: agent.id(),
                                            ts_ms: pled_harness_types::now_ms(),
                                            kind: TranscriptKind::ToolCall {
                                                call_id: id.clone(),
                                                name: name.clone(),
                                                title: name.clone(),
                                                intent: None,
                                                status: ToolStatus::Running,
                                                preview: String::new(),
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
                                        session.events.emit(Event::ItemAdded(item));
                                        seq
                                    }
                                };
                                // A retry may re-issue the same call under a
                                // different index; drop the stale attempt so the
                                // call dispatches once.
                                tool_calls_building.retain(|_, b| b.call_id != id);
                                tool_calls_building.insert(
                                    index,
                                    BuildingToolCall {
                                        call_id: id,
                                        name,
                                        args: String::new(),
                                        args_capped: false,
                                        item_seq,
                                        coalescer: DeltaCoalescer::new(),
                                    },
                                );
                            }
                            Ok(StreamEvent::ToolCallArgsDelta { index, delta }) => {
                                if let Some(building) = tool_calls_building.get_mut(&index) {
                                    if building.args.len() + delta.len() > RAW_ARGS_CAP {
                                        // Past the cap: keep the buffer, note the
                                        // truncation once, stop feeding the
                                        // coalescer — no more args updates.
                                        if !building.args_capped {
                                            building.args_capped = true;
                                            emit_tool_call_update(session, agent, building);
                                        }
                                    } else {
                                        building.args.push_str(&delta);
                                        if building.coalescer.push(&delta, now).is_some() {
                                            emit_tool_call_update(session, agent, building);
                                        }
                                        if let Some(guard) = style_guard.as_mut()
                                            && let Some(hit) = guard
                                                .check(
                                                    session,
                                                    agent,
                                                    index,
                                                    building.name.as_str(),
                                                    building.args.as_str(),
                                                )
                                                .await
                                        {
                                            style_stop = Some((index, hit.message));
                                            break false;
                                        }
                                    }
                                }
                            }
                            Ok(StreamEvent::MessageStart { model }) => {
                                *reported_model = model.filter(|m| !m.is_empty());
                            }
                            Ok(StreamEvent::Usage(u)) => {
                                crate::session_usage::update_snapshot(&mut turn_usage, u);
                                agent.set_stream_usage(turn_usage);
                            }
                            Ok(StreamEvent::MessageEnd { stop }) => {
                                stop_reason = Some(stop);
                            }
                            Err(e) => {
                                log::warn!("stream error during turn: {e}");
                                // Flush even a short final delta before handing the typed
                                // refusal back to the request loop.
                                failure = Some(StreamFailure {
                                    error: e,
                                    emitted: first_output_at.is_some() || reasoning_signature.is_some(),
                                });
                                break false;
                            }
                        }
                    }
                }
            }
        }
    };

    let output_ms = first_output_at.map(|at| at.elapsed().as_millis() as u64);

    if let Some(flush) = text_coalescer.take()
        && let Some(seq) = assistant_item_seq
    {
        emit_stream_delta(session, agent, seq, flush, false);
    }
    if let Some(flush) = reasoning_coalescer.take()
        && let Some(seq) = reasoning_item_seq
    {
        emit_stream_delta(session, agent, seq, flush, true);
    }

    if let Some(seq) = reasoning_item_seq {
        let item = TranscriptItem {
            seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::Reasoning {
                text: reasoning_acc.clone(),
                complete: true,
            },
        };
        let mut transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
        transcript.upsert(item.clone());
        session.events.emit(Event::ItemUpdated(item));
    }

    if let Some(seq) = assistant_item_seq {
        let item = TranscriptItem {
            seq,
            agent: agent.id(),
            ts_ms: pled_harness_types::now_ms(),
            kind: TranscriptKind::Assistant {
                text: text_acc.clone(),
                complete: true,
            },
        };
        let mut transcript = agent.transcript.lock().unwrap_or_else(|p| p.into_inner());
        transcript.upsert(item.clone());
        session.events.emit(Event::ItemUpdated(item));
    }

    let text_cells = [reasoning_item_seq, assistant_item_seq];
    if stream_interrupted || failure.is_some() {
        fail_streaming_tool_calls(session, agent, &tool_calls_building);
        if !text_acc.is_empty() || !reasoning_acc.is_empty() || reasoning_signature.is_some() {
            let mut blocks = Vec::new();
            if !reasoning_acc.is_empty() || reasoning_signature.is_some() {
                blocks.push(ContentBlock::Reasoning {
                    text: reasoning_acc.clone(),
                    signature: reasoning_signature.clone(),
                });
            }
            if !text_acc.is_empty() {
                blocks.push(ContentBlock::Text {
                    text: text_acc.clone(),
                });
            }
            let msg = Message::new(Role::Assistant, blocks);
            if let Err(error) = items
                .persist(session, agent, msg, text_cells, std::iter::empty())
                .await
            {
                log::warn!("partial assistant message: {error}");
            }
        }
        if let Some(failure) = failure {
            return Err(failure);
        }
        return Ok(StreamOutcome {
            items: Default::default(),
            text_cells,
            text: text_acc,
            reasoning: reasoning_acc,
            reasoning_signature,
            tool_calls: Vec::new(),
            usage: turn_usage,
            interrupted: true,
            output_ms,
        });
    }

    let mut tool_calls = Vec::new();
    // Calls stream one after another, so at the output limit only the last one
    // was torn; the ones before it were closed by the next call starting.
    let torn_index = (stop_reason == Some(StopReason::MaxTokens))
        .then(|| tool_calls_building.keys().next_back().copied())
        .flatten();
    for (index, building) in tool_calls_building {
        let (parse_err, input_val) = match &style_stop {
            Some((stop_index, message)) if *stop_index == index => {
                (Some(message.clone()), serde_json::json!({}))
            }
            _ => finish_args(
                &building.args,
                building.args_capped,
                torn_index == Some(index),
            ),
        };
        tool_calls.push(PendingToolCall {
            call_id: building.call_id,
            name: building.name,
            input: input_val,
            parse_err,
            item_seq: Some(building.item_seq),
        });
    }

    Ok(StreamOutcome {
        items,
        text_cells,
        text: text_acc,
        reasoning: reasoning_acc,
        reasoning_signature,
        tool_calls,
        usage: turn_usage,
        interrupted: false,
        output_ms,
    })
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod stream_tests;
