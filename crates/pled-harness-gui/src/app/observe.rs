//! ClientEvent / Event / BgResponse dirty-flag observation and GUI cache mirroring.

use pled_harness_app::cache::ListKind;
use pled_harness_app::error_text::ErrorKind;
use pled_harness_app::state::PanelTarget;
use pled_harness_client::{ClientEvent, ClientEventContext};
use pled_harness_types::{AgentId, Config, Event, ModelInfo, ModelRoute, TurnStop};

use crate::overlays::sessions::SessionStatus;
use crate::widgets::format_error_text;

use super::hooks::GuiBg;
use super::{AppModel, AppUpdate};

/// Returns `true` when an error title/detail classifies as [`ErrorKind::ModelUnavailable`],
/// so the UI can offer a "Choose a model" action directly on the error card.
pub fn is_model_unavailable_error(title: &str, detail: Option<&str>) -> bool {
    let combined;
    let text = match detail.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => {
            let head = title.trim().trim_end_matches(':');
            if head.is_empty() {
                d
            } else {
                combined = format!("{head}: {d}");
                &combined
            }
        }
        None => title,
    };
    format_error_text(text).kind == ErrorKind::ModelUnavailable
}

/// Returns `true` when a model route's `provider` belongs to `auth_provider_id` (matching
/// exact ids and canonical provider aliases).
pub fn provider_matches_id(route_provider: &str, auth_provider_id: &str) -> bool {
    if route_provider.eq_ignore_ascii_case(auth_provider_id) {
        return true;
    }
    let route_norm = route_provider.to_ascii_lowercase();
    let auth_norm = auth_provider_id.to_ascii_lowercase();
    const ALIAS_GROUPS: &[&[&str]] = &[
        &["openai", "openai-api", "chatgpt", "codex"],
        &["opencode", "opencode-zen", "opencode_zen", "zen"],
        &["opencode-go", "opencodego"],
        &["moonshot", "kimi", "kimi-api", "moonshot-ai"],
        &["kimi-code", "kimi-coding", "kimi-for-coding"],
        &["zai", "z.ai", "zhipu", "glm"],
        &["zai-coding", "glm-coding", "zai-coding-plan"],
        &["gemini", "gemini-api", "google", "google-ai-studio"],
        &["openrouter", "open-router"],
        &["devin", "cognition"],
    ];
    ALIAS_GROUPS
        .iter()
        .any(|group| group.contains(&route_norm.as_str()) && group.contains(&auth_norm.as_str()))
}

/// Picks the initial model route when finishing first-run onboarding for `provider_id`.
pub fn pick_first_run_model(
    models: &[ModelInfo],
    provider_id: &str,
    config: &Config,
) -> Option<ModelRoute> {
    if let Some(default_route) = config.default_route()
        && provider_matches_id(&default_route.provider, provider_id)
    {
        return Some(default_route);
    }
    if let Some(info) = models
        .iter()
        .find(|m| provider_matches_id(&m.route.provider, provider_id))
    {
        return Some(info.route.clone());
    }
    if let Some(default_route) = config.default_route() {
        return Some(default_route);
    }
    models.first().map(|m| m.route.clone())
}

impl AppModel {
    pub(crate) fn observe_client_event_for_gui(
        &mut self,
        ev: &ClientEvent,
        update: &mut AppUpdate,
    ) {
        match ev {
            ClientEvent::Connected {
                daemon_version,
                pid,
                version_change,
                ..
            } => {
                self.daemon_info.version = Some(daemon_version.clone());
                self.daemon_info.pid = Some(*pid);
                self.daemon_info.connect_error = None;
                update.chrome = true;
                update.settings = true;
                if version_change.is_some() {
                    update.toasts = true;
                }
            }
            ClientEvent::Disconnected { reason, .. } => {
                self.daemon_info.connect_error = Some(reason.clone());
                self.mcp_auth_in_progress.clear();
                self.reset_voice_on_disconnect(update);
                update.chrome = true;
                update.settings = true;
            }
            ClientEvent::Reconnecting { .. } | ClientEvent::ResyncNeeded { .. } => {
                update.chrome = true;
            }
            ClientEvent::AttachFailed { .. } => {
                update.chrome = true;
                update.toasts = true;
            }
            ClientEvent::Snapshot { .. } => {
                update.merge(AppUpdate::all());
            }
            ClientEvent::Event { context, event, .. } => {
                self.observe_daemon_event(context, event, update);
            }
        }
    }

