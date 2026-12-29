//! External agent-loop turn engine for CLI [`LoopTransport`] providers
//! (`claude-sub`, `antigravity`).
//!
//! Runs when `run_turn` resolves a provider whose `loop_transport()` returns
//! `Some`. Opens/reuses the agent's [`ExternalState`] lazily via
//! [`super::external_open`], connects the per-agent MCP socket (`transport_mcp`)
//! for incoming tool calls, streams output into Pled Harness's transcript &
//! append-only history, handles rate-limit events, external session id
//! persistence, mid-turn steer follow-ups, interrupts, and post-turn compaction.

use std::sync::Arc;
use std::time::Instant;

use futures::{Stream, StreamExt};
use pled_harness_transport::{LoopTransport, TransportError, TransportEvent};
use pled_harness_types::{
    AgentStatus, Effort, Event, ModelRoute, RateWindowInfo, StreamEvent, ToolDefinition, TurnId,
    TurnStop, Usage,
};
use tokio_util::sync::CancellationToken;

pub(crate) use super::external_helpers::native_web_search_configured;
use super::external_helpers::{
    MAX_STEERS_PER_TURN, MidTurnSteerOutcome, drain_external_steer, mark_consumed_admissions,
    persist_external_id_if_changed, try_deliver_mid_turn_steer,
};
use super::external_open::{
    EnsureOutcome, ReadyExternal, ensure_external_session, last_assistant_text,
    maybe_spawn_external_title,
};
use super::{TurnEnd, compaction_input_tokens, lifecycle};
use crate::CoreError;
use crate::admission_stop::AdmissionStop;
use crate::agent::{Agent, STREAMING_REASONING, STREAMING_TEXT};
use crate::session::Session;
use crate::transport_mcp::{ActiveTurn, TransportMcpEndpoint};

#[path = "external_usage.rs"]
pub(crate) mod usage;
use usage::ExternalUsage;

struct FlushDue;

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

/// If a model switch requested during this turn targets a different provider,
/// close and reset this transport's external session once the turn has stopped.
async fn finalize_pending_provider_switch(
    session: &Session,
    agent: &Agent,
    current_transport_id: &str,
) {
    let switching_away = agent
        .pending_external_route()
        .is_some_and(|pending| pending.route.provider != current_transport_id);
    if switching_away {
        agent.take_pending_external_route();
        agent.reset_external_session(session).await;
    }
}

struct TurnCleanup<'a> {
    session: &'a Arc<Session>,
    agent: &'a Arc<Agent>,
    transport_id: &'a str,
}

impl TurnCleanup<'_> {
    async fn interrupt(
        &self,
        consumed: &[String],
        usage: Usage,
        active_ctx: Option<(&TransportMcpEndpoint, &ActiveTurn)>,
    ) -> TurnEnd {
        if let Some((mcp, active)) = active_ctx {
            mcp.bridge().clear_active();
            active.cancel_and_drain_inflight().await;
            crate::turn::tools::stub_dangling_tool_calls(self.session, self.agent).await;
            active.finish_interrupted().await;
        }
        finalize_pending_provider_switch(self.session, self.agent, self.transport_id).await;
        mark_consumed_admissions(self.session, consumed, AdmissionStop::Interrupted).await;
        TurnEnd::new(
            lifecycle::handle_interrupted(self.session, self.agent),
            usage,
        )
    }

    async fn fail(
        &self,
        consumed: &[String],
        usage: Usage,
        message: String,
        active_ctx: Option<(&TransportMcpEndpoint, &ActiveTurn)>,
    ) -> TurnEnd {
        if let Some((mcp, active)) = active_ctx {
            mcp.bridge().clear_active();
            active.cancel_and_drain_inflight().await;
            active.finish_failed().await;
            crate::turn::tools::stub_dangling_tool_calls(self.session, self.agent).await;
        }
        finalize_pending_provider_switch(self.session, self.agent, self.transport_id).await;
        mark_consumed_admissions(self.session, consumed, AdmissionStop::failed(&message)).await;
        TurnEnd::new(
            lifecycle::finish_failed_turn(self.session, self.agent, message),
            usage,
        )
    }
}

