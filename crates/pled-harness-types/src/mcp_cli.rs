//! Wire shapes of `pled mcp list|describe|call`: the command the model runs
//! in `bash` reaches the daemon (and the session's MCP pool) over its socket.

use serde::{Deserialize, Serialize};

/// Largest `call` arguments object, serialized, a request may carry.
pub const MCP_CLI_ARGS_MAX_BYTES: usize = 256 * 1024;
/// Largest text one reply carries to the command's stdout. The `bash` tool
/// caps what the model sees on its own; this bounds the socket line.
pub const MCP_CLI_OUTPUT_MAX_CHARS: usize = 100_000;

/// One `pled mcp ...` operation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum McpCliOp {
    /// Servers in `cli` mode: name, tool count, description.
    List,
    /// A server's tools, or one tool's parameters.
    Describe {
        server: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<String>,
    },
    /// Call a tool; `args` is the JSON arguments object.
    Call {
        server: String,
        tool: String,
        args: serde_json::Value,
    },
}

/// What the command prints and how it exits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpCliReply {
    /// Stdout (on success) or the error text (stderr, exit code 1).
    pub text: String,
    pub is_error: bool,
}

#[cfg(test)]
#[path = "mcp_cli_tests.rs"]
mod mcp_cli_tests;
