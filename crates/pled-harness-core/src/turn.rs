//! The turn loop (spec §6.2).
//!
//! ```text
//! loop {
//!   drain queued injections into history
//!   frozen = the agent's prompt inputs (re-read only after a compaction)
//!   state_update::sync        // mode / plan / date changed? one message at the END of history
//!   build CompletionRequest (system_static, system_dynamic, tools, history.for_request())
//!   stream = provider.complete(req)            // retries inside the provider
//!   consume: TextDelta → coalesce → Event::TextDelta; ReasoningDelta likewise;
//!            ToolCallStart/ArgsDelta → assemble ToolUse blocks; Usage → record;
//!            MessageEnd → stop reason (`length` tears the last call). Cancel token → abort
//!            stream, TurnStop::Interrupted.
//!   publish usage (gauge, cache hit, card counters) — every step, not only at the end
//!   history.push(assistant message)  (persist)  // append-only
//!   emit ItemUpdated(assistant complete)
//!   if no tool calls {
//!     compaction check (the final step is a step too)
//!     // point B
//!     match drain_injections(...) {
//!       Idle → plan reminder due? push it; continue — else break
//!       Continue → continue
//!       DeferredAdmission → break
//!     }
//!   }
//!   run tool calls: consecutive `Tool::runs_concurrently` calls (reads, network, read-only
//!   Safe bash) in parallel (join_all), others sequentially, each:
//!     gate → maybe ask permission (WaitingApproval) → call → cap output once → history.push(tool_result) (persist)
//!     emit ItemAdded/ItemUpdated(ToolCall …); cancel → stub tool results ("cancelled") then Interrupted
//!   // point C: urgent interrupt only (cancel token)
//!   // point D
//!   drain_injections(...)
//!   compaction check (summary asked of the cached prompt when it can be)
//!   subagent: steps += 1; stop at agents.max_turns with a notice
//! }
//! ```

mod drain;
pub(crate) mod external;
pub(crate) mod external_helpers;
mod external_open;
pub(crate) mod lifecycle;
mod post_step;
mod request;
pub(crate) mod stream;
pub(crate) mod system;
mod throughput;
pub(crate) mod tools;

use drain::{DrainOutcome, drain_injections, hide_other_admission_messages};
pub use lifecycle::start_turn;

use std::sync::Arc;

use pled_harness_types::{
    AgentStatus, ContentBlock, Event, Message, Role, TurnId, TurnStop, Usage,
};
use tokio_util::sync::CancellationToken;

use crate::CoreError;
use crate::agent::Agent;
use crate::session::Session;

/// How [`run_turn`] ended, for its supervisor.
pub(crate) struct TurnEnd {
    pub stop: TurnStop,
    pub usage: Usage,
    /// The turn yielded to a user message before the model chose to end it:
    /// `stop` is `Completed` (nothing failed), but the model never saw the
    /// results of its last step, so what it was shown is not yet answered —
    /// or ignored.
    pub preempted: bool,
}

impl TurnEnd {
    fn new(stop: TurnStop, usage: Usage) -> Self {
        Self {
            stop,
            usage,
            preempted: false,
        }
    }
}