    pub(crate) fn is_agent_transcript_visible(&self, agent: &AgentId) -> bool {
        agent.is_main()
            || matches!(
                &self.core.session.panel.target,
                Some(PanelTarget::Agent(id)) if id == agent
            )
    }

    pub(crate) fn is_visible_session_turn_error(
        &self,
        context: &ClientEventContext,
        agent: &AgentId,
    ) -> bool {
        self.core.session.meta.is_some()
            && self.core.event_context_is_current(context)
            && self.is_agent_transcript_visible(agent)
    }

    pub(crate) fn is_other_session_event(&self, context: &ClientEventContext) -> bool {
        let connection_ok = context.connection_epoch == 0
            || context.connection_epoch >= self.core.event_connection_epoch;
        let visible_session_id = self.core.session.meta.as_ref().map(|m| &m.id);
        connection_ok
            && matches!(
                (&context.session, visible_session_id),
                (Some(ev_ses), Some(vis_ses)) if ev_ses != vis_ses
            )
    }

    fn observe_daemon_event(
        &mut self,
        context: &ClientEventContext,
        event: &Event,
        update: &mut AppUpdate,
    ) {
        match event {
            Event::SessionUpdated(_) => {
                update.chrome = true;
                update.sessions = true;
            }
            Event::TurnStarted { agent, .. } => {
                update.chrome = true;
                update.rail = true;
                if agent.is_main() {
                    update.transcript = true;
                    update.sessions = true;
                }
            }
            Event::TurnEnded { agent, stop, .. } => {
                if self.is_other_session_event(context) {
                    if matches!(stop, TurnStop::Failed { .. }) {
                        if let Some(id) = context.session.as_ref() {
                            self.session_statuses.set(id.clone(), SessionStatus::Failed);
                        }
                        update.sessions = true;
                        update.toasts = true;
                    }
                    return;
                }
                update.chrome = true;
                update.rail = true;
                if agent.is_main() {
                    update.transcript = true;
                    update.sessions = true;
                    update.context = true;
                    update.turn_completed = matches!(stop, TurnStop::Completed);
                    if let Some(id) = self.core.session.meta.as_ref().map(|m| m.id.clone()) {
                        match stop {
                            TurnStop::Failed { .. } => {
                                self.session_statuses.set(id, SessionStatus::Failed);
                            }
                            TurnStop::Completed | TurnStop::Interrupted => {
                                self.session_statuses.set(id, SessionStatus::Idle);
                            }
                        }
                    }
                }
                let pending_same_session = self.core.awaiting_snapshot
                    && matches!(
                        (&context.session, self.core.session.meta.as_ref().map(|m| &m.id)),
                        (Some(ev_ses), Some(vis_ses)) if ev_ses == vis_ses
                    );
                if matches!(stop, TurnStop::Failed { .. })
                    && !self.is_visible_session_turn_error(context, agent)
                    && !pending_same_session
                {
                    update.toasts = true;
                }
            }
            Event::ItemAdded(item) | Event::ItemUpdated(item) => {
                if item.agent.is_main() {
                    update.transcript = true;
                } else {
                    if self.peek_cache.upsert_item(item) {
                        update.peek = true;
                    }
                    if matches!(
                        &self.core.session.panel.target,
                        Some(PanelTarget::Agent(id)) if id == &item.agent
                    ) {
                        update.panel = true;
                    }
                }
                if matches!(
                    &item.kind,
                    pled_harness_types::TranscriptKind::ToolCall { .. }
                ) {
                    update.rail = true;
                }
            }
            Event::TextDelta {
                agent,
                item_seq,
                text,
            } => self.observe_agent_delta(agent, *item_seq, text, false, update),
            Event::ReasoningDelta {
                agent,
                item_seq,
                text,
            } => self.observe_agent_delta(agent, *item_seq, text, true, update),
            Event::ToolOutput { agent, .. } => {
                if agent.is_main() {
                    update.transcript = true;
                } else {
                    update.panel = true;
                }
            }
            Event::PermissionRequested(_)
            | Event::PermissionResolved { .. }
            | Event::PermissionExplained { .. }
            | Event::QuestionAsked(_)
            | Event::QuestionResolved { .. } => {
                update.transcript = true;
                update.chrome = true;
                update.sessions = true;
            }
            Event::PlanUpdated(_)
            | Event::AgentAdded(_)
            | Event::AgentUpdated(_)
            | Event::TaskAdded(_)
            | Event::TaskUpdated(_)
            | Event::CronUpdated(_)
            | Event::CronRemoved(_)
            | Event::MonitorUpdated(_) => {
                update.rail = true;
                if matches!(event, Event::AgentAdded(_) | Event::AgentUpdated(_)) {
                    update.peek = true;
                    update.panel = true;
                }
                // The main agent's state drives the transcript's working row and the
                // header; without this the view's `turn_active` goes stale.
                if let Event::AgentUpdated(info) = event
                    && info.id.is_main()
                {
                    update.transcript = true;
                    update.chrome = true;
                    update.sessions = true;
                }
                if let Event::TaskAdded(info) | Event::TaskUpdated(info) = event {
                    update.panel = true;
                    // The tool row that started the task reports how it ended.
                    // A task's output lines are TaskUpdated too: only an end
                    // the row has not shown yet rebuilds the transcript.
                    if self.core.session.transcript.task_outcome_changes(info) {
                        update.transcript = true;
                        // A row that showed the task running now shows its output.
                        if self.task_tails.on_ended(&info.id) {
                            self.send_task_tail(info.id.clone());
                        }
                    }
                    // A backgrounded task's chip, progress bar and the waiting row follow
                    // its status and progress; the router already throttles the latter.
                    if info.backgrounded
                        && background_task_moved(&self.core.session.rail.tasks, info)
                    {
                        update.transcript = true;
                        update.chrome = true;
                    }
                }
            }
            Event::UsageUpdated(usage) => {
                // Reported after every step: repaint the meters only when the visible
                // session's totals actually moved (an idle re-send or a background
                // session's update costs nothing).
                if !self.is_other_session_event(context) && self.core.session.rail.usage != *usage {
                    update.chrome = true;
                    update.rail = true;
                    update.context = true;
                }
            }
            Event::Toast { .. } | Event::PluginToast { .. } | Event::DaemonShuttingDown => {
                update.toasts = true;
                update.chrome = true;
            }
            Event::PluginStatus { .. } | Event::Resync { .. } => {
                update.chrome = true;
            }
            Event::LoginProgress { provider, stage } => {
                if let Some(server) = provider.strip_prefix("mcp:") {
                    match stage {
                        pled_harness_types::LoginStage::OpenUrl { .. }
                        | pled_harness_types::LoginStage::Waiting
                        | pled_harness_types::LoginStage::Exchanging => {
                            self.mcp_auth_in_progress.insert(server.to_owned());
                        }
                        pled_harness_types::LoginStage::Done { .. }
                        | pled_harness_types::LoginStage::Failed { .. } => {
                            self.mcp_auth_in_progress.remove(server);
                        }
                    }
                }
                update.auth = true;
                update.models = true;
                update.settings = true;
            }
            Event::AuthUpdated(_) => {
                update.auth = true;
                update.models = true;
                update.settings = true;
            }
            Event::ModelsUpdated { .. } => {
                update.models = true;
            }
            Event::SessionStatus { session, status } => {
                self.session_statuses
                    .apply_wire_status(session.clone(), *status);
                update.sessions = true;
            }
            Event::ContextCleared => {
                self.clear_fetched();
                self.peek_cache.clear();
                update.transcript = true;
                update.rail = true;
                update.chrome = true;
                update.panel = true;
                update.peek = true;
                update.session_reset = true;
                update.context = true;
            }
            Event::ProviderWait { .. } => {
                update.transcript = true;
                update.chrome = true;
            }
            Event::TransportRateLimit { .. } => {
                update.chrome = true;
                update.rail = true;
            }
            Event::RequestThroughput { .. } => {
                update.chrome = true;
            }
            Event::NetworkStatus(_) | Event::RemoteStatus(_) => {
                update.settings = true;
            }
            Event::UpdateStatus(_) => {
                update.settings = true;
                update.chrome = true;
            }
            Event::TransportEvicted { provider, cap } => {
                if let Some(notice) = self.eviction_state.on_evicted(provider.clone(), *cap) {
                    update.eviction_notice = Some(notice);
                }
                update.chrome = true;
            }
            Event::VoiceTranscript { .. } | Event::VoiceError { .. } => {
                self.observe_voice_event(event, update);
            }
        }
    }

