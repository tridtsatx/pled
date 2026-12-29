//! Built-in tools, MCP servers, plugins, skills and lifecycle hooks.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{DEFAULT_MCP_CLI_THRESHOLD_TOKENS, McpMode};

/// `[tools.<name>]` entry; a present-but-empty table means enabled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolToggle {
    pub enabled: bool,
}

impl Default for ToolToggle {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    pub servers: BTreeMap<String, McpServerConfig>,
    pub sampling: bool,
    pub sampling_max_tokens: u32,
    pub idle_timeout_secs: u64,
    /// Default [`McpMode`] of a server that sets none.
    pub mode: McpMode,
    /// `auto` switches a server to `cli` above this many estimated tokens of
    /// tool schemas.
    pub cli_threshold_tokens: u32,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            servers: BTreeMap::new(),
            sampling: true,
            sampling_max_tokens: 2048,
            idle_timeout_secs: 300,
            mode: McpMode::Auto,
            cli_threshold_tokens: DEFAULT_MCP_CLI_THRESHOLD_TOKENS,
        }
    }
}

/// Optional explicit OAuth 2.0 configuration for an HTTP MCP server.
/// When omitted, discovery runs automatically via RFC 9728 / RFC 8414 / RFC 7591.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpOAuthConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServerConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub enabled: bool,
    /// Start on first tool call instead of at session start.
    pub lazy: bool,
    pub timeout_secs: u64,
    /// `None`: the pool-wide `mcp.mode`.
    pub mode: Option<McpMode>,
    /// One line for the cli-mode index; without it the index names the tools.
    pub description: Option<String>,
    /// Optional explicit OAuth configuration for HTTP MCP servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<McpOAuthConfig>,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            command: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            url: None,
            headers: BTreeMap::new(),
            enabled: true,
            lazy: true,
            timeout_secs: 60,
            mode: None,
            description: None,
            oauth: None,
        }
    }
}

/// Pled Harness's own plugin marketplace.
fn default_marketplace() -> String {
    "tridtsatx/pled-plugins".to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginsConfig {
    pub enabled: bool,
    /// Empty means default `~/.config/pled/plugins`.
    pub dirs: Vec<PathBuf>,
    pub wasm_memory_mb: u32,
    pub lua_memory_mb: u32,
    pub hook_timeout_ms: u64,
    /// Marketplace to browse in `/plugins`: `owner/repo`, `owner/repo@ref` or an
    /// https URL. Empty means none.
    #[serde(default = "default_marketplace")]
    pub marketplace: String,
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self {
            marketplace: default_marketplace(),
            enabled: true,
            dirs: Vec::new(),
            wasm_memory_mb: 64,
            lua_memory_mb: 32,
            hook_timeout_ms: 5000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillsConfig {
    pub enabled: bool,
    /// Empty means default `<config dir>/skills`.
    pub dirs: Vec<PathBuf>,
    /// Cap of one loaded body or section.
    pub max_body_bytes: usize,
    /// Bodies up to this size load whole; larger ones load as an outline.
    pub inline_bytes: usize,
    /// Hard cap of the skills listed in the system prompt.
    pub max_listed: usize,
    /// Hard cap of the listing, in estimated tokens (chars / 4).
    pub listing_budget_tokens: usize,
    /// Most-used skills listed after the pinned ones.
    pub auto_pinned: usize,
    /// Always listed first. A project adds its own in `.pled/skills.toml`.
    pub pinned: Vec<String>,
    /// Never offered, listed, searched or loaded, in any project.
    pub disabled: Vec<String>,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dirs: Vec::new(),
            max_body_bytes: 16384,
            inline_bytes: 4096,
            max_listed: 20,
            listing_budget_tokens: 600,
            auto_pinned: 4,
            pinned: Vec::new(),
            disabled: Vec::new(),
        }
    }
}

/// `[web] search_backend`: which backend the built-in `websearch` tool queries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebSearchBackend {
    /// Try DuckDuckGo HTML first (with a 5-minute cooldown after anti-bot challenges),
    /// then fall back to keyless Parallel MCP and Exa MCP.
    #[default]
    Auto,
    /// Official Exa hosted MCP search endpoint (keyless free tier; uses `EXA_API_KEY` if set).
    Exa,
    /// Parallel hosted MCP search endpoint (keyless free tier; uses `PARALLEL_API_KEY` if set).
    Parallel,
    /// Self-hosted or custom SearXNG JSON API (`web.search_url`).
    Searxng,
    /// Brave Search API (requires `BRAVE_API_KEY`).
    Brave,
    /// Tavily Search API (requires `TAVILY_API_KEY`).
    Tavily,
    /// Legacy DuckDuckGo HTML scraping backend.
    Duckduckgo,
}

