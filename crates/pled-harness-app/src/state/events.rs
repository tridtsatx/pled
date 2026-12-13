//! Folding daemon events into transcript, rail, panel, and toasts.

use std::time::Instant;

use pled_harness_i18n::t;
use pled_harness_types::{AgentId, Event, PermissionDecision, ToastLevel, TranscriptKind};

use crate::state::notices::{AlertKind, turn_alert};
use crate::state::session::TurnEndMatch;
use crate::state::stats::CellStats;
use crate::state::transcript::{CellKind, PermExplain, Transcript, TranscriptRender};
use crate::state::wait::PendingWait;
use crate::state::{ClientState, EventHooks, PanelTarget};

#[cfg(test)]
#[path = "events_tests.rs"]
mod events_tests;

/// Test-only shorthand for [`apply_event_with`] with no-op hooks.
#[cfg(test)]
pub(crate) fn apply_event<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    seq: u64,
    event: Event,
    now: Instant,
) -> bool {
    apply_event_with(state, seq, event, now, &mut ())
}

impl<T: TranscriptRender, D> ClientState<T, D> {
    pub(crate) fn apply_memory_status(
        &mut self,
        status: Box<pled_harness_types::MemoryStatus>,
    ) -> bool {
        if status.cwd != self.cwd()
            || self
                .memory_status
                .as_ref()
                .is_some_and(|seen| seen.cwd == status.cwd && seen.revision > status.revision)
        {
            return false;
        }
        self.memory_status = Some(status);
        true
    }
}

