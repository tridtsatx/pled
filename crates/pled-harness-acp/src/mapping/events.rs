//! Live Pled Harness `Event` -> ACP `SessionUpdate` mapping.

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, CurrentModeUpdate, SessionModeId, SessionUpdate, TextContent,
    UsageUpdate,
};
use pled_harness_types::protocol::Event;
use pled_harness_types::state::Plan;
use pled_harness_types::transcript::TranscriptKind;

use super::plan_to_acp;
use super::state::MappingState;
use super::transcript::{bash_command_tool_call, tool_call, tool_call_update};

pub(super) fn final_item_update(
    state: &mut MappingState,
    item_seq: u64,
    text: &str,
    complete: bool,
    reasoning: bool,
) -> Vec<SessionUpdate> {
    if !complete {
        return Vec::new();
    }
    let Some(text) = state.take_final_text(item_seq, text) else {
        return Vec::new();
    };
    let content = ContentChunk::new(ContentBlock::Text(TextContent::new(text)));
    if reasoning {
        vec![SessionUpdate::AgentThoughtChunk(content)]
    } else {
        vec![SessionUpdate::AgentMessageChunk(content)]
    }
}

/// Maps an incoming Pled Harness `Event` into zero or more ACP `SessionUpdate`s.
///
/// Unmapped events (toasts, plugins, agent metadata, etc.) return an empty `Vec` cleanly.
pub fn event_to_session_updates(event: &Event, state: &mut MappingState) -> Vec<SessionUpdate> {
    if let Event::TextDelta { agent, .. } | Event::ReasoningDelta { agent, .. } = event
        && !agent.is_main()
    {
        return Vec::new();
    }
    if let Event::ItemAdded(item) | Event::ItemUpdated(item) = event
        && !item.agent.is_main()
    {
        return Vec::new();
    }
    if let Event::ItemAdded(item) | Event::ItemUpdated(item) = event {
        state.mark_item_replayed(item.seq);
        state.remember_tool_call(item);
    }
    match event {
        Event::TextDelta {
            item_seq,
            text,
            agent: _,
        } => {
            if !state.record_delta(*item_seq, text) {
                return Vec::new();
            }
            vec![SessionUpdate::AgentMessageChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new(text.clone())),
            ))]
        }
        Event::ReasoningDelta {
            item_seq,
            text,
            agent: _,
        } => {
            if !state.record_delta(*item_seq, text) {
                return Vec::new();
            }
            vec![SessionUpdate::AgentThoughtChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new(text.clone())),
            ))]
        }
        Event::ItemAdded(item) => match &item.kind {
            TranscriptKind::ToolCall { .. } => tool_call(item, &state.cwd),
            TranscriptKind::Assistant { text, complete } => {
                final_item_update(state, item.seq, text, *complete, false)
            }
            TranscriptKind::Reasoning { text, complete } => {
                final_item_update(state, item.seq, text, *complete, true)
            }
            TranscriptKind::BashCommand {
                command,
                output,
                exit_code: _,
                truncated: _,
            } => bash_command_tool_call(item.seq, command, output),
            TranscriptKind::User { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::AgentMessage { .. } => vec![],
        },
        Event::ItemUpdated(item) => match &item.kind {
            TranscriptKind::ToolCall { .. } => tool_call_update(item, &state.cwd),
            TranscriptKind::Assistant { text, complete } => {
                final_item_update(state, item.seq, text, *complete, false)
            }
            TranscriptKind::Reasoning { text, complete } => {
                final_item_update(state, item.seq, text, *complete, true)
            }
            TranscriptKind::BashCommand { .. }
            | TranscriptKind::User { .. }
            | TranscriptKind::Images { .. }
            | TranscriptKind::Files { .. }
            | TranscriptKind::Notice { .. }
            | TranscriptKind::Permission(_)
            | TranscriptKind::Question { .. }
            | TranscriptKind::AgentMessage { .. } => vec![],
        },
        Event::PlanUpdated(plan) => {
            vec![SessionUpdate::Plan(plan_to_acp(plan))]
        }
        // ACP has no way to retract transcript it already streamed; the plan
        // is the one piece of state a client keeps from us that a clear empties.
        Event::ContextCleared => {
            vec![SessionUpdate::Plan(plan_to_acp(&Plan::default()))]
        }
        Event::SessionUpdated(meta) => {
            vec![SessionUpdate::CurrentModeUpdate(CurrentModeUpdate::new(
                SessionModeId::new(meta.mode.as_str()),
            ))]
        }
        Event::UsageUpdated(usage) => {
            if let Some(window) = usage.context_window {
                if window > 0 {
                    vec![SessionUpdate::UsageUpdate(UsageUpdate::new(
                        usage.context_tokens as u64,
                        window as u64,
                    ))]
                } else {
                    vec![]
                }
            } else {
                vec![]
            }
        }
        Event::TurnEnded { agent, .. } if agent.is_main() => {
            state.finish_turn();
            vec![]
        }
        Event::TurnEnded { .. } => vec![],
        // ACP has no status channel: a wait is a line of thought, so the user
        // sees why the turn is quiet. The end of a wait needs no line.
        Event::ProviderWait {
            agent,
            wait: Some(wait),
        } if agent.is_main() => {
            let remaining = match wait {
                pled_harness_types::ProviderWait::Retrying { until_ms, .. } => {
                    until_ms.saturating_sub(pled_harness_types::now_ms())
                }
                pled_harness_types::ProviderWait::Queued => 0,
            };
            vec![SessionUpdate::AgentThoughtChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new(format!("\n[{}]\n", wait.label(remaining)))),
            ))]
        }
        Event::ProviderWait { .. } => vec![],
        Event::TurnStarted { .. }
        | Event::PermissionRequested(_)
        | Event::PermissionResolved { .. }
        // The explanation is a display hint attached to a pending permission;
        // ACP has no channel for it and the prompt itself is already a
        // `session/request_permission` round-trip.
        | Event::PermissionExplained { .. }
        | Event::AgentAdded(_)
        | Event::AgentUpdated(_)
        | Event::TaskAdded(_)
        | Event::TaskUpdated(_)
        // A running call's output belongs to the tool cell ACP already got as
        // an item update when the call started; there is no ACP channel for
        // "the row is still growing", and sending it as message chunks would
        // put tool output into the assistant's transcript.
        | Event::ToolOutput { .. }
        | Event::Toast { .. }
        | Event::DaemonShuttingDown
        | Event::PluginToast { .. }
        | Event::PluginStatus { .. }
        // A question is a `session/request_permission` round-trip the session
        // runs itself (`session_questions`), like a permission prompt.
        | Event::QuestionAsked(_)
        | Event::QuestionResolved { .. }
        // Scheduling has no ACP counterpart: a cron job or a monitor is a Pled Harness
        // session concern, and the prompt a fired job sends arrives as a normal turn.
        | Event::CronUpdated(_)
        | Event::CronRemoved(_)
        | Event::MonitorUpdated(_)
        // Logging in is a Pled Harness-side concern: an ACP client authenticates the agent
        // through its own `authenticate` call, not through session updates.
        | Event::LoginProgress { .. }
        | Event::AuthUpdated(_)
        // Connection-level repair signal for stateful clients; ACP keeps no mirror.
        | Event::Resync { .. }
        // The model catalog is ACP `list_models` request data, not a session update.
        | Event::ModelsUpdated { .. }
        // The slot badge and the notice-lock badge are Pled Harness client concerns;
        // ACP sessions are driven one at a time and have no footer chrome.
        | Event::SessionStatus { .. }
        | Event::TransportRateLimit { .. }
        | Event::RequestThroughput { .. }
        | Event::TransportEvicted { .. }
        // The network autotune is daemon-wide chrome for Pled Harness's own settings.
        | Event::NetworkStatus(_)
        // Remote control belongs to Pled Harness's own settings, not to an ACP session.
        | Event::RemoteStatus(_)
        // Updates are a Pled Harness client concern.
        | Event::UpdateStatus(_)
        | Event::VoiceTranscript { .. }
        | Event::VoiceError { .. } => vec![],
    }
}
