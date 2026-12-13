//! A Pled Harness permission prompt as ACP `session/request_permission`, and the
//! client's pick back as a decision.

use std::path::Path;

use agent_client_protocol::v1::schema::{
    PermissionOption, PermissionOptionKind, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionId as AcpSessionId, ToolCallId,
    ToolCallStatus, ToolCallUpdate as AcpToolCallUpdate,
};
use pled_harness_types::state::{PermissionDecision, PermissionRequest};

use crate::tool_call::ToolRow;

/// Maps a Pled Harness `PermissionRequest` to an ACP `RequestPermissionRequest`. An
/// edit's detail diff becomes ACP `Diff` content, and the file it touches a
/// follow-along location (relative paths resolve against `cwd`).
pub fn permission_request_to_acp(
    session_id: &AcpSessionId,
    perm: &PermissionRequest,
    cwd: &Path,
) -> RequestPermissionRequest {
    let tool_call_id = ToolCallId::new(perm.call_id.as_str());
    let row = ToolRow {
        name: &perm.tool,
        title: &perm.title,
        preview: &perm.detail,
    };
    let fields = row.update_fields(cwd).status(ToolCallStatus::Pending);
    let tool_call = AcpToolCallUpdate::new(tool_call_id, fields);

    let options = vec![
        PermissionOption::new("allow_once", "Allow Once", PermissionOptionKind::AllowOnce),
        PermissionOption::new(
            "allow_session",
            "Allow for Session",
            PermissionOptionKind::AllowAlways,
        ),
        PermissionOption::new("deny", "Deny", PermissionOptionKind::RejectOnce),
    ];

    RequestPermissionRequest::new(session_id.clone(), tool_call, options)
}

/// Maps an ACP `RequestPermissionResponse` back to a Pled Harness `PermissionDecision`.
pub fn permission_response_to_decision(response: &RequestPermissionResponse) -> PermissionDecision {
    match &response.outcome {
        RequestPermissionOutcome::Cancelled => PermissionDecision::Deny,
        RequestPermissionOutcome::Selected(SelectedPermissionOutcome { option_id, .. }) => {
            match option_id.0.as_ref() {
                "allow_once" => PermissionDecision::AllowOnce,
                "allow_session" => PermissionDecision::AllowSession,
                "deny" => PermissionDecision::Deny,
                _ => PermissionDecision::Deny,
            }
        }
        _ => PermissionDecision::Deny,
    }
}
