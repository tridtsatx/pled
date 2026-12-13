//! `bash` running a lone `pled mcp call <server> <tool>`: the permission is
//! the one a native `<server>__<tool>` call raises — the tool's name for the
//! allow and deny rules, `Exec` for the matrix, the same prompt text and
//! session-grant key — not a generic shell-command approval.

use serde_json::Value;

use crate::{ToolCtx, ToolError, ToolKind};

/// Ask (or auto-answer by mode and rules) as `McpTool::call` does.
pub(super) async fn require_call_permission(
    ctx: &ToolCtx,
    server: &str,
    tool: &str,
    json: Option<&str>,
) -> Result<(), ToolError> {
    let name = pled_harness_mcp::tool_name(server, tool);
    let (title, detail) = crate::builtin::mcp::call_permission(
        &ctx.host.permission_messages(),
        &name,
        server,
        tool,
        call_arguments(json),
    )?;
    ctx.clone()
        .with_tool(name, ToolKind::Exec)
        .require_permission(title, detail, None)
        .await
        .map(|_| ())
}

pub(super) fn call_arguments(json: Option<&str>) -> String {
    match json.map(str::trim).filter(|j| !j.is_empty()) {
        None => "{}".to_string(),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_string()),
            // Shown as written: the command fails on its own with a parse error.
            Err(_) => text.to_string(),
        },
    }
}