    fn observe_agent_delta(
        &mut self,
        agent: &AgentId,
        item_seq: u64,
        text: &str,
        reasoning: bool,
        update: &mut AppUpdate,
    ) {
        if agent.is_main() {
            update.transcript = true;
            return;
        }
        if self
            .peek_cache
            .append_delta(agent, item_seq, text, reasoning)
        {
            update.peek = true;
        }
        if matches!(
            &self.core.session.panel.target,
            Some(PanelTarget::Agent(id)) if id == agent
        ) {
            update.panel = true;
        }
    }
}

/// Whether `info` changes what a backgrounded task shows on a transcript row: it is new,
/// became backgrounded, changed status, or its visible progress moved. Output growth
/// (`output_bytes`) alone is not one. Compared against the rail as it was before the event.
fn background_task_moved(
    known: &[pled_harness_types::TaskInfo],
    info: &pled_harness_types::TaskInfo,
) -> bool {
    fn progress_key(task: &pled_harness_types::TaskInfo) -> (Option<u8>, Option<String>) {
        let progress = task.progress.as_ref();
        (
            progress
                .and_then(|p| p.percent_known())
                .map(|percent| percent.round() as u8),
            progress.and_then(|p| p.short_label()),
        )
    }
    known
        .iter()
        .find(|task| task.id == info.id)
        .is_none_or(|prev| {
            !prev.backgrounded
                || prev.status != info.status
                || progress_key(prev) != progress_key(info)
        })
}

