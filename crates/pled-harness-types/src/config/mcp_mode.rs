//! How an MCP server's tools reach the model: as native tool schemas, or
//! through `pled mcp ...` in `bash`.

use serde::{Deserialize, Serialize};

/// `[mcp] mode` / `[mcp.servers.<name>] mode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpMode {
    /// Every tool is a native tool with its schema in each request.
    Tools,
    /// No schemas: the model gets one index line per server and calls through
    /// `pled mcp describe` / `pled mcp call` in `bash`.
    Cli,
    /// `Cli` when the server's tool schemas exceed `mcp.cli_threshold_tokens`,
    /// else `Tools`.
    #[default]
    Auto,
}

impl McpMode {
    pub const OPTIONS: &'static [&'static str] = &["auto", "tools", "cli"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tools => "tools",
            Self::Cli => "cli",
            Self::Auto => "auto",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "tools" => Some(Self::Tools),
            "cli" => Some(Self::Cli),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }
}

/// Default of `mcp.cli_threshold_tokens`.
pub const DEFAULT_MCP_CLI_THRESHOLD_TOKENS: u32 = 2000;
