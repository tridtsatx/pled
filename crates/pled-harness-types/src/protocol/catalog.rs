//! Provider login, MCP, skill and plugin listings shown to clients.

use serde::{Deserialize, Serialize};

/// One provider row in the `/login` picker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderAuthInfo {
    pub id: String,
    pub display_name: String,
    /// `oauth` | `api_key` | `local`
    pub auth_kind: String,
    /// One line of help: what the provider needs.
    pub detail: String,
    pub recommended: bool,
    pub state: AuthState,
    /// Labels of stored accounts, and which one is active.
    #[serde(default)]
    pub accounts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthState {
    /// Usable right now.
    Configured,
    /// Credentials exist but are expired or rejected.
    NeedsAttention { reason: String },
    /// Nothing stored.
    NotConfigured,
}

/// Stages of a running login flow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LoginStage {
    /// The browser was opened, or could not be and the user should follow the URL.
    OpenUrl {
        url: String,
        opened: bool,
    },
    /// Waiting for the loopback callback.
    Waiting,
    /// Trading the authorization code for tokens.
    Exchanging,
    Done {
        label: String,
    },
    Failed {
        message: String,
    },
}

/// One MCP server as shown in the `/mcp` picker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpServerInfo {
    pub name: String,
    /// `stopped` | `starting` | `ready` | `failed` | `disabled`
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub tools: u32,
    pub resources: u32,
    pub prompts: u32,
    /// Prompt names exposed as `/mcp:<server>:<prompt>`.
    #[serde(default)]
    pub prompt_names: Vec<String>,
    /// True when the server requires OAuth authentication before it can start.
    #[serde(default)]
    pub auth_required: bool,
    /// True when OAuth tokens are stored for this server.
    #[serde(default)]
    pub oauth_signed_in: bool,
}

/// Skills one `Reply::Skills` lists, and the load warnings it carries.
pub const SKILLS_MAX_LISTED: usize = 500;
pub const SKILL_WARNINGS_MAX: usize = 20;
/// A listed skill's description, in chars.
pub const SKILL_DESCRIPTION_MAX_CHARS: usize = 300;

/// A skill the user can run as `/<name>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillInfo {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// One plugin as the `/plugins` picker shows it: loaded into the runtime
/// (`plugin.toml`), installed from a marketplace (`.pled-install.json` +
/// `.claude-plugin/plugin.json`), or both.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    /// `lua` | `wasm`; empty when the plugin is installed but not loaded.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// True when the plugin is live in the runtime; `kind`/`tools`/`commands`
    /// only carry data then.
    #[serde(default)]
    pub loaded: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// Marketplace the plugin was installed from (`owner/repo`); empty for one
    /// dropped into the plugins directory by hand.
    #[serde(default)]
    pub source: String,
    /// Install time in ms since the epoch; 0 when not marketplace-installed.
    #[serde(default)]
    pub installed_at_ms: u64,
    /// MCP server names the plugin manifest declares.
    #[serde(default)]
    pub mcp_servers: Vec<String>,
    /// Skill directories under `<plugin>/skills/`.
    #[serde(default)]
    pub skill_dirs: u32,
    /// Manifest components Pled Harness does not run (`hooks`, `agents`, `commands`).
    #[serde(default)]
    pub unsupported: Vec<String>,
}

impl PluginInfo {
    /// Whether a marketplace install record exists, so `x` can uninstall it.
    pub fn is_installed(&self) -> bool {
        !self.source.is_empty()
    }
}

/// One plugin as the marketplace screen shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketplacePluginInfo {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub category: String,
    /// Which marketplace it came from, in display form.
    #[serde(default)]
    pub marketplace: String,
    #[serde(default)]
    pub installed: bool,
    /// Version installed, when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    #[serde(default)]
    pub update_available: bool,
}

/// Result of a plugin slash command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginCommandOutcome {
    InsertText { text: String },
    SendPrompt { text: String },
    Nothing,
}
