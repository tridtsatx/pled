//! Public types and trait definitions for the MCP server.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

/// Maximum incoming JSON-RPC line length accepted by [`super::serve`] (8 MiB).
pub const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

/// Maximum number of concurrent `tools/call` executions allowed per connection.
pub const MAX_INFLIGHT_CALLS: usize = 32;

/// Cancellation signal passed to each [`ToolServer::call`] invocation.
pub type CancelSignal = CancellationToken;

/// Server identity reported in the `initialize` response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
}

impl ServerInfo {
    /// Creates a [`ServerInfo`] with the given name and version string.
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }
}

impl Default for ServerInfo {
    fn default() -> Self {
        Self {
            name: "pled".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

/// Tool descriptor returned by [`ToolServer::tools`] and emitted in `tools/list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServedTool {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
    #[serde(default, rename = "_meta", skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

/// One content block inside a [`ToolCallOutcome`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    Text {
        text: String,
    },
    Image {
        data: String,
        #[serde(rename = "mimeType")]
        mime_type: String,
    },
}

impl Content {
    /// Builds a text content block.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// Builds a base64-encoded image content block.
    pub fn image(data: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self::Image {
            data: data.into(),
            mime_type: mime_type.into(),
        }
    }
}

/// Result returned by [`ToolServer::call`] for a `tools/call` request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallOutcome {
    pub content: Vec<Content>,
    #[serde(rename = "isError")]
    pub is_error: bool,
}

impl ToolCallOutcome {
    /// Builds a successful single-text outcome.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::text(text)],
            is_error: false,
        }
    }

    /// Builds an error single-text outcome.
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::text(text)],
            is_error: true,
        }
    }
}

/// Tool backend exposed by [`super::serve`].
#[async_trait]
pub trait ToolServer: Send + Sync {
    /// Returns the list of tools advertised via `tools/list`.
    fn tools(&self) -> Vec<ServedTool>;

    /// Executes a single `tools/call` invocation until completion or cancellation.
    async fn call(&self, name: &str, arguments: Value, cancel: CancelSignal) -> ToolCallOutcome;
}

/// Errors returned by [`super::serve`] and [`super::HttpMcpHub`].
#[derive(Debug, thiserror::Error)]
pub enum McpServerError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("line exceeds {max_bytes} byte limit")]
    LineTooLong { max_bytes: usize },
    #[error("too many HTTP MCP routes (limit {max_routes})")]
    TooManyRoutes { max_routes: usize },
    #[error("HTTP MCP hub is shutting down")]
    Shutdown,
}