/// Run one turn loop. `start_turn` claims `agent.turn_lock` before spawning
/// this and holds it across the task and its post-block, so a turn always has
/// the agent to itself. `turn_id` is minted by the caller: the supervisor needs
/// it to emit the matching `TurnEnded` — every exit returns the stop + usage
/// and the supervisor emits the event itself, AFTER the cancel token is
/// cleared (an observer reacting to `TurnEnded` must never see the agent
/// still "running"), which also covers this task dying mid-turn.
pub(crate) async fn run_turn(
    session: Arc<Session>,
    agent: Arc<Agent>,
    cancel: CancellationToken,
    turn_id: TurnId,
    admission: Option<String>,
) -> TurnEnd {
    // `start_turn` holds `agent.turn_lock` for the whole call — a bare
    // `run_turn` would race that turn's cleanup, so fail loudly in debug.
    debug_assert!(agent.is_running());

    log::info!(
        "turn start: session={} agent={} turn={}",
        session.id,
        agent.id(),
        turn_id
    );
    crate::telemetry::turn_started(&agent);
    if let Some(admission) = admission.as_deref() {
        agent.mark_admission_progressed(admission, &turn_id);
    }
    // Only this turn's own end at `agents.max_turns` or spin guard may say so in its report.
    let _ = agent.take_step_capped();
    let _ = agent.take_spin_stopped();
    if cancel.is_cancelled() {
        session.events.emit(Event::TurnStarted {
            agent: agent.id(),
            turn: turn_id,
        });
        session.emit_session_status();
        return TurnEnd::new(
            lifecycle::handle_interrupted(&session, &agent),
            Usage::default(),
        );
    }
    let turn_start_hook = session
        .plugins
        .run_hooks(&pled_harness_plugin::HookEvent::TurnStart);
    tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            session.events.emit(Event::TurnStarted {
                agent: agent.id(),
                turn: turn_id,
            });
            session.emit_session_status();
            return TurnEnd::new(
                lifecycle::handle_interrupted(&session, &agent),
                Usage::default(),
            );
        }
        _ = turn_start_hook => {}
    }

    // `session_start` fires lazily on the first turn: the session-open path
    // lives in core/open.rs, so this is the closest owned seam. Deduped per
    // session id inside the hooks module.
    if agent.id().is_main() {
        crate::hooks::session_start(&session, &agent);
    }

    if !agent.stop_requested() {
        agent.clear_error();
        agent.set_status(AgentStatus::Thinking, Some("thinking".to_string()));
    }
    session.events.emit(Event::TurnStarted {
        agent: agent.id(),
        turn: turn_id.clone(),
    });
    session.emit_session_status();
    if !agent.stop_requested() {
        session.events.emit(Event::AgentUpdated(agent.info()));
    }

    let meta = session.meta();
    // The user speaking again ends a pause the failed sidekick caused.
    if agent.id().is_main() && admission.is_some() {
        crate::fusion::note(&session, crate::fusion::rules::Signal::UserTurn);
    }

    let mut turn_usage = Usage::default();
    // The implementer half's own spend. `turn_usage` carries both halves
    // (that is what the user is billed and what `TurnEnded` reports); the
    // fusion trace needs the split, so the two are accumulated apart.
    let mut implementer_usage = Usage::default();
    // Fusion is a property of the turn, resolved once here: `Off` runs the
    // pre-fusion path untouched, `Pending` runs the planner on the first
    // iteration and then becomes `Planned` or `Degraded` for good.
    let mut phase = crate::fusion::start_phase(&session, &agent);
    let mut preempted = false;
    // Saved usage resets (`crate::codex_resets`): the turn start checks for a credit that
    // is about to expire once, and a usage-limit 429 gets one redeem per request.
    let mut swept_at_start = false;
    let mut recovery = request::Recovery::default();
    let mut turn_opened = false;
    let mut stop_continuations: u32 = 0;
    let mut first_step_of_user_turn = admission.is_some();

    loop {
        if cancel.is_cancelled() {
            return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
        }
        if agent.id().is_main()
            && let Some(limit_msg) = session.check_limits()
        {
            session.emit_notice(&agent, pled_harness_types::ToastLevel::Warn, limit_msg);
            break;
        }

        // Fold queued injections into history BEFORE building the request: a
        // turn started by an injection (e.g. `AgentFinished` re-driving the
        // parent) must see it in the first call — otherwise the provider gets
        // a stale (or even empty) message list and the injection only lands
        // after a wasted round-trip.
        match drain_injections(&session, &agent, admission.as_deref(), false).await {
            Ok(DrainOutcome::DeferredAdmission) => break,
            Ok(DrainOutcome::Idle | DrainOutcome::Continue) => {}
            Err(error) => {
                return TurnEnd::new(
                    lifecycle::finish_failed_turn(&session, &agent, error.to_string()),
                    turn_usage,
                );
            }
        }
        // The turn boundary is an economy moment (free cuts when the cache did not
        // outlive the gap): decided before the first request (and before the frozen
        // prompt, which a compaction renews).
        if !std::mem::replace(&mut turn_opened, true) {
            let route = phase.model(&agent.info().model);
            // The economy and the cache evidence are keyed by the route that answers (a
            // fallback's), as every request and response of the turn records them: a
            // turn judged on another key looks cold, and rewrites a warm prefix.
            let served = match session.resolve_model(&route).await {
                Ok(provider) => answering_route(provider.as_ref(), &route),
                // The request below fails the turn on it.
                Err(_) => route,
            };
            crate::economy::at_turn_start(&session, &agent, &served, &cancel).await;
            if cancel.is_cancelled() {
                return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
            }
        }
        // The dynamic prompt's inputs, read once per agent and kept until the history is
        // rewritten: a change in the plan, the mode or the date does not touch the cached
        // prefix, it reaches the model as a `<state_update>` after the last message.
        let frozen = system::frozen_prompt(&session, &agent, &meta.cwd).await;
        // Read once and used for the request's schemas, the prompt's tool-dependent
        // sections and the lazy-tool unwrap of the calls, so they cannot disagree.
        let offered = session.offered_tools(&agent);
        let tools_def = offered.definitions();
        let bash = tools_def.iter().any(|tool| tool.name == "bash");
        crate::state_update::sync(&session, &agent, &frozen, bash).await;
        // Rendered per request against the provider it goes to: the subagent role
        // names tools as that provider sends them on the wire, and the planner
        // and the implementer may sit on different providers.
        let render_dynamic =
            |tools: &[pled_harness_types::ToolDefinition],
             provider: &dyn pled_harness_provider::Provider| {
                system::render_dynamic(&session, &agent, &frozen, tools, provider)
            };
        let system_static =
            crate::prompt::system_static(session.profile_pin(&agent).prompt).to_string();
        // The fusion seam. Inside the loop, after the injection drain and
        // before the request is built: the planner must see the same history
        // and the same environment block the implementer is about to see, and
        // the plan must land in history before the first implementer request
        // so it is part of the conversation, not a retroactive annotation.
        if let Some(routes) = phase.take_pending() {
            crate::fusion::begin_trace(&agent, &routes);
            match crate::fusion::run_planner(
                &session,
                &agent,
                &cancel,
                &routes,
                &system_static,
                |provider| {
                    render_dynamic(&crate::fusion::planner_tool_definitions(&agent), provider)
                },
            )
            .await
            {
                crate::fusion::PlanOutcome::Planned(artifact) => {
                    // Each call is already settled. The trace carries the sum.
                    turn_usage += artifact.usage;
                    crate::fusion::record_planner_usage(&agent, artifact.usage);
                    if let Err(error) =
                        crate::fusion::commit_plan(&session, &agent, &artifact).await
                    {
                        return TurnEnd::new(
                            lifecycle::finish_failed_turn(&session, &agent, error.to_string()),
                            turn_usage,
                        );
                    }
                    let implementing = crate::fusion::implementer_activity(&routes.implementer);
                    phase = crate::fusion::Phase::Planned(routes);
                    agent.set_status(AgentStatus::Thinking, Some(implementing));
                    session.events.emit(Event::AgentUpdated(agent.info()));
                }
                crate::fusion::PlanOutcome::Skipped { reason, usage } => {
                    // Nothing was written: the plan is the first thing this
                    // module persists, so a failed planner leaves history as
                    // the user left it and the turn below is the ordinary one.
                    // What it did spend is still the user's money.
                    turn_usage += usage;
                    log::warn!(
                        "fusion planner skipped, running the turn on {}: {reason}",
                        agent.info().model
                    );
                    crate::fusion::mark_planner_failed(&agent, usage);
                    // The planner may have labelled the agent before failing;
                    // the turn that follows is an ordinary one and must look
                    // like it.
                    agent.set_status(AgentStatus::Thinking, Some("thinking".to_string()));
                    session.events.emit(Event::AgentUpdated(agent.info()));
                }
            }
            if cancel.is_cancelled() {
                return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
            }
        }

        let agent_info = agent.info();
        // The model this request goes to. `Off` and `Degraded` both resolve to
        // the agent's own route, which is what makes the no-fusion path
        // byte-for-byte what it was.
        let model_route = phase.model(&agent_info.model);

        // Re-check the ZDR flag at the resolve point: `SetZdr`/`SetModel`/
        // `SetModelFlag` guards cover the request path, but a turn re-driven
        // by injections or `continue_agent` reaches here without them.
        let provider = match session.resolve_model(&model_route).await {
            Ok(p) => p,
            Err(e) => {
                crate::telemetry::provider_error(&e);
                return TurnEnd::new(
                    lifecycle::finish_failed_turn(
                        &session,
                        &agent,
                        crate::fusion::failure_message(&phase, &e.to_string()),
                    ),
                    turn_usage,
                );
            }
        };

        crate::telemetry::request_resolved(&agent, provider.as_ref(), &model_route.model);

        if !std::mem::replace(&mut swept_at_start, true) {
            crate::codex_resets::maybe_sweep(&session, &agent, &provider);
        }

        if let Some(transport) = provider.loop_transport() {
            let native_web_search_tool = (!session.zdr_active()
                && offered.get("websearch").is_some()
                && external::native_web_search_configured(
                    &session.config.transports,
                    transport.id(),
                ))
            .then(|| transport.native_web_search_tool())
            .flatten();
            let tools_def = if native_web_search_tool.is_some() {
                offered.without("websearch").definitions()
            } else {
                tools_def
            };
            let system_dynamic = render_dynamic(&tools_def, provider.as_ref());
            return external::run_external_turn(
                session,
                agent,
                cancel,
                turn_id,
                admission,
                provider,
                transport,
                model_route,
                agent_info.effort,
                system_static,
                system_dynamic,
                tools_def,
                native_web_search_tool,
                turn_usage,
            )
            .await;
        }
        let system_dynamic = render_dynamic(&tools_def, provider.as_ref());
        if agent.take_pending_external_route().is_some() {
            agent.reset_external_session(&session).await;
        }
        let is_fresh_user_turn = std::mem::take(&mut first_step_of_user_turn);
        let (effective_effort, committed_effort) = crate::auto_effort::prepare_step_effort(
            &session,
            &agent,
            &cancel,
            &provider,
            &model_route,
            is_fresh_user_turn,
        )
        .await;
        // From here on the provider has seen every message in it: none is rewritten
        // until the next compaction (`History::withdraw`, the wire order in `for_model`).
        let history_msgs = agent
            .history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .for_request();
        agent.set_last_sent_effort(committed_effort);
        // What the provider caches from here on: the idle keep-warm re-sends it.
        let served_route = answering_route(provider.as_ref(), &model_route);
        // Both read the economy's state as of the previous request: before `note_request`.
        let cache_breakpoints =
            crate::economy::cache_milestones(&session, &agent, &served_route, &history_msgs);
        let history_cut_at =
            crate::economy::mid_edit_point(&session, &agent, &served_route, &history_msgs);
        let req = pled_harness_provider::CompletionRequest {
            cache_breakpoints,
            history_cut_at,
            model: model_route.model.clone(),
            system_static,
            system_dynamic,
            messages: history_msgs,
            tools: tools_def,
            effort: Some(effective_effort),
            max_output_tokens: None,
            cache_key: Some(thread_cache_key(&session.id, &agent.id())),
            wait_observer: provider_wait_observer(&session, &agent, &model_route.provider),
        };

        crate::idle_cache::note_request(&session, &agent, &served_route, &req);
        let request_started = tokio::time::Instant::now();
        let attempt = recovery
            .send(
                &session,
                &agent,
                &cancel,
                provider.as_ref(),
                &served_route,
                req,
            )
            .await;
        let observation = crate::measurements::Observation::reported(request_started.elapsed());
        // A refused, failed or cancelled stream may already have reported a bill.
        // Settle it here, before a retry or the turn supervisor loses the route.
        let observed_usage = agent.take_stream_usage();
        let reported = recovery
            .reported_model
            .take()
            .filter(|model| *model != served_route.model)
            .map(|model| pled_harness_types::ModelRoute::new(provider.id(), model));
        let billed_route = reported.as_ref().unwrap_or(&served_route);
        if !matches!(attempt, request::Attempt::Answered(_))
            && (!observed_usage.is_empty() || recovery.emitted)
        {
            session.fold_usage(
                &agent,
                &served_route,
                billed_route,
                observed_usage,
                true,
                observation,
            );
            turn_usage += observed_usage;
            implementer_usage += observed_usage;
            crate::fusion::record_implementer_usage(&agent, implementer_usage);
        }
        let outcome = match attempt {
            request::Attempt::Answered(out) => {
                recovery = request::Recovery::default();
                crate::codex_resets::maybe_sweep(&session, &agent, &provider);
                out
            }
            request::Attempt::Retry => continue,
            request::Attempt::Interrupted => {
                return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
            }
            request::Attempt::Failed(error) => {
                return TurnEnd::new(
                    lifecycle::finish_failed_turn(
                        &session,
                        &agent,
                        crate::fusion::failure_message(&phase, &error.to_string()),
                    ),
                    turn_usage,
                );
            }
        };

        let provider_usage = outcome.usage;
        agent.note_request_usage(&provider_usage);
        crate::economy::note_usage(&agent, &provider_usage);
        throughput::after_request(
            &session,
            &agent,
            &model_route,
            &provider,
            provider_usage.output_tokens,
            outcome.output_ms,
        );
        crate::cache_profile::observe_response(
            &session,
            &agent,
            &served_route,
            &provider_usage,
            request_started,
        );
        turn_usage += outcome.usage;
        implementer_usage += outcome.usage;
        crate::fusion::record_implementer_usage(&agent, implementer_usage);
        // The meter, the cache hit rate and the card's token counters follow every
        // step: a turn is minutes long and the clients read them while it runs.
        session.fold_usage(
            &agent,
            &served_route,
            billed_route,
            provider_usage,
            true,
            observation,
        );

        if outcome.interrupted {
            return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
        }

        let mut content_blocks = Vec::new();
        let unsigned_reasoning =
            !outcome.reasoning.is_empty() && outcome.reasoning_signature.is_none();
        if !outcome.reasoning.is_empty() || outcome.reasoning_signature.is_some() {
            content_blocks.push(ContentBlock::Reasoning {
                text: outcome.reasoning,
                signature: outcome.reasoning_signature,
            });
        }
        if !outcome.text.is_empty() {
            content_blocks.push(ContentBlock::Text {
                text: outcome.text.clone(),
            });
        }

        for call in &outcome.tool_calls {
            content_blocks.push(ContentBlock::ToolUse {
                id: call.call_id.clone(),
                name: call.name.clone(),
                input: call.input.clone(),
            });
        }

        let mut assistant = Message::new(Role::Assistant, content_blocks);
        if unsigned_reasoning {
            assistant.meta.reasoning_route = Some(Box::new(served_route));
        }
        if let Err(error) = outcome
            .items
            .persist(
                &session,
                &agent,
                assistant,
                outcome.text_cells,
                outcome.tool_calls.iter().filter_map(|call| call.item_seq),
            )
            .await
        {
            return TurnEnd::new(
                lifecycle::finish_failed_turn(&session, &agent, error.to_string()),
                turn_usage,
            );
        }

        let on_message_event = pled_harness_plugin::HookEvent::OnMessage {
            role: "assistant".to_string(),
            text: outcome.text.clone(),
        };
        let on_message_hook = session.plugins.run_hooks(&on_message_event);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
            }
            _ = on_message_hook => {}
        }

        crate::naming::maybe_spawn_title(
            &session,
            &agent,
            &provider,
            &model_route.model,
            &outcome.text,
        );

        if outcome.tool_calls.is_empty() {
            // The final step of the turn is a step too: the history is closed (no tool
            // call waits for a result), and the next request must not overflow.
            post_step::compact_if_due(&session, &agent, provider.id(), &model_route.model, &cancel)
                .await;
            if cancel.is_cancelled() {
                return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
            }
            match drain_injections(&session, &agent, admission.as_deref(), true).await {
                Ok(DrainOutcome::DeferredAdmission) => break,
                // The model chose to stop: an open plan or stop hook may keep it going.
                Ok(DrainOutcome::Idle) => {
                    if crate::plan_reminder::remind(&session, &agent).await {
                        continue;
                    }
                    if agent.id().is_main()
                        && !agent.stop_requested()
                        && !cancel.is_cancelled()
                        && crate::hooks::continue_after_stop(
                            &session,
                            &agent,
                            &outcome.text,
                            "completed",
                            &mut stop_continuations,
                            &cancel,
                        )
                        .await
                    {
                        if cancel.is_cancelled() {
                            return TurnEnd::new(
                                lifecycle::handle_interrupted(&session, &agent),
                                turn_usage,
                            );
                        }
                        continue;
                    }
                    break;
                }
                Ok(DrainOutcome::Continue) => continue,
                Err(error) => {
                    return TurnEnd::new(
                        lifecycle::finish_failed_turn(&session, &agent, error.to_string()),
                        turn_usage,
                    );
                }
            }
        }

        let ran_plan = outcome.tool_calls.iter().any(|call| {
            offered.call_name(&call.name, &call.input) == pled_harness_tools::builtin::plan::NAME
        });
        let tool_interrupted =
            tools::execute_tool_calls(&session, &agent, &cancel, outcome.tool_calls).await;
        if ran_plan {
            // The `plan` result showed the plan as it now stands: no update owed.
            let version = session
                .plan
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .version;
            agent.note_plan_seen(version);
        }
        if tool_interrupted || cancel.is_cancelled() {
            return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
        }

        // End the turn if the model ignored repeated wait/poll refusals while live
        // work can wake it, or kept spinning on no-op or identical calls.
        if let Some(stop) = tools::turn_guard_stop(&session, &agent) {
            match stop {
                tools::TurnGuardStop::SleepForWake => {
                    log::info!(
                        "ending turn: repeated status polls, sleeps, or filler commands refused; \
                         agent sleeps until woken: session={} agent={}",
                        session.id,
                        agent.id()
                    );
                }
                tools::TurnGuardStop::StopSpin => {
                    log::warn!(
                        "ending turn: repeated no-op or identical tool calls without progress: \
                         session={} agent={}",
                        session.id,
                        agent.id()
                    );
                    session.emit_notice(
                        &agent,
                        pled_harness_types::ToastLevel::Warn,
                        "Stopped: repeated no-op or identical tool calls without progress"
                            .to_string(),
                    );
                    agent.mark_spin_stopped();
                }
            }
            break;
        }

        match drain_injections(&session, &agent, admission.as_deref(), true).await {
            // The user's message takes over before the model has seen the
            // results of this step: the turn ends, but not on its own terms.
            Ok(DrainOutcome::DeferredAdmission) => {
                preempted = true;
                break;
            }
            Ok(DrainOutcome::Idle | DrainOutcome::Continue) => {}
            Err(error) => {
                return TurnEnd::new(
                    lifecycle::finish_failed_turn(&session, &agent, error.to_string()),
                    turn_usage,
                );
            }
        }

        post_step::compact_if_due(&session, &agent, provider.id(), &model_route.model, &cancel)
            .await;
        if cancel.is_cancelled() {
            return TurnEnd::new(lifecycle::handle_interrupted(&session, &agent), turn_usage);
        }

        // The only stop a subagent caught in a tool loop has: past
        // `agents.max_turns` steps its turn ends like a completed one, and the
        // report it ends with says why (`lifecycle`).
        let max_turns = session.config.agents.max_turns;
        if !agent.id().is_main() && agent.count_step() >= max_turns {
            log::warn!(
                "subagent reached agents.max_turns ({max_turns}): session={} agent={}",
                session.id,
                agent.id()
            );
            session.emit_notice(
                &agent,
                pled_harness_types::ToastLevel::Warn,
                format!("Subagent stopped: reached the maximum turns limit ({max_turns})"),
            );
            agent.mark_step_capped();
            break;
        }
    }

    // The turn finished on the implementer: the trace can say so. A turn that
    // broke out early (deferred admission) leaves the phase where it stopped,
    // which is the truth about what the client was shown.
    if phase.planned() {
        crate::fusion::complete_trace(&agent, implementer_usage);
    }

    agent.clear_error();
    // A subagent's terminal status is not this loop's to publish: the
    // post-block first decides whether the agent owes another turn (a message
    // or an admission that landed on the last step) and stamps `Finished`
    // only when it does not — a `Finished` published here would flash on the
    // card, and as a finished toast, for an agent that is about to go on.
    if agent.id().is_main() {
        agent.set_status(AgentStatus::Idle, None);
        session.events.emit(Event::AgentUpdated(agent.info()));
    }

    TurnEnd {
        stop: TurnStop::Completed,
        usage: turn_usage,
        preempted,
    }
}

