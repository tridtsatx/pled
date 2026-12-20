//! Protocol mapping between Pled Harness and ACP (Agent Client Protocol) v1.

#[cfg(test)]
use agent_client_protocol::v1::schema::ContentChunk;
use agent_client_protocol::v1::schema::{
    Plan as AcpPlan, PlanEntry, PlanEntryPriority, PlanEntryStatus, SessionId as AcpSessionId,
    SessionMode, SessionModeId, SessionModeState, StopReason as AcpStopReason, ToolCallStatus,
    ToolKind,
};
use pled_harness_types::ids::SessionId as HarnessSessionId;
use pled_harness_types::protocol::TurnStop;
use pled_harness_types::state::{Mode, Plan, PlanStatus};
use pled_harness_types::transcript::ToolStatus;

pub use crate::permission::{permission_request_to_acp, permission_response_to_decision};
pub use crate::prompt::{
    prompt_content_to_attachments, prompt_content_to_parts, prompt_content_to_text,
};

mod events;
mod state;
mod transcript;

pub use events::event_to_session_updates;
pub use state::MappingState;
pub use transcript::transcript_item_to_session_updates;

const MAPPING_RETENTION_LIMIT: usize = 1024;

/// Maps a harness `SessionId` to an ACP `SessionId`.
pub fn session_id_to_acp(id: &HarnessSessionId) -> AcpSessionId {
    AcpSessionId::new(id.as_str())
}

/// Maps an ACP `SessionId` to a harness `SessionId`.
pub fn session_id_from_acp(id: &AcpSessionId) -> HarnessSessionId {
    HarnessSessionId::new(&*id.0)
}

/// Infers the ACP `ToolKind` from a tool name.
pub fn tool_kind_from_name(name: &str) -> ToolKind {
    match name {
        "read" | "read_file" | "cat" => ToolKind::Read,
        "edit" | "edit_file" | "multi_edit" | "write" | "write_file" | "patch" => ToolKind::Edit,
        "delete" | "delete_file" | "rm" => ToolKind::Delete,
        "move" | "move_file" | "mv" => ToolKind::Move,
        "search" | "grep" | "glob" | "find" => ToolKind::Search,
        "execute" | "bash" | "run_bash" | "command" | "exec" => ToolKind::Execute,
        "think" | "reasoning" => ToolKind::Think,
        "fetch" | "web" | "http" => ToolKind::Fetch,
        "switch_mode" => ToolKind::SwitchMode,
        _ => ToolKind::Other,
    }
}

/// Maps harness's `ToolStatus` to ACP's `ToolCallStatus`.
///
/// Exhaustive match over harness's `ToolStatus`.
pub fn tool_status_to_acp(status: ToolStatus) -> ToolCallStatus {
    match status {
        ToolStatus::Running => ToolCallStatus::InProgress,
        ToolStatus::Ok => ToolCallStatus::Completed,
        ToolStatus::Error => ToolCallStatus::Failed,
        ToolStatus::Backgrounded => ToolCallStatus::InProgress,
        ToolStatus::Denied => ToolCallStatus::Failed,
    }
}

/// Maps harness's `PlanStatus` to ACP's `PlanEntryStatus`.
///
/// Returns `None` for cancelled items, matching harness's internal `Plan::counted()` behavior.
pub fn plan_status_to_acp(status: PlanStatus) -> Option<PlanEntryStatus> {
    match status {
        PlanStatus::Pending => Some(PlanEntryStatus::Pending),
        PlanStatus::Active => Some(PlanEntryStatus::InProgress),
        PlanStatus::Done => Some(PlanEntryStatus::Completed),
        PlanStatus::Cancelled => None,
    }
}

/// Converts a harness `Plan` to an ACP `Plan`.
pub fn plan_to_acp(plan: &Plan) -> AcpPlan {
    let entries = plan
        .items
        .iter()
        .filter_map(|item| {
            let status = plan_status_to_acp(item.status)?;
            Some(PlanEntry::new(
                item.content.clone(),
                PlanEntryPriority::Medium,
                status,
            ))
        })
        .collect();
    AcpPlan::new(entries)
}

/// One-line description of a harness `Mode`, shared by the legacy mode picker
/// (`mode_to_session_mode`) and the config-option "mode" select so both
/// surfaces always show identical texts.
pub fn mode_description(mode: Mode) -> &'static str {
    match mode {
        Mode::Build => "ask before edits and non-trivial commands",
        Mode::Auto => "auto-accept edits and low-risk commands",
        Mode::Plan => "read-only tools and planning",
        Mode::Bypass => "bypass permissions except catastrophic deny",
    }
}

/// Converts a harness `Mode` to an ACP `SessionMode`.
pub fn mode_to_session_mode(mode: Mode) -> SessionMode {
    SessionMode::new(mode.as_str(), mode.label()).description(mode_description(mode))
}

/// Builds the full `SessionModeState` for an ACP session given the current harness mode.
pub fn modes_state(current_mode: Mode) -> SessionModeState {
    let available_modes = vec![
        mode_to_session_mode(Mode::Build),
        mode_to_session_mode(Mode::Auto),
        mode_to_session_mode(Mode::Plan),
        mode_to_session_mode(Mode::Bypass),
    ];
    SessionModeState::new(SessionModeId::new(current_mode.as_str()), available_modes)
}

/// Maps harness `TurnStop` to ACP `StopReason`.
pub fn turn_stop_to_stop_reason(stop: &TurnStop) -> Result<AcpStopReason, String> {
    match stop {
        TurnStop::Completed => Ok(AcpStopReason::EndTurn),
        TurnStop::Interrupted => Ok(AcpStopReason::Cancelled),
        TurnStop::Failed { message } => Err(message.clone()),
    }
}

#[cfg(test)]
#[path = "mapping_tests.rs"]
mod mapping_tests;