/// Whether folding this reply appends a notice to the visible transcript.
fn reply_posts_notice(
    res: &Result<pled_harness_types::Reply, pled_harness_client::ClientError>,
) -> bool {
    use pled_harness_types::Reply;
    matches!(
        res,
        Ok(Reply::SessionsBulk { .. }
            | Reply::SessionCloned { .. }
            | Reply::SessionDeleted { .. }
            | Reply::SessionArchived { .. }
            | Reply::ContextPruned { .. }
            | Reply::Error { .. })
            | Err(_)
    )
}

pub(crate) fn mark_bg_dirty(bg: &GuiBg, update: &mut AppUpdate) {
    match bg {
        GuiBg::AttachFinished { .. } | GuiBg::ResyncDone { .. } => {
            update.merge(AppUpdate::all());
        }
        GuiBg::LoadAgentsReply { .. } => {
            update.rail = true;
            update.toasts = true;
        }
        GuiBg::LoadHistoryReply { .. } | GuiBg::BashCompleted { .. } => {
            update.transcript = true;
        }
        GuiBg::LoadPanelReply { .. }
        | GuiBg::LoadAgentHistoryReply { .. }
        | GuiBg::FileDiffReady { .. } => {
            update.panel = true;
            update.rail = true;
        }
        GuiBg::Reply { kind, res, .. } => {
            update.chrome = true;
            // Folding these puts a notice into the transcript (the summary of a bulk
            // archive/delete, a refusal); without this it stayed unseen until the next event.
            if reply_posts_notice(res) {
                update.transcript = true;
            }
            if matches!(res, Ok(pled_harness_types::Reply::AuthStatus { .. })) {
                update.auth = true;
                update.settings = true;
            }
            if let Some(list_kind) = kind {
                match list_kind {
                    ListKind::Sessions => update.sessions = true,
                    ListKind::Models => update.models = true,
                    ListKind::McpServers | ListKind::Plugins | ListKind::Marketplace => {
                        update.settings = true;
                    }
                    ListKind::Commands => update.chrome = true,
                    ListKind::Auth => {
                        update.auth = true;
                        update.settings = true;
                    }
                }
            } else {
                update.sessions = true;
                update.models = true;
                update.auth = true;
                update.settings = true;
            }
        }
        GuiBg::BarrierReply { .. }
        | GuiBg::UserMessageDone { .. }
        | GuiBg::UserMessageStepDone { .. } => {
            update.transcript = true;
            update.chrome = true;
        }
        GuiBg::FileIndexReady { .. } => {
            update.file_index = true;
        }
        GuiBg::ConfigChecked { .. } => {
            update.toasts = true;
        }
        GuiBg::Frontend(_) => {}
    }
}