/// The route a request for `route` is answered on: `provider` may be a fallback of the one
/// named, and the economy's and the cache's state of the turn is kept under this one.
pub(crate) fn answering_route(
    provider: &dyn pled_harness_provider::Provider,
    route: &pled_harness_types::ModelRoute,
) -> pled_harness_types::ModelRoute {
    pled_harness_types::ModelRoute::new(provider.id(), route.model.clone())
}

/// Relays the provider's waits for this agent's request (retry backoff, a full
/// account queue) to clients as transient `ProviderWait` events, so a turn that
/// is waiting says why instead of looking like a model that thinks. The
/// provider's one-off notices (an effort level the endpoint rejected) land in
/// the agent's transcript; the observer holds both weakly, because a request
/// copy may outlive the turn inside session-owned state.
/// Stable conversation-thread key for provider routing and prompt-cache affinity.
/// Includes the agent id so subagents do not collide with the main agent or each other.
pub(crate) fn thread_cache_key(
    session_id: &pled_harness_types::SessionId,
    agent_id: &pled_harness_types::AgentId,
) -> String {
    format!("{session_id}:{agent_id}")
}

fn provider_wait_observer(
    session: &Arc<Session>,
    agent: &Arc<Agent>,
    provider_id: &str,
) -> pled_harness_provider::WaitObserver {
    let events = session.events.clone();
    let rate_events = session.events.clone();
    let provider_id = provider_id.to_string();
    let agent_id = agent.id();
    let (weak_session, weak_agent) = (Arc::downgrade(session), Arc::downgrade(agent));
    pled_harness_provider::WaitObserver::with_rate_limits(
        move |wait| {
            events.emit(Event::ProviderWait {
                agent: agent_id.clone(),
                wait,
            });
        },
        move |text| {
            if let (Some(session), Some(agent)) = (weak_session.upgrade(), weak_agent.upgrade()) {
                session.emit_notice(&agent, pled_harness_types::ToastLevel::Warn, text);
            }
        },
        move |windows| {
            crate::codex_resets::note_windows(&provider_id, &windows);
            rate_events.emit(crate::limits::rate_limit_event(
                provider_id.clone(),
                windows,
            ));
        },
    )
}

pub(crate) fn compaction_input_tokens(
    last_input_tokens: Option<u64>,
    estimated_tokens: u32,
) -> u32 {
    last_input_tokens
        .map(|tokens| tokens.min(u32::MAX as u64) as u32)
        .unwrap_or(estimated_tokens)
}

pub(crate) async fn persist_history_message(
    session: &Session,
    agent: &Agent,
    message: Message,
) -> Result<u64, CoreError> {
    let reservation = agent
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .reserve(message);
    if let Err(error) = session
        .append_agent_message(agent, reservation.seq(), reservation.message())
        .await
    {
        agent
            .history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .rollback_reserved(&reservation);
        return Err(error);
    }
    agent
        .history
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .commit_reserved(&reservation);
    Ok(reservation.seq())
}

#[cfg(test)]
#[path = "turn/overflow_tests.rs"]
mod overflow_tests;

#[cfg(test)]
#[path = "turn/step_tests.rs"]
mod step_tests;