/// Fold one event into the state using frontend-specific `hooks`.
pub fn apply_event_with<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    seq: u64,
    event: Event,
    now: Instant,
    hooks: &mut impl EventHooks,
) -> bool {
    let mut visible = true;
    match event {
        Event::SessionUpdated(meta) => {
            // Only what this session changed moves the global defaults; a
            // title touch or another session's update writes nothing. The
            // write itself is the event loop's, off the UI thread.
            if let Some(old) = state.meta.as_ref() {
                let mut delta = crate::state::PrefsDelta::between(old, &meta);
                // The daemon accepted a route switch: both ends are recent.
                // Recorded here, not on the request, so a refused switch never
                // lands in prefs.
                if delta.model.is_some() {
                    let old = old.model.to_string();
                    state.push_recent_model(&old);
                    state.push_recent_model(&meta.model.to_string());
                    delta.recent_models = Some(state.recent_models.clone());
                }
                state.pending_prefs.merge(delta);
            }
            let header = crate::state::transcript::HeaderInfo {
                version: state.app_version.clone(),
                day: crate::state::transcript::day_index(pled_harness_types::time::now_ms()),
                mascot: state.mascot,
                truecolor: state.truecolor,
                place: crate::state::transcript::HeaderPlace::of(&meta),
            };
            state.transcript.set_header(header);
            state.meta = Some(meta);
        }
        Event::TurnStarted { agent, turn } => {
            if agent.is_main() {
                state.provider_wait = None;
                if state.session.observe_turn_started_for(Some(&turn)) {
                    state.turn_started_at = Some(now);
                    state
                        .throughput
                        .bind(state.session.meta.as_ref().map(|m| &m.id));
                    state.throughput.turn_started();
                    state.rail.update_idle(true, now);
                }
            } else {
                state.rail.begin_agent_turn(&agent, &turn);
            }
        }
        Event::TurnEnded {
            agent,
            turn,
            usage,
            stop,
        } => {
            let turn_match = if agent.is_main() {
                state.session.observe_turn_end(&turn)
            } else {
                state.rail.finish_agent_turn(
                    &agent,
                    &turn,
                    &stop,
                    pled_harness_types::time::now_ms(),
                )
            };
            if let pled_harness_types::TurnStop::Failed { message } = &stop {
                state.push_toast(
                    ToastLevel::Error,
                    t!("app-events-turn-failed"),
                    Some(message.clone()),
                    now,
                );
            }
            if turn_match != TurnEndMatch::Stale {
                if agent.is_main() {
                    state.provider_wait = None;
                    let started = state.session.take_turn_started_for(&turn);
                    let elapsed =
                        started.map(|t| now.saturating_duration_since(t).as_millis() as u64);
                    if let Some(body) =
                        turn_alert(&stop, elapsed, state.config.ui.notify_after_secs)
                    {
                        hooks.on_alert(AlertKind::TurnEnded, &body);
                    }
                    state.transcript.flush_stream();
                    // Any tool of the turn (a shell command too) may have
                    // written files.
                    state.file_index.turn_ended();
                    let duration_ms =
                        elapsed.unwrap_or_else(|| turn_start_fallback_ms(&state.transcript));
                    if matches!(stop, pled_harness_types::TurnStop::Interrupted) {
                        let stopped = CellStats::Stopped(duration_ms);
                        if !attach_turn_stats_in_current_turn(&mut state.transcript, stopped) {
                            state.push_notice_with_level(ToastLevel::Info, stopped.render());
                        }
                    } else if let Some(ref u) = usage
                        && u.output_tokens > 0
                    {
                        let stats = CellStats::completed(duration_ms, state.throughput.turn_tps());
                        attach_turn_stats(&mut state.transcript, stats);
                    }
                    state.turn_started_at = None;
                } else {
                    let focused = hooks.focused_panel_target();
                    if let Some(transcript) = transcript_for_agent(state, &agent, focused) {
                        transcript.flush_stream();
                        if let Some(ref u) = usage
                            && u.output_tokens > 0
                        {
                            let last_ts = transcript
                                .cells
                                .iter()
                                .rev()
                                .find_map(|c| {
                                    if matches!(
                                        c.kind,
                                        CellKind::Item(TranscriptKind::Assistant { .. })
                                    ) {
                                        Some(c.ts_ms)
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(0);
                            let duration_ms =
                                pled_harness_types::time::now_ms().saturating_sub(last_ts);
                            attach_turn_stats(transcript, CellStats::completed(duration_ms, None));
                        }
                    }
                }
            }
        }
        Event::ItemAdded(item) => {
            let is_tool_call = matches!(item.kind, TranscriptKind::ToolCall { .. });
            if let TranscriptKind::ToolCall { name, title, .. } = &item.kind {
                let input = crate::state::files::title_input(name, title);
                state.files.observe_tool_item(name, &input, item.ts_ms);
            }
            let agent = item.agent.clone();
            let focused = hooks.focused_panel_target();
            if let Some(transcript) = transcript_for_agent(state, &agent, focused) {
                transcript.upsert(item, now);
            } else {
                // Tool calls feed the files list (the Files level and the hub's
                // totals, both menus); everything else is off screen.
                visible = is_tool_call && hooks.files_menu_open();
            }
        }
        Event::ToolOutput {
            agent,
            item_seq,
            text,
        } => {
            // The cell grows while the process runs. `push_tool_output` refuses
            // anything that is not a running tool row, so a chunk that arrives
            // after the call finished is dropped rather than appended to a
            // result the model has already read. Item seqs are per agent, so
            // the chunk only goes to its own agent's transcript.
            let focused = hooks.focused_panel_target();
            if let Some(transcript) = transcript_for_agent(state, &agent, focused) {
                transcript.push_tool_output(item_seq, &text);
                state.dirty = true;
            } else {
                visible = false;
            }
        }
        Event::ItemUpdated(item) => {
            let is_diff = matches!(item.kind, TranscriptKind::ToolCall { diff: Some(_), .. });
            // The finished call's `DiffStat` lands here — fold it into the
            // row `ItemAdded` created (§5.5's `+A −R` column).
            if let TranscriptKind::ToolCall {
                name,
                title,
                call_id,
                diff: Some(diff),
                ..
            } = &item.kind
            {
                let input = crate::state::files::title_input(name, title);
                state
                    .files
                    .apply_diff(name, &input, call_id, *diff, item.ts_ms);
            }
            let agent = item.agent.clone();
            let focused = hooks.focused_panel_target();
            if let Some(transcript) = transcript_for_agent(state, &agent, focused) {
                transcript.upsert(item, now);
            } else {
                // A diff stat moves the files list; anything else is off screen.
                visible = is_diff && hooks.files_menu_open();
            }
        }
        Event::TextDelta {
            agent,
            item_seq,
            text,
        } => {
            note_main_delta(state, &agent, &text, now);
            let focused = hooks.focused_panel_target();
            if let Some(transcript) = transcript_for_agent(state, &agent, focused) {
                transcript.push_delta(item_seq, &text, false, now);
            } else {
                visible = false;
            }
        }
        Event::ReasoningDelta {
            agent,
            item_seq,
            text,
        } => {
            note_main_delta(state, &agent, &text, now);
            let focused = hooks.focused_panel_target();
            if let Some(transcript) = transcript_for_agent(state, &agent, focused) {
                transcript.push_delta(item_seq, &text, true, now);
            } else {
                visible = false;
            }
        }
        Event::PermissionRequested(req) => {
            let body = t!("app-events-permission-needed", title = &req.title);
            hooks.on_alert(AlertKind::Permission, &body);
            let ts_ms = req.created_at_ms;
            // The daemon also records the request as a transcript item — the
            // upsert keys on the permission id so both land on one prompt.
            state.transcript.upsert_permission(req, ts_ms, seq);
        }
        Event::PermissionResolved {
            permission,
            decision,
            reason,
        } => {
            // Through the transcript, which keeps its count of waiting
            // prompts in step.
            state
                .transcript
                .resolve_permission(&permission, |req| match decision {
                    PermissionDecision::AllowOnce => (
                        ToastLevel::Success,
                        t!("app-events-permission-allowed", title = &req.title),
                    ),
                    PermissionDecision::AllowSession => (
                        ToastLevel::Success,
                        t!("app-events-permission-allowed-session", title = &req.title),
                    ),
                    PermissionDecision::AllowProject => (
                        ToastLevel::Success,
                        t!("app-events-permission-allowed-project", title = &req.title),
                    ),
                    PermissionDecision::Deny => (
                        ToastLevel::Warn,
                        // The title stays so the row still says what was
                        // denied; the reason explains who/what denied it
                        // ("interrupted", a client note, …).
                        match &reason {
                            Some(reason) => t!(
                                "app-events-permission-denied-reason",
                                title = &req.title,
                                reason = reason
                            ),
                            None => t!("app-events-permission-denied", title = &req.title),
                        },
                    ),
                });
        }
        Event::PermissionExplained {
            permission,
            text,
            level,
        } => {
            // The answer folds into the still-pending prompt itself: the
            // request stays answerable underneath it, and a re-asked `e`
            // replaces the text instead of stacking another paragraph. Both
            // transcripts are tried — a followed subagent's request also sits
            // in the panel's copy.
            let explain = PermExplain::Done {
                text: text.clone(),
                level,
            };
            let landed = state.transcript.set_perm_explain(&permission, &explain)
                | state
                    .panel
                    .agent_transcript
                    .set_perm_explain(&permission, &explain);
            if !landed {
                // The request was answered before the aux call finished, so
                // no prompt is left to carry the result — land it as a notice
                // rather than dropping the answer silently. A `None` level is
                // the daemon's honest-failure text, which already says what
                // it is; a rating gets the `explain · <level>:` prefix the
                // prompt would have shown.
                let text = match level {
                    Some(lv) => t!(
                        "app-events-explain-notice",
                        level = crate::state::transcript::explain_level_name(lv),
                        text = text
                    ),
                    None => text,
                };
                // It answers the user's `e`, so it scrolls into view like
                // every other notice.
                state.push_notice_with_level(ToastLevel::Info, text);
            }
        }
        Event::PlanUpdated(plan) => {
            state.rail.plan = plan;
        }
        Event::AgentAdded(info) => {
            state.rail.upsert_agent(info);
        }
        Event::AgentUpdated(info) => {
            visible = agent_update_visible(state, &info, hooks);
            // Following a subagent stops when that subagent stops. No toast here:
            // `observe_background_completion` already puts the finished agent in
            // the transcript, and saying it twice was noise.
            if !info.status.is_live() {
                hooks.on_agent_finished(&info.id);
            }
            if !info.id.is_main() && !info.status.is_live() {
                state
                    .rail
                    .mark_agent_terminal(&info.id, pled_harness_types::time::now_ms());
            }
            state.rail.upsert_agent(info);
        }
        Event::TaskAdded(info) => {
            state.transcript.apply_task_update(&info);
            state.rail.upsert_task(info);
        }
        Event::TaskUpdated(info) => {
            // The transcript line from `observe_background_completion` is the
            // single report; a toast on top of it was the same text twice.
            // The tool row that started the task reports its end too.
            state.transcript.apply_task_update(&info);
            state.rail.upsert_task(info);
        }
        Event::QuestionAsked(question) => {
            let body = t!("app-events-question-needed", question = &question.question);
            hooks.on_alert(AlertKind::Question, &body);
            // The turn is blocked on this, so it takes the keyboard
            // immediately. It joins the queue — an ask that was already
            // waiting is never thrown away for the new one.
            if state.questions.push(question) {
                hooks.on_questions_active(true);
            }
            state.dirty = true;
        }
        Event::QuestionResolved { question, answer } => {
            // Answered here or on another client — either way it leaves the
            // queue. The picker stays up while more questions wait.
            state.questions.resolve(&question);
            if state.questions.is_empty() {
                hooks.on_questions_active(false);
            }
            let _ = answer;
            state.dirty = true;
        }
        Event::CronUpdated(job) => {
            state.rail.upsert_cron_job(job);
            state.dirty = true;
        }
        Event::CronRemoved(id) => {
            state.rail.remove_cron_job(&id);
            state.dirty = true;
        }
        Event::MonitorUpdated(info) => {
            state.rail.upsert_monitor(info);
            state.dirty = true;
        }
        Event::UsageUpdated(usage) => {
            visible = state.rail.usage != usage;
            state.rail.usage = usage;
        }
        Event::Toast {
            level,
            title,
            detail,
        } => {
            state.push_toast(level, title, detail, now);
        }
        Event::DaemonShuttingDown => {
            state.connection = crate::state::Connection::Disconnected {
                reason: t!("app-events-daemon-shutting-down"),
            };
        }
        Event::PluginToast { plugin, text } => {
            state.push_toast(
                pled_harness_types::ToastLevel::Info,
                text,
                Some(plugin),
                now,
            );
        }
        Event::PluginStatus { plugin, text } => {
            if text.is_empty() {
                state.plugin_status = None;
            } else {
                state.plugin_status = Some((plugin, text));
            }
        }
        Event::LoginProgress { provider, stage } => {
            state.apply_login_progress_with(provider, stage, now, hooks);
        }
        Event::AuthUpdated(info) => {
            if let Some(pos) = state.auth_providers.iter().position(|p| p.id == info.id) {
                state.auth_providers[pos] = info;
            } else {
                state.auth_providers.push(info);
            }
            state.dirty = true;
        }
        Event::ModelsUpdated { models } => {
            // The daemon pushed a fresh catalog (a force-refresh or a
            // background refresh landing) — fold like a `Reply::Models`.
            state.models = models;
            state.lists.on_reply(crate::cache::ListKind::Models, true);
            crate::cache::write_after_reply(state, crate::cache::ListKind::Models);
            state.dirty = true;
        }
        Event::SessionStatus { session, status } => {
            state.apply_session_status(session, status);
        }
        Event::NoticeLockChanged {
            session,
            locked,
            held,
            dropped,
        } => {
            state.notice_lock.apply(session, locked, held, dropped);
        }
        Event::ContextCleared => apply_context_cleared(state, now, hooks),
        // Only the main agent's wait has a place on screen (the activity line).
        Event::ProviderWait { agent, wait } => {
            visible = agent.is_main();
            if visible {
                state.provider_wait =
                    wait.map(|w| PendingWait::received(w, pled_harness_types::time::now_ms()));
            }
        }
        Event::RequestThroughput {
            agent,
            output_tokens,
            stream_ms,
        } => {
            if agent.is_main() {
                state
                    .throughput
                    .bind(state.session.meta.as_ref().map(|m| &m.id));
                state.throughput.request_finished(output_tokens, stream_ms);
            }
            visible = false;
        }
        Event::TransportRateLimit { provider, windows } => {
            state.rate_limit_clock.note_received(&provider, now);
            if state.transport_rate_limits.contains_key(&provider)
                || state.transport_rate_limits.len()
                    < crate::state::MAX_TRANSPORT_RATE_LIMIT_PROVIDERS
            {
                state.transport_rate_limits.insert(provider, windows);
            }
            visible = false;
        }
        Event::TransportEvicted { .. } => {
            visible = false;
        }
        Event::NetworkStatus(status) => state.network_status = Some(status),
        Event::UpdateStatus(status) => state.apply_update_status(status),
        Event::RemoteStatus(status) => {
            state.apply_remote_status(status);
            visible = false;
        }
        Event::SandboxStatus(status) => state.sandbox_status = Some(status),
        Event::MemoryStatus(status) => visible = state.apply_memory_status(status),
        // The daemon dropped events for this client; the stream-continuity
        // logic that asks for a snapshot owns it, nothing to fold here.
        Event::Resync { .. } => visible = false,
    }
    let turn_active = state.turn_active;
    let idle_changed = state.rail.update_idle(turn_active, now);
    visible || idle_changed
}

/// Whether an `AgentUpdated` changes anything on screen. An identical row does
/// not. A changed one does when it is the main agent, when its status moves
/// (the live counts, the pulse and the slot status read it), when the panel or
/// the exchange view follows it, while an overlay that may list it is open (the
/// rail overlay, the Background level) — and otherwise only when its row was
/// on the rail last frame: a row scrolled off or folded into `and N more`
/// draws nothing new.
fn agent_update_visible<T: TranscriptRender, D>(
    state: &ClientState<T, D>,
    info: &pled_harness_types::AgentInfo,
    hooks: &impl EventHooks,
) -> bool {
    let Some(old) = state.rail.agent(&info.id) else {
        return true;
    };
    if old == info {
        return false;
    }
    if info.id.is_main() || old.status != info.status {
        return true;
    }
    if hooks.overlay_open() {
        return true;
    }
    if matches!(
        state.panel_agent_target_with(hooks.focused_panel_target()),
        Some(PanelTarget::Agent(id)) if id == info.id
    ) {
        return true;
    }
    state.rail.agent_row_drawn(&info.id)
}

/// The daemon reset the conversation (`/clear`, from this client or another):
/// drop everything drawn from it. Cron jobs, monitors and tasks are not
/// conversation and stay; so do the session's spend totals.
fn apply_context_cleared<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    now: Instant,
    hooks: &mut impl EventHooks,
) {
    state.drop_prompts_of_cleared_context(now);
    state.transcript.reset(Vec::new(), false);
    state.rail.plan = pled_harness_types::Plan::default();
    let main = state
        .rail
        .agents
        .iter()
        .filter(|agent| agent.id.is_main())
        .cloned()
        .collect();
    state.rail.replace_agents(main, None);
    // Read before the rows go: only a task the rail knew as finished closes.
    let finished_task_panel = matches!(
        &state.panel.target,
        Some(PanelTarget::Task(id))
            if state.rail.task(id).is_some_and(|task| task.status.is_terminal())
    );
    state.rail.drop_finished_tasks();
    state.files.forget_rows();
    state.rail.usage.context_tokens = 0;
    // A panel target `Agent` is always a subagent, and every subagent is gone.
    // The agent transcript goes whatever the panel shows: it may still hold a
    // subagent's stream from before the panel moved to a task or a diff.
    // A finished task's panel went with the task; a running one's stays.
    let target_gone = match &state.panel.target {
        Some(PanelTarget::Agent(_)) => true,
        Some(
            PanelTarget::Task(_)
            | PanelTarget::McpServer(_)
            | PanelTarget::FileDiff { .. }
            | PanelTarget::CommitDiff { .. },
        )
        | None => false,
    } || finished_task_panel;
    if target_gone {
        state.panel.target = None;
    }
    state.panel.drop_agent_transcript();
    hooks.on_context_cleared();
    state.dirty = true;
}

/// Where an agent's items, deltas and tool output land: the main agent's go to
/// the session transcript, the agent the panel shows — whatever holds the
/// keyboard meanwhile — to the panel's copy. Any other subagent's are dropped;
/// `LoadPanel` fetches its history when its panel opens.
fn transcript_for_agent<'a, T: TranscriptRender, D>(
    state: &'a mut ClientState<T, D>,
    agent: &AgentId,
    focused: Option<PanelTarget>,
) -> Option<&'a mut Transcript<T>> {
    if agent.is_main() {
        return Some(&mut state.session.transcript);
    }
    match state.panel_agent_target_with(focused) {
        Some(PanelTarget::Agent(id)) if id == *agent => {
            Some(state.session.panel.agent_transcript_for(agent))
        }
        Some(
            PanelTarget::Agent(_)
            | PanelTarget::Task(_)
            | PanelTarget::McpServer(_)
            | PanelTarget::FileDiff { .. }
            | PanelTarget::CommitDiff { .. },
        )
        | None => None,
    }
}

