//! `Request::McpCli`: `pled mcp list|describe|call` run by a command of a
//! session, answered from the daemon's one MCP pool. The command's permission
//! was settled in the `bash` tool before it ran (see `pled_harness_risk::mcp_cli`),
//! so this only enforces what holds regardless of how the request arrived.
//!
//! Files a call writes (images, audio, resources, long text) go to
//! `Paths::mcp_blob_dir()/<session>`: bounded per session by
//! `pled_harness_mcp::blobs`, swept when the daemon starts.

use pled_harness_tools::ToolKind;
use pled_harness_types::{MCP_CLI_OUTPUT_MAX_CHARS, McpCliOp, McpCliReply, Reply, SessionId};

use super::Core;

fn failed(text: impl Into<String>) -> Reply {
    Reply::McpCli(McpCliReply {
        text: text.into(),
        is_error: true,
    })
}

impl Core {
    pub(crate) async fn mcp_cli_reply(&self, session: &SessionId, op: &McpCliOp) -> Reply {
        let session_id = session;
        let Some(session) = self.session(session_id) else {
            return failed(format!("session {session_id} is not open in this daemon"));
        };
        if let McpCliOp::Call { server, tool, .. } = op {
            // Native MCP tools never run under retention; neither does this path.
            let name = pled_harness_mcp::tool_name(server, tool);
            if let Some(reason) =
                crate::permissions::zdr_tool_violation(&session, &name, ToolKind::Exec)
            {
                return failed(reason);
            }
        }
        let out_dir = self.deps.paths.mcp_blob_dir().join(session_id.as_str());
        let cap = session
            .config
            .context
            .tool_output_cap_chars
            .min(MCP_CLI_OUTPUT_MAX_CHARS);
        Reply::McpCli(self.deps.mcp.run_cli(op, out_dir, cap).await)
    }
}