impl WebSearchBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Exa => "exa",
            Self::Parallel => "parallel",
            Self::Searxng => "searxng",
            Self::Brave => "brave",
            Self::Tavily => "tavily",
            Self::Duckduckgo => "duckduckgo",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "exa" => Some(Self::Exa),
            "parallel" => Some(Self::Parallel),
            "searxng" => Some(Self::Searxng),
            "brave" => Some(Self::Brave),
            "tavily" => Some(Self::Tavily),
            "duckduckgo" => Some(Self::Duckduckgo),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebConfig {
    /// Which search backend `websearch` uses.
    pub search_backend: WebSearchBackend,
    /// Custom endpoint URL for `exa`, `searxng`, `brave`, or `tavily`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_url: Option<String>,
    /// Default number of results returned by websearch if unspecified.
    pub default_num_results: usize,
    /// Request timeout in seconds for web tools.
    pub request_timeout_secs: u64,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            search_backend: WebSearchBackend::default(),
            search_url: None,
            default_num_results: 8,
            request_timeout_secs: 15,
        }
    }
}

/// `[read]`: the `read` tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadConfig {
    /// Files with more lines than this are returned as an outline (signatures kept,
    /// bodies elided) when their language is supported and the outline is clearly
    /// shorter. `0` turns automatic outlines off (`mode:"outline"` still works).
    pub outline_threshold: usize,
}

impl Default for ReadConfig {
    fn default() -> Self {
        Self {
            outline_threshold: 250,
        }
    }
}

/// `[hooks]`: user shell commands fired on tool/lifecycle events, Claude-Code
/// style. Each matching rule runs `<shell> -c <command>` (`sh` on Unix,
/// `cmd.exe /c` on Windows) with the event context in `PLED_HOOK_*` env vars
/// and a JSON payload on stdin. Absent means no hooks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HooksConfig {
    /// Run before a tool call: exit code 2 blocks the call and the hook's
    /// stderr goes back to the model as the tool error; any other nonzero exit
    /// only warns. Timeouts and spawn failures are fail-open.
    pub pre_tool_use: Vec<HookRule>,
    /// Run after a tool call: a nonzero exit surfaces stderr as a notice.
    /// Never blocks.
    pub post_tool_use: Vec<HookRule>,
    /// Fired when a session starts (lazily, on its first turn).
    pub session_start: Vec<HookRule>,
    /// Fired when a session ends.
    pub session_end: Vec<HookRule>,
    /// Fired on permission requests and user-question prompts.
    pub notification: Vec<HookRule>,
    /// Fired when a turn is about to finish (alias `turn_end`). Exit code 2 feeds
    /// stderr back into the agent loop (bounded by loop cap).
    #[serde(default, alias = "turn_end")]
    pub stop: Vec<HookRule>,
    /// Fired before a user prompt is persisted. Exit code 2 rejects the prompt.
    #[serde(default)]
    pub user_prompt_submit: Vec<HookRule>,
    /// Fired before context compaction. Stdout is pinned; exit code 2 blocks non-overflow compaction.
    #[serde(default)]
    pub pre_compact: Vec<HookRule>,
    /// Fired when a subagent completes (exit code 2 can keep the subagent loop going, capped).
    #[serde(default)]
    pub subagent_stop: Vec<HookRule>,
}

/// One `[[hooks.<event>]]` rule: run `command` when `matcher` accepts the tool
/// name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HookRule {
    /// Regex matched against the tool name; empty or `.*` matches everything.
    pub matcher: String,
    /// Shell command run via `<shell> -c` (`sh` on Unix, `cmd.exe /c` on Windows).
    pub command: String,
    /// Kill the hook after this many seconds; a timed-out `pre_tool_use` hook
    /// allows the call (fail-open).
    pub timeout_secs: u64,
}

impl Default for HookRule {
    fn default() -> Self {
        Self {
            matcher: String::new(),
            command: String::new(),
            timeout_secs: 10,
        }
    }
}