fn turn_start_fallback_ms<T: TranscriptRender>(transcript: &Transcript<T>) -> u64 {
    let start_ts = transcript
        .cells
        .iter()
        .rev()
        .find_map(|c| {
            if matches!(c.kind, CellKind::Item(TranscriptKind::User { .. })) {
                Some(c.ts_ms)
            } else {
                None
            }
        })
        .or_else(|| {
            transcript.cells.iter().rev().find_map(|c| {
                if matches!(c.kind, CellKind::Item(TranscriptKind::Assistant { .. })) {
                    Some(c.ts_ms)
                } else {
                    None
                }
            })
        })
        .unwrap_or(0);
    if start_ts == 0 {
        0
    } else {
        pled_harness_types::time::now_ms().saturating_sub(start_ts)
    }
}

/// Streamed main-agent text feeds the live speed estimate.
fn note_main_delta<T: TranscriptRender, D>(
    state: &mut ClientState<T, D>,
    agent: &AgentId,
    text: &str,
    now: Instant,
) {
    if agent.is_main() {
        state
            .throughput
            .bind(state.session.meta.as_ref().map(|m| &m.id));
        state.throughput.note_delta(text.chars().count(), now);
    }
}

fn attach_turn_stats_in_current_turn<T: TranscriptRender>(
    transcript: &mut Transcript<T>,
    stats: CellStats,
) -> bool {
    let last_user_idx = transcript
        .cells
        .iter()
        .rposition(|c| matches!(c.kind, CellKind::Item(TranscriptKind::User { .. })));
    let search_start = last_user_idx.map_or(0, |ix| ix + 1);
    if let Some(cell) = transcript
        .cells
        .iter_mut()
        .skip(search_start)
        .rev()
        .find(|c| matches!(c.kind, CellKind::Item(TranscriptKind::Assistant { .. })))
    {
        cell.stats = Some(stats);
        cell.version = cell.version.wrapping_add(1);
        true
    } else {
        false
    }
}

fn attach_turn_stats<T: TranscriptRender>(transcript: &mut Transcript<T>, stats: CellStats) {
    if let Some(cell) = transcript
        .cells
        .iter_mut()
        .rev()
        .find(|c| matches!(c.kind, CellKind::Item(TranscriptKind::Assistant { .. })))
    {
        cell.stats = Some(stats);
        cell.version = cell.version.wrapping_add(1);
    }
}