/// Run an agent turn via an external CLI [`LoopTransport`].
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_external_turn(
    session: Arc<Session>,
    agent: Arc<Agent>,
    cancel: CancellationToken,
    turn_id: TurnId,
    admission: Option<String>,
    provider: Arc<dyn pled_harness_provider::Provider>,
    transport: Arc<dyn LoopTransport>,
    model_route: ModelRoute,
    effort: Effort,
    system_static: String,
    system_dynamic: String,
    tools_def: Vec<ToolDefinition>,
    native_web_search_tool: Option<&'static str>,
    mut turn_usage: Usage,
) -> TurnEnd {
    let cleanup = TurnCleanup {
        session: &session,
        agent: &agent,
        transport_id: transport.id(),
    };
    let mut consumed_admissions: Vec<String> = Vec::new();
    let mut emitted_rate_limit = false;
    let mut reseeded_on_send = false;
    let mut stop_continuations: u32 = 0;

    loop {
        if cancel.is_cancelled() {
            return cleanup
                .interrupt(&consumed_admissions, turn_usage, None)
                .await;
        }

        let ReadyExternal {
            ext_session,
            mcp,
            input,
            model_route: active_route,
        } = match ensure_external_session(
            &session,
            &agent,
            &cancel,
            provider.as_ref(),
            &transport,
            &model_route,
            effort,
            &system_static,
            &system_dynamic,
            &tools_def,
            native_web_search_tool,
        )
        .await
        {
            EnsureOutcome::Ready(ready) => ready,
            EnsureOutcome::Interrupted => {
                return cleanup
                    .interrupt(&consumed_admissions, turn_usage, None)
                    .await;
            }
            EnsureOutcome::Failed(message) => {
                return cleanup
                    .fail(&consumed_admissions, turn_usage, message, None)
                    .await;
            }
        };

        let active = ActiveTurn::new(Arc::clone(&session), Arc::clone(&agent), &cancel);
        mcp.bridge().set_active(Arc::clone(&active));

        let mut billing = ExternalUsage::new(&session, &agent, &active_route, true);
        let send_res = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let _ = ext_session.interrupt().await;
                return cleanup
                    .interrupt(&consumed_admissions, turn_usage, Some((&mcp, &active)))
                    .await;
            }
            res = ext_session.send(input) => res,
        };

        let mut stream = match send_res {
            Ok(s) => s,
            Err(TransportError::SessionNotFound(detail)) if !reseeded_on_send => {
                reseeded_on_send = true;
                log::warn!(
                    "external session not found during send on {}: {detail}; resetting and reseeding once",
                    transport.id()
                );
                mcp.bridge().clear_active();
                active.cancel_and_drain_inflight().await;
                agent.reset_external_session(&session).await;
                continue;
            }
            Err(err) => {
                return cleanup
                    .fail(
                        &consumed_admissions,
                        turn_usage,
                        err.to_string(),
                        Some((&mcp, &active)),
                    )
                    .await;
            }
        };

        let mut first_event_recorded = false;
        let mut turn_end_usage = Usage::default();
        let mut stream_err: Option<String> = None;
        let mut interrupted = false;
        let mut steers_sent: usize = 0;
        let mut steer_degraded = false;

        loop {
            let can_steer = ext_session.supports_mid_turn_steer()
                && !steer_degraded
                && steers_sent < MAX_STEERS_PER_TURN;

            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    interrupted = true;
                    break;
                }
                res = next_or_flush(&mut stream, active.next_flush_deadline()) => {
                    let now = Instant::now();
                    match res {
                        Err(FlushDue) => active.flush_due(now),
                        Ok(None) => break,
                        Ok(Some(Ok(event))) => {
                            if !first_event_recorded {
                                first_event_recorded = true;
                                if let Some(elapsed) = agent.since_spawn() {
                                    pled_harness_types::record_launch_prompt_to_first(elapsed);
                                }
                            }
                            match event {
                                TransportEvent::Stream(stream_ev) => {
                                    if let Err(err) = handle_stream_event(
                                        &active, stream_ev, now, &mut billing,
                                    ).await {
                                        stream_err = Some(err.to_string());
                                        break;
                                    }
                                }
                                TransportEvent::ExternalSessionId(ext_id) => {
                                    persist_external_id_if_changed(
                                        &session, &agent, transport.id(), ext_id,
                                    )
                                    .await;
                                }
                                TransportEvent::RateLimit(windows) => {
                                    emitted_rate_limit = true;
                                    let mapped = windows
                                        .into_iter()
                                        .map(|w| RateWindowInfo {
                                            id: w.id,
                                            utilization: w.utilization,
                                            resets_at: w.resets_at,
                                        })
                                        .collect();
                                    session.events.emit(Event::TransportRateLimit {
                                        provider: transport.id().to_string(),
                                        windows: mapped,
                                    });
                                }
                                TransportEvent::ContextTokens(input_tokens) => {
                                    agent.note_request_usage(&Usage {
                                        input_tokens,
                                        ..Usage::default()
                                    });
                                }
                                TransportEvent::ContextWindow(window) => {
                                    let before = session.providers.context_window(&active_route);
                                    session
                                        .providers
                                        .observe_context_window(&active_route, window);
                                    if session.providers.context_window(&active_route) != before {
                                        session.publish_context_window();
                                    }
                                }
                                TransportEvent::NativeToolResult { call_id, output, is_error } => {
                                    if let Err(err) = active
                                        .on_native_tool_result(call_id, output, is_error)
                                        .await
                                    {
                                        stream_err = Some(err.to_string());
                                        break;
                                    }
                                }
                                TransportEvent::TurnUsage(usage) => turn_end_usage = usage,
                                TransportEvent::TurnEnd { stop: _, usage } => {
                                    turn_end_usage = usage;
                                    break;
                                }
                            }
                        }
                        Ok(Some(Err(err))) => {
                            stream_err = Some(err.to_string());
                            break;
                        }
                    }
                }
                _ = agent.injections.wait_nonempty(), if can_steer => {
                    match try_deliver_mid_turn_steer(
                        &session,
                        &agent,
                        ext_session.as_ref(),
                        transport.id(),
                        admission.as_deref(),
                        &turn_id,
                        &mut consumed_admissions,
                    )
                    .await
                    {
                        MidTurnSteerOutcome::Delivered => steers_sent += 1,
                        MidTurnSteerOutcome::NothingToSend => {}
                        MidTurnSteerOutcome::FallbackToPostTurn => steer_degraded = true,
                    }
                }
            }
        }

        turn_usage += billing.finish(turn_end_usage).await;

        if interrupted {
            let _ = ext_session.interrupt().await;
            return cleanup
                .interrupt(&consumed_admissions, turn_usage, Some((&mcp, &active)))
                .await;
        }
        if let Some(message) = stream_err {
            return cleanup
                .fail(
                    &consumed_admissions,
                    turn_usage,
                    message,
                    Some((&mcp, &active)),
                )
                .await;
        }
        if let Err(err) = active.commit_step().await {
            return cleanup
                .fail(
                    &consumed_admissions,
                    turn_usage,
                    err.to_string(),
                    Some((&mcp, &active)),
                )
                .await;
        }

        mcp.bridge().clear_active();
        active.cancel_and_drain_inflight().await;
        crate::turn::tools::stub_dangling_tool_calls(&session, &agent).await;

        maybe_spawn_external_title(&session, &agent, &provider, &active_route.model);
        if let Some(ext_id) = ext_session.external_id() {
            persist_external_id_if_changed(&session, &agent, transport.id(), ext_id).await;
        }

        // Check compaction while `agent.external` is unlocked so `TransportSummarizer`
        // can run the summary turn on the live external session and then reset it.
        // Only per-request usage (or the history estimate) feeds compaction, never
        // a summed `TurnEnd.usage`.
        let est_tokens = agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .estimated_tokens;
        let last_input_tokens = compaction_input_tokens(agent.observed_prompt_tokens(), est_tokens);
        // A loop transport keeps its own cache: only the hard ceiling applies. The
        // freehand profile has none: it compacts on overflow, `/compact` or the model's ask.
        let ceiling = crate::economy::ceiling(&session, &active_route);
        if last_input_tokens >= ceiling.tokens && !crate::economy::is_freehand(&session, &agent) {
            match crate::compaction::compact_decided(
                &session,
                &agent,
                last_input_tokens,
                None,
                false,
                ceiling.fraction,
                Some(&cancel),
            )
            .await
            {
                Ok(_) => {}
                Err(CoreError::Provider(pled_harness_provider::ProviderError::Cancelled)) => {
                    log::debug!(
                        "compaction cancelled: session={} agent={}",
                        session.id,
                        agent.id()
                    );
                }
                Err(err) => {
                    log::warn!(
                        "compaction failed: session={} agent={}: {err}",
                        session.id,
                        agent.id()
                    );
                }
            }
            if cancel.is_cancelled() {
                return cleanup
                    .interrupt(&consumed_admissions, turn_usage, None)
                    .await;
            }
        }

        // Deliver any steer / notice injections queued while the external turn ran
        // as a follow-up user message inside this same Pled Harness turn.
        match drain_external_steer(
            &session,
            &agent,
            admission.as_deref(),
            &turn_id,
            &mut consumed_admissions,
        )
        .await
        {
            Ok(true) => continue,
            Ok(false) => {
                if agent.id().is_main()
                    && !agent.stop_requested()
                    && !cancel.is_cancelled()
                    && crate::hooks::continue_after_stop(
                        &session,
                        &agent,
                        &last_assistant_text(&agent).unwrap_or_default(),
                        "completed",
                        &mut stop_continuations,
                        &cancel,
                    )
                    .await
                {
                    if cancel.is_cancelled() {
                        return cleanup
                            .interrupt(&consumed_admissions, turn_usage, None)
                            .await;
                    }
                    continue;
                }
                break;
            }
            Err(err) => {
                return cleanup
                    .fail(&consumed_admissions, turn_usage, err.to_string(), None)
                    .await;
            }
        }
    }

    finalize_pending_provider_switch(&session, &agent, transport.id()).await;
    mark_consumed_admissions(&session, &consumed_admissions, AdmissionStop::Completed).await;
    agent.clear_error();
    if agent.id().is_main() {
        agent.set_status(AgentStatus::Idle, None);
        session.events.emit(Event::AgentUpdated(agent.info()));
    }

    if !emitted_rate_limit {
        let events = session.events.clone();
        crate::limits::spawn_refresh(
            transport.id(),
            Arc::clone(&provider),
            crate::limits::AFTER_REQUEST_INTERVAL,
            move |event| {
                events.emit(event);
            },
        );
    }

    TurnEnd {
        stop: TurnStop::Completed,
        usage: turn_usage,
        preempted: false,
    }
}

async fn handle_stream_event(
    active: &ActiveTurn,
    event: StreamEvent,
    now: Instant,
    billing: &mut ExternalUsage<'_>,
) -> Result<(), CoreError> {
    match event {
        StreamEvent::MessageStart { model } => billing.start(model, now).await,
        StreamEvent::TextDelta { text } => {
            billing.note_output(now);
            active.note_stream_activity(STREAMING_TEXT);
            active.on_text_delta(&text, now);
        }
        StreamEvent::ReasoningDelta { text } => {
            billing.note_output(now);
            active.note_stream_activity(STREAMING_REASONING);
            active.on_reasoning_delta(&text, now);
        }
        StreamEvent::ReasoningSignature { signature, kind: _ } => {
            active.on_reasoning_signature(signature)
        }
        StreamEvent::ToolCallStart { index, id, name } => {
            billing.note_output(now);
            // Without message bounds this is where the request's output ends.
            billing.close_span();
            active.note_stream_activity(&format!("preparing {name}"));
            active.on_tool_call_start(index, id, name)
        }
        StreamEvent::ToolCallArgsDelta { index, delta } => {
            billing.note_args(now);
            active.on_tool_call_args_delta(index, &delta, now)
        }
        StreamEvent::Usage(u) => billing.observe(u),
        StreamEvent::MessageEnd { .. } => {
            billing.close_span();
            billing.end(now).await;
            active.commit_step().await?;
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "external_tests.rs"]
mod external_tests;
