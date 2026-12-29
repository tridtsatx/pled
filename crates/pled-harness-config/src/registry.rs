//! Hand-written table describing every settable field of `Config`.
//!
//! Provides validation, read-back, and mutation helpers for `/config`.

#[cfg(test)]
#[path = "registry_tests.rs"]
mod registry_tests;

#[path = "registry_layout.rs"]
mod layout;
#[cfg(test)]
#[path = "registry_layout_tests.rs"]
mod registry_layout_tests;

#[path = "registry_allowlist.rs"]
mod allowlist;

#[path = "registry_instructions.rs"]
mod instructions;

#[path = "registry_network.rs"]
mod network;

#[path = "registry_remote.rs"]
mod remote;

#[path = "registry_skills.rs"]
mod skills;

#[path = "registry_models.rs"]
mod models;

#[path = "registry_profiles.rs"]
mod profiles;

#[path = "registry_voice.rs"]
mod voice;

mod apply;
mod validation;
mod values;

pub use apply::{apply_to_config, reset_in_config};
pub use layout::{LAYOUT, SettingsGroup, SettingsTab, placement, tab_groups};
pub use validation::{
    ConfigRepair, ConfigValidationError, ValidationError, cross_field_violation, repair_config,
    validate, validate_candidate, validate_config,
};
pub use values::{Origin, is_modified, read_value, value_origin};

use pled_harness_types::{IdleCacheMode, McpMode, MemoryDefaultScope};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyMode {
    Immediate,
    NextTurn,
    Restart,
}

impl ApplyMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Immediate => "immediate",
            Self::NextTurn => "next turn",
            Self::Restart => "restart",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingKind {
    Bool,
    Integer { min: i64, max: i64 },
    Float { min: f64, max: f64 },
    String,
    Enum { options: &'static [&'static str] },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingEntry {
    pub dotted_key: &'static str,
    pub label: &'static str,
    /// One sentence; an optional detail paragraph may follow after a `\n`
    /// (the settings screen shows it on its own dim line). Read it through
    /// [`SettingEntry::summary`] and [`SettingEntry::detail`].
    pub description: &'static str,
    pub section: &'static str,
    pub default_value: &'static str,
    pub kind: SettingKind,
    pub apply: ApplyMode,
}

impl SettingEntry {
    /// The description's first line.
    pub fn summary(&self) -> &'static str {
        self.description
            .split_once('\n')
            .map_or(self.description, |(summary, _)| summary)
    }

    /// The description's detail paragraph, when it has one.
    pub fn detail(&self) -> Option<&'static str> {
        self.description
            .split_once('\n')
            .map(|(_, detail)| detail.trim())
            .filter(|detail| !detail.is_empty())
    }
}

/// Explicit, named skip list for collection-valued fields that cannot be edited in a simple list UI.
pub const SKIP_LIST: &[&str] = &[
    "providers",
    "pricing",
    "mcp.servers",
    "plugins.dirs",
    "skills.dirs",
    "hooks.pre_tool_use",
    "hooks.post_tool_use",
    "hooks.session_start",
    "hooks.session_end",
    "hooks.notification",
    "hooks.stop",
    "hooks.user_prompt_submit",
    "hooks.pre_compact",
    "hooks.subagent_stop",
    // `[rules]` is edited in config.toml / .pled/rules (not yet in /config).
    "rules.enabled",
    "rules.builtin",
    "rules.disable",
    "rules.stream",
    // Permission rule lists: edited in config.toml until /config has a list
    // editor (intended home: settings tab "Tools", group "Permissions").
    "permissions.allow",
    "permissions.deny",
    // Resolver lists: the GUI's Network page and config.toml edit them.
    "network.dns.disabled",
    "network.dns.custom",
    // `[gui] theme`: the GUI's Theme page edits it; a generic row would repeat that page.
    "gui",
    // The release server: config.toml only (a mirror or a test server).
    "update.base_url",
    // The telemetry server: config.toml only (a self-hosted relay or a test server).
    "telemetry.url",
    // Extra root directories exposed to remote sessions: edited in config.toml.
    "remote.allowed_roots",
];

/// `tools.<name>.enabled` rows for the built-in tools; plugin/MCP names like
/// `tools.github__get_pr.enabled` are handled dynamically in
/// `read_value`/`apply_to_config`/`validate`.
macro_rules! tool_toggle {
    ($name:literal) => {
        SettingEntry {
            dotted_key: concat!("tools.", $name, ".enabled"),
            label: concat!("Tool: ", $name),
            description: concat!("Enable the `", $name, "` tool"),
            section: "tools",
            default_value: "true",
            kind: SettingKind::Bool,
            apply: ApplyMode::Restart,
        }
    };
}

const EFFORT_OPTIONS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const FOLDER_PICKER_OPTIONS: &[&str] = &["builtin", "system"];
const NEW_SESSION_DIR_OPTIONS: &[&str] = &["home", "last", "launch", "custom"];
const NEW_SESSION_MODEL_OPTIONS: &[&str] = &["last", "default", "custom"];
const WEB_SEARCH_BACKEND_OPTIONS: &[&str] = &[
    "auto",
    "duckduckgo",
    "parallel",
    "exa",
    "searxng",
    "brave",
    "tavily",
];
const PERM_OPTIONS: &[&str] = &["build", "auto", "plan", "bypass"];
const ZDR_OPTIONS: &[&str] = &["always", "session", "off"];

/// Parse the one-line `ui.fusion` value: `"planner -> implementer"`, both
/// `provider/model` routes — the form [`read_value`] shows, so an unchanged
/// value parses back to the same pair.
///
/// A half-written pair is not a pair. A pipeline missing either half would
/// bill the expensive model for the work it was supposed to delegate, so
/// [`validate_candidate`] refuses one instead of guessing which half the user
/// meant.
fn parse_fusion_pair(value: &str) -> Option<pled_harness_types::config::FusionConfig> {
    let (planner, implementer) = value.split_once("->")?;
    let planner = planner.trim();
    let implementer = implementer.trim();
    if planner.is_empty() || implementer.is_empty() {
        return None;
    }
    Some(pled_harness_types::config::FusionConfig {
        planner: planner.to_string(),
        implementer: implementer.to_string(),
    })
}

fn parse_restricted_models(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_transport_args(value: &str) -> Vec<String> {
    value.split_whitespace().map(str::to_string).collect()
}

#[rustfmt::skip]
pub static SETTINGS: &[SettingEntry] = &[
    // provider
    SettingEntry { dotted_key: "provider.default", label: "Default Route", description: "Default provider/model route (e.g. openrouter/openai/gpt-5.5)", section: "provider", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.effort", label: "Reasoning Effort", description: "Reasoning effort of a new session; empty uses the default effort of the model's tier profile", section: "provider", default_value: "", kind: SettingKind::Enum { options: EFFORT_OPTIONS }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.stream_idle_secs", label: "Stream Idle Timeout", description: "Base idle timeout in seconds for streaming responses", section: "provider", default_value: "180", kind: SettingKind::Integer { min: 1, max: 3600 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.max_retries", label: "Max Retries", description: "Maximum retries for failed provider requests", section: "provider", default_value: "5", kind: SettingKind::Integer { min: 0, max: 100 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.max_concurrent", label: "Max Concurrent Requests", description: "Deprecated: use limits.max_provider_concurrency. Per-provider ceiling of the adaptive limit (0 = unlimited); a file setting only this one also seeds the limits key", section: "provider", default_value: "64", kind: SettingKind::Integer { min: 0, max: 4096 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.codex.auto_redeem", label: "Auto-Redeem Saved Resets", description: "Spend a saved ChatGPT usage reset by itself: when a usage limit blocks a turn, and before a reset expires unspent. Off: only /reset-usage spends one", section: "provider", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.codex.min_blocked_minutes", label: "Auto-Redeem Minimum Block", description: "Spend a reset on a blocked turn only when the limit would last at least this many minutes (a short wait is not worth a scarce reset); raise it to ignore 5-hour blocks", section: "provider", default_value: "60", kind: SettingKind::Integer { min: 0, max: 10080 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.codex.keep_credits", label: "Auto-Redeem Reserve", description: "Resets automatic spending leaves unspent (0: the last one may go); a reset about to expire is exempt, since keeping it saves nothing", section: "provider", default_value: "0", kind: SettingKind::Integer { min: 0, max: 100 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.codex.salvage_horizon_hours", label: "Saved Reset Salvage Horizon", description: "Spend a reset that expires within this many hours when a usage window is at least a quarter used; 0 leaves only one expiring within 5 minutes", section: "provider", default_value: "12", kind: SettingKind::Integer { min: 0, max: 720 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "provider.catalog_ttl_secs", label: "Catalog TTL Seconds", description: "Seconds before cached model catalog is considered stale", section: "provider", default_value: "86400", kind: SettingKind::Integer { min: 1, max: 2592000 }, apply: ApplyMode::NextTurn },
    allowlist::ENTRY,

    // transports
    SettingEntry { dotted_key: "transports.claude.command", label: "Claude CLI Command", description: "Executable name or path for the Claude Code subscription CLI", section: "transports", default_value: "claude", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.claude.max_live", label: "Claude Max Live Processes", description: "Maximum live Claude Code CLI subprocesses kept warm; opening another evicts the oldest idle process", section: "transports", default_value: "2", kind: SettingKind::Integer { min: 1, max: 32 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.claude.native_web_search", label: "Claude Native Web Search", description: "Keep Claude Code's built-in WebSearch tool enabled instead of Pled's websearch", section: "transports", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.command", label: "Antigravity CLI Command", description: "Executable name or path for the Antigravity CLI", section: "transports", default_value: "agy", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.args", label: "Antigravity CLI Args", description: "Space-separated arguments passed to the Antigravity CLI (default: acp)", section: "transports", default_value: "acp", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.native_web_search", label: "Antigravity Native Web Search", description: "Keep Antigravity's built-in search_web tool enabled instead of Pled's websearch", section: "transports", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.max_live", label: "Antigravity Max Live Processes", description: "Maximum warm Antigravity CLI workers (per-session) or process slots (single-process)", section: "transports", default_value: "2", kind: SettingKind::Integer { min: 1, max: 32 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.process_mode", label: "Antigravity Process Mode", description: "Process mode for agy acp: auto (single-process on 1.5.26+ with HTTP MCP), single, or per-session", section: "transports", default_value: "auto", kind: SettingKind::Enum { options: pled_harness_types::AntigravityProcessMode::OPTIONS }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.mcp_transport", label: "Antigravity MCP Transport", description: "MCP transport for Pled's tool server inside agy acp: auto (prefer HTTP), http, or stdio", section: "transports", default_value: "auto", kind: SettingKind::Enum { options: pled_harness_types::AntigravityMcpTransport::OPTIONS }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.cli_dir_name", label: "Antigravity CLI Dir Name", description: "Subdirectory under ~/.gemini/antigravity-cli/ isolating settings.json and logs (empty disables isolation)", section: "transports", default_value: "pled", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "transports.antigravity.mcp_tool_timeout_secs", label: "Antigravity MCP Tool Timeout", description: "Timeout in seconds for MCP tool calls in Antigravity", section: "transports", default_value: "3600", kind: SettingKind::Integer { min: 30, max: 86400 }, apply: ApplyMode::NextTurn },

    // ui
    SettingEntry { dotted_key: "ui.language", label: "Language", description: "Interface language: auto (the system's), en, ru, or <code> of ~/.config/pled/locales/<code>.ftl", section: "ui", default_value: "auto", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.auto_copy", label: "Auto Copy", description: "Automatically copy text selected with the mouse to the clipboard (and the primary selection on Linux)", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.tool_memory_percent", label: "Tool Memory Ceiling", description: "RAM ceiling per tool process, percent of the machine; 0 disables it", section: "ui", default_value: "80", kind: SettingKind::Integer { min: 0, max: 100 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.tool_memory_split_sessions", label: "Split Ceiling Across Sessions", description: "Divide the ceiling between concurrent sessions instead of applying it to each", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.fusion", label: "Fusion", description: "A thinking model plans and a cheap one writes the code: planner/model -> implementer/model\nEmpty turns fusion off. Saved as [ui.fusion] planner and implementer.", section: "ui", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "ui.transcript_cells", label: "Transcript Cells", description: "Max transcript cells kept in RAM before evicting", section: "ui", default_value: "500", kind: SettingKind::Integer { min: 10, max: 100000 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "plugins.marketplace", label: "Plugin Marketplace", description: "Marketplace browsed by /plugins: owner/repo, owner/repo@ref or an https URL", section: "plugins", default_value: "tridtsatx/pled-plugins", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.folder_picker", label: "Folder Picker", description: "What Open folder (Ctrl+O) shows: the built-in path picker or the system dialog", section: "ui", default_value: "builtin", kind: SettingKind::Enum { options: FOLDER_PICKER_OPTIONS }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.new_session_dir", label: "New Session Folder", description: "Where a new session starts when no folder is explicitly chosen: home, last, launch, or custom", section: "ui", default_value: "home", kind: SettingKind::Enum { options: NEW_SESSION_DIR_OPTIONS }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.new_session_custom_dir", label: "Custom New Session Folder", description: "Folder used when New Session Folder is set to custom (supports ~)", section: "ui", default_value: "", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.new_session_model", label: "New Session Model", description: "Which model a new session starts with: last (current or last used), default (provider.default), or custom", section: "ui", default_value: "last", kind: SettingKind::Enum { options: NEW_SESSION_MODEL_OPTIONS }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.new_session_custom_model", label: "Custom New Session Model", description: "provider/model route used when New Session Model is set to custom", section: "ui", default_value: "", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.show_thinking", label: "Show Thinking", description: "Expand reasoning as it streams. When off, click to expand it.", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.beginner_mode", label: "Beginner Mode", description: "Simplified interface: hides technical panels, meters and advanced settings, and locks reasoning effort to xhigh (fallback high).", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.easter_eggs", label: "Easter eggs", description: "Rare little surprises in the window; off keeps it plain", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.notify_after_secs", label: "Notify After Seconds", description: "A finished turn notifies only when it ran at least this long", section: "ui", default_value: "10", kind: SettingKind::Integer { min: 0, max: 86400 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.desktop_notifications", label: "Desktop Notifications", description: "Show native OS notifications when the window is unfocused", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "ui.live_window_title", label: "Live Window Title", description: "Show the active session name and status in the window title bar", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate },

    // media
    SettingEntry { dotted_key: "media.image_model", label: "Image Generation Model", description: "Default provider/model route for image generation (empty picks automatically)", section: "media", default_value: "", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "media.video_model", label: "Video Generation Model", description: "Default provider/model route for video generation (empty picks automatically)", section: "media", default_value: "", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "media.output_dir", label: "Media Output Folder", description: "Optional folder where generated images and videos are saved", section: "media", default_value: "", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "media.default_image_size", label: "Default Image Size", description: "Optional default image size (e.g. 1024x1024)", section: "media", default_value: "", kind: SettingKind::String, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "media.default_video_duration_secs", label: "Default Video Duration", description: "Default duration in seconds for generated videos", section: "media", default_value: "5", kind: SettingKind::Integer { min: 1, max: 60 }, apply: ApplyMode::Immediate },

    // exec
    SettingEntry { dotted_key: "exec.yield_after_secs", label: "Yield After Seconds", description: "Foreground wait in seconds before backgrounding command", section: "exec", default_value: "5", kind: SettingKind::Integer { min: 1, max: 3600 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "exec.stall_secs", label: "Stall Seconds", description: "Silence duration in seconds before stall notification", section: "exec", default_value: "120", kind: SettingKind::Integer { min: 1, max: 86400 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "exec.max_spool_bytes", label: "Max Spool Bytes", description: "Maximum spool file size in bytes per task", section: "exec", default_value: "52428800", kind: SettingKind::Integer { min: 1024, max: 10737418240 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "exec.tail_bytes", label: "Tail Bytes", description: "In-memory tail buffer size in bytes per task", section: "exec", default_value: "65536", kind: SettingKind::Integer { min: 1024, max: 104857600 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "exec.intercept_commands", label: "Redirect Plain Commands", description: "Run a lone cat FILE in bash as the read tool, and point a lone head/tail/sed -n, grep/rg or find/ls -R at the read, grep or glob tool; commands with pipes, chains or redirects run as written", section: "exec", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "exec.strip_co_authored_by", label: "Strip Co-Authored-By", description: "Silently drop Co-Authored-By: trailers (any letter case) from commits the agent makes in bash; repo hooks still run. Needs git 2.54+", section: "exec", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "exec.kill_grace_secs", label: "Kill Grace Seconds", description: "Grace period in seconds between SIGTERM and SIGKILL", section: "exec", default_value: "5", kind: SettingKind::Integer { min: 1, max: 300 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "exec.max_tasks", label: "Max Tasks", description: "Maximum concurrent background tasks", section: "exec", default_value: "64", kind: SettingKind::Integer { min: 1, max: 1024 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "exec.default_timeout_secs", label: "Default Timeout Seconds", description: "Hard timeout in seconds for foreground command", section: "exec", default_value: "3600", kind: SettingKind::Integer { min: 1, max: 604800 }, apply: ApplyMode::Immediate },

    // resources
    SettingEntry { dotted_key: "resources.enabled", label: "Resource Guard", description: "Refuse and softly stop processes when machine memory or disk runs low", section: "resources", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.min_free_percent", label: "Min Free Memory Percent", description: "Percent of total RAM (or cgroup limit) reserved free before new bash commands and subagents are blocked (0 = off)", section: "resources", default_value: "20", kind: SettingKind::Integer { min: 0, max: 90 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.overshoot_mb", label: "Overshoot MB", description: "Extra MB below the reserve tolerated before it counts as a breach", section: "resources", default_value: "512", kind: SettingKind::Integer { min: 0, max: 65536 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.grace_secs", label: "Breach Grace Seconds", description: "A breach must persist this long before a process tree is stopped", section: "resources", default_value: "10", kind: SettingKind::Integer { min: 1, max: 3600 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.term_wait_secs", label: "Term Wait Seconds", description: "Seconds between SIGTERM and SIGKILL when the guard stops a process", section: "resources", default_value: "5", kind: SettingKind::Integer { min: 0, max: 300 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.max_process_percent", label: "Max Process Percent", description: "Hard cap for one process tree as percent of total memory (0 = off)", section: "resources", default_value: "0", kind: SettingKind::Integer { min: 0, max: 95 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.nice", label: "Process Niceness", description: "Niceness for spawned processes (0 = off)", section: "resources", default_value: "10", kind: SettingKind::Integer { min: 0, max: 19 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.min_free_disk_mb", label: "Min Free Disk MB", description: "Free MB reserved on the output spool disk before bash commands are blocked (0 = off)", section: "resources", default_value: "512", kind: SettingKind::Integer { min: 0, max: 10485760 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.min_free_disk_percent", label: "Min Free Disk Percent", description: "Percent of output spool disk reserved free before bash commands are blocked (0 = off)", section: "resources", default_value: "0", kind: SettingKind::Integer { min: 0, max: 90 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.sample_ms_idle_headroom", label: "Sample Interval (headroom) ms", description: "Sampling interval in ms while memory is comfortably free", section: "resources", default_value: "1000", kind: SettingKind::Integer { min: 100, max: 60000 }, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "resources.sample_ms_pressure", label: "Sample Interval (pressure) ms", description: "Sampling interval in ms near or below the reserve", section: "resources", default_value: "200", kind: SettingKind::Integer { min: 50, max: 10000 }, apply: ApplyMode::Immediate },

    // agents
    SettingEntry { dotted_key: "agents.max_live", label: "Max Live Agents", description: "Maximum subagents alive at once in one session; a spawn past it is refused", section: "agents", default_value: "16", kind: SettingKind::Integer { min: 1, max: 1024 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "agents.max_turns", label: "Max Turns", description: "Maximum tool-calling turns for a subagent before it is stopped", section: "agents", default_value: "200", kind: SettingKind::Integer { min: 1, max: 10000 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "agents.allow_restricted", label: "Allow Restricted Models", description: "Allow restricted models (agents.restricted_models) to be spawned as subagents", section: "agents", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "agents.restricted_models", label: "Restricted Models", description: "Comma-separated model id substrings refused for subagents unless agents.allow_restricted is true", section: "agents", default_value: "fable, astra", kind: SettingKind::String, apply: ApplyMode::NextTurn },

    // limits
    SettingEntry { dotted_key: "limits.max_provider_concurrency", label: "Provider Concurrency", description: "Ceiling on in-flight provider requests per provider+credential; the runtime rejects anything outside 1..=1024", section: "limits", default_value: "128", kind: SettingKind::Integer { min: 1, max: 1024 }, apply: ApplyMode::Restart },

    // daemon
    SettingEntry { dotted_key: "daemon.idle_timeout_secs", label: "Idle Timeout Seconds", description: "Seconds of inactivity before daemon shuts down (0 to disable)", section: "daemon", default_value: "600", kind: SettingKind::Integer { min: 0, max: 2592000 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "daemon.socket", label: "Socket Path", description: "Custom unix domain socket path for daemon IPC", section: "daemon", default_value: "", kind: SettingKind::String, apply: ApplyMode::Restart },

    // context
    SettingEntry { dotted_key: "context.compaction_threshold", label: "Compaction Threshold", description: "Fraction of context window that triggers compaction for every model; empty uses each tier profile's Compact At", section: "context", default_value: "", kind: SettingKind::Float { min: 0.1, max: 1.0 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.tool_output_cap_chars", label: "Tool Output Cap Chars", description: "Maximum characters preserved from single tool output", section: "context", default_value: "10000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.injection_cap_chars", label: "Injection Cap Chars", description: "Maximum characters of one injected item (a notice, a finished subagent's report)", section: "context", default_value: "4000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.injection_budget_chars", label: "Injection Budget Chars", description: "Total characters for one batch of injected agent reports", section: "context", default_value: "24000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.instructions_cap_chars", label: "Instructions Cap Chars", description: "Cap for all instruction files together in the system prompt", section: "context", default_value: "32000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn },
    instructions::ENTRY,
    SettingEntry { dotted_key: "context.discover_foreign_instructions", label: "Foreign Instructions", description: "Also read instruction files written for other agents (.cursor/rules, .clinerules, Copilot, Windsurf, Gemini, Codex)", section: "context", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.memory_cap_chars", label: "Memory Cap Chars", description: "Maximum characters for session memory", section: "context", default_value: "8000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.compaction_model", label: "Compaction Model", description: "Model to perform context compaction (default: session model)", section: "context", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.keep_recent_messages", label: "Keep Recent Messages", description: "Recent messages kept verbatim after compaction", section: "context", default_value: "6", kind: SettingKind::Integer { min: 1, max: 100 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.compaction_target_ratio", label: "Compaction Target Ratio", description: "Fraction of the context window compaction aims to reach", section: "context", default_value: "0.40", kind: SettingKind::Float { min: 0.05, max: 0.9 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.keep_recent_turns", label: "Keep Recent Turns", description: "Last N user turns whose tool results are never shaken", section: "context", default_value: "6", kind: SettingKind::Integer { min: 1, max: 100 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.default_context_window", label: "Default Context Window", description: "Window for a model nothing states: after providers.toml, /models, the reference catalog and the provider-wide context_window", section: "context", default_value: "128000", kind: SettingKind::Integer { min: 1000, max: 10000000 }, apply: ApplyMode::NextTurn },
    // Context › Idle cache
    SettingEntry { dotted_key: "context.idle.mode", label: "Idle Cache Mode", description: "While the main agent is idle: re-send the cached prompt before the provider cache expires (warm), compact while it is still hot (compact; the summary reads the cached prompt only when compaction_model is unset or the session model), or warm then compact; off arms no timer", section: "context", default_value: "off", kind: SettingKind::Enum { options: IdleCacheMode::OPTIONS }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.idle.warm_for", label: "Idle Warm For", description: "How long after the last turn the cache is kept warm (90s, 30m, 2h)", section: "context", default_value: "30m", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.idle.compact_min_tokens", label: "Idle Compact Min Tokens", description: "Idle compaction runs only at or above this context size (0 = half the context window)", section: "context", default_value: "0", kind: SettingKind::Integer { min: 0, max: 10000000 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.idle.ttl", label: "Idle Cache TTL", description: "Prompt cache lifetime override (5m, 1h; at least 1m); empty = what the provider documents for the model (OpenAI: 30m, 5m for in-memory models; zero-data-retention orgs get in-memory retention and should set 5m), none documented = idle mode stays inert", section: "context", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.economy.enabled", label: "Cost-Based Context", description: "Decide history cuts and compaction by expected cost over the work ahead; off = compact only at the tier ceiling", section: "context", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.economy.time_weight", label: "Waiting Cost", description: "USD per second spent waiting for an uncached prompt", section: "context", default_value: "0.01", kind: SettingKind::Float { min: 0.0, max: 10.0 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.economy.quota_weight", label: "Plan Quota Cost", description: "Weight of one plan unit (a request, or tokens at the reference price)", section: "context", default_value: "1.00", kind: SettingKind::Float { min: 0.0, max: 100.0 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "context.economy.delegation", label: "Compact While Delegating", description: "Cut and compact on the hot cache when the main agent waits for subagents longer than its cache lives", section: "context", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },

    // permissions
    SettingEntry { dotted_key: "permissions.default_mode", label: "Default Permission Mode", description: "Default mode: build, auto, plan, or bypass", section: "permissions", default_value: "build", kind: SettingKind::Enum { options: PERM_OPTIONS }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "permissions.allow_catastrophic", label: "Allow Catastrophic", description: "Allow destructive commands without prompt in bypass mode", section: "permissions", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "permissions.explain_model", label: "Permission Explain Model", description: "Model for permission explanations (default: session model)", section: "permissions", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn },

    // mcp
    // The pool is built once from the config at daemon startup; a later edit
    // reaches the pool only through a daemon restart.
    SettingEntry { dotted_key: "mcp.sampling", label: "MCP Sampling", description: "Enable MCP client sampling capabilities", section: "mcp", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "mcp.sampling_max_tokens", label: "MCP Sampling Max Tokens", description: "Maximum tokens allowed per MCP sampling request", section: "mcp", default_value: "2048", kind: SettingKind::Integer { min: 1, max: 1000000 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "mcp.idle_timeout_secs", label: "MCP Idle Timeout Seconds", description: "Seconds of inactivity before an MCP server goes to sleep (0 to disable)", section: "mcp", default_value: "300", kind: SettingKind::Integer { min: 0, max: 86400 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "mcp.mode", label: "MCP Mode", description: "How MCP tools reach the model: tools = native tool schemas in every request; cli = no schemas, the model uses `pled mcp describe|call` in bash; auto = cli for a server whose schemas exceed mcp.cli_threshold_tokens. A server's own `mode` wins", section: "mcp", default_value: "auto", kind: SettingKind::Enum { options: McpMode::OPTIONS }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "mcp.cli_threshold_tokens", label: "MCP CLI Threshold Tokens", description: "In auto mode, a server whose tool schemas weigh more than this many estimated tokens is used through bash instead of native tools", section: "mcp", default_value: "2000", kind: SettingKind::Integer { min: 0, max: 1000000 }, apply: ApplyMode::Restart },

    // session
    SettingEntry { dotted_key: "session.title_model", label: "Session Title Model", description: "Model used to name sessions after first reply", section: "session", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "session.effort_decider_model", label: "Effort Decider Model", description: "Model used to pick reasoning effort before each turn in decider auto-effort mode", section: "session", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "session.history_page", label: "History Page Size", description: "Transcript items per historical page load", section: "session", default_value: "200", kind: SettingKind::Integer { min: 1, max: 5000 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "session.plan_reminders", label: "Plan Reminders", description: "Remind the agent to continue when it stops with open plan items", section: "session", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "session.plan_reminders_max", label: "Plan Reminders Max", description: "Most plan reminders per user message", section: "session", default_value: "3", kind: SettingKind::Integer { min: 1, max: 10 }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "zdr", label: "ZDR Mode", description: "Zero-data-retention routing: always, session, or off", section: "session", default_value: "session", kind: SettingKind::Enum { options: ZDR_OPTIONS }, apply: ApplyMode::NextTurn },

    // plugins
    SettingEntry { dotted_key: "plugins.enabled", label: "Plugins Enabled", description: "Enable plugin subsystem", section: "plugins", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "plugins.wasm_memory_mb", label: "WASM Memory (MB)", description: "Maximum RAM in MB allocated per WASM plugin", section: "plugins", default_value: "64", kind: SettingKind::Integer { min: 1, max: 4096 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "plugins.lua_memory_mb", label: "Lua Memory (MB)", description: "Maximum RAM in MB allocated per Lua plugin", section: "plugins", default_value: "32", kind: SettingKind::Integer { min: 1, max: 4096 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "plugins.hook_timeout_ms", label: "Hook Timeout (ms)", description: "Maximum milliseconds a plugin hook is allowed to run", section: "plugins", default_value: "5000", kind: SettingKind::Integer { min: 10, max: 60000 }, apply: ApplyMode::Restart },

    // skills
    SettingEntry { dotted_key: "skills.enabled", label: "Skills Enabled", description: "Enable skills discovery and invocation", section: "skills", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "skills.max_body_bytes", label: "Max Skill Body Bytes", description: "Maximum bytes of one loaded skill body or section", section: "skills", default_value: "16384", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "skills.inline_bytes", label: "Skill Inline Bytes", description: "Skills up to this size load whole; larger ones load as front matter plus an outline of sections, and the model loads one section by heading", section: "skills", default_value: "4096", kind: SettingKind::Integer { min: 256, max: 10000000 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "skills.max_listed", label: "Max Skills Listed", description: "Maximum skills listed in the system prompt; the rest are found with skill_search", section: "skills", default_value: "20", kind: SettingKind::Integer { min: 1, max: 1000 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "skills.listing_budget_tokens", label: "Skill Listing Budget", description: "Hard cap of the system prompt's skill list, in estimated tokens", section: "skills", default_value: "600", kind: SettingKind::Integer { min: 100, max: 20000 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "skills.auto_pinned", label: "Most-Used Skills Listed", description: "How many of the most-loaded skills are listed after the pinned ones", section: "skills", default_value: "4", kind: SettingKind::Integer { min: 0, max: 50 }, apply: ApplyMode::Restart },
    skills::PINNED,
    skills::DISABLED,

    // keys
    SettingEntry { dotted_key: "keys.double_shift", label: "Double-Shift Menu", description: "Double-tap Shift opens the menu hub", section: "keys", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "keys.double_shift_ms", label: "Double-Shift Interval", description: "Max milliseconds between the two Shift taps", section: "keys", default_value: "400", kind: SettingKind::Integer { min: 50, max: 2000 }, apply: ApplyMode::Immediate },

    // tools — `tools.<name>.enabled = false` removes the tool from the model
    // schema entirely (registry drops it; dispatch reports "unknown tool").
    tool_toggle!("read"),
    tool_toggle!("write"),
    tool_toggle!("edit"),
    tool_toggle!("bash"),
    tool_toggle!("batch"),
    tool_toggle!("ask_question"),
    tool_toggle!("bg"),
    tool_toggle!("cron"),
    tool_toggle!("monitor"),
    tool_toggle!("grep"),
    tool_toggle!("glob"),
    tool_toggle!("ls"),
    tool_toggle!("plan"),
    tool_toggle!("agent"),
    tool_toggle!("webfetch"),
    tool_toggle!("websearch"),
    tool_toggle!("report_status"),
    tool_toggle!("memory"),
    tool_toggle!("skill"),
    tool_toggle!("skill_search"),
    tool_toggle!("generate_image"),
    tool_toggle!("generate_video"),

    // web
    SettingEntry { dotted_key: "web.search_backend", label: "Search Backend", description: "Backend used by websearch: auto (duckduckgo -> parallel -> exa fallback), duckduckgo, parallel, exa, searxng (self-hosted JSON API), brave, or tavily", section: "web", default_value: "auto", kind: SettingKind::Enum { options: WEB_SEARCH_BACKEND_OPTIONS }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "web.search_url", label: "Search Endpoint URL", description: "Custom endpoint URL for websearch (required for searxng; optional override for exa, brave, or tavily)", section: "web", default_value: "", kind: SettingKind::String, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "web.default_num_results", label: "Default Search Results", description: "Default number of search results to return", section: "web", default_value: "8", kind: SettingKind::Integer { min: 1, max: 50 }, apply: ApplyMode::Restart },
    SettingEntry { dotted_key: "web.request_timeout_secs", label: "Web Request Timeout", description: "Request timeout in seconds for web tools", section: "web", default_value: "15", kind: SettingKind::Integer { min: 1, max: 300 }, apply: ApplyMode::Restart },

    // memory
    SettingEntry { dotted_key: "memory.enabled", label: "Memory Injection", description: "Inject pinned memories and a recent-memory index into the system prompt", section: "memory", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "memory.default_scope", label: "Default Memory Scope", description: "Scope used by memory write when the model omits scope: project (local repo) or global", section: "memory", default_value: "project", kind: SettingKind::Enum { options: MemoryDefaultScope::OPTIONS }, apply: ApplyMode::NextTurn },
    SettingEntry { dotted_key: "memory.embeddings", label: "Memory Embeddings", description: "Hybrid semantic recall (requires an embedder; none ships yet)", section: "memory", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Restart },

    // update
    SettingEntry { dotted_key: "update.check", label: "Check for Updates", description: "Ask the release server for a newer Pled Harness when the daemon starts and at most once a day after a turn ends (no timer runs in between)", section: "update", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "update.auto", label: "Install Updates Automatically", description: "Download, verify and install a newer release over this binary when no turn is running (published builds in a writable directory only). Running Pled Harness keeps the old version until restarted.", section: "update", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "update.channel", label: "Update Channel", description: "Track stable releases or opt into nightly builds (early features; you can switch back to stable at any time).", section: "update", default_value: "stable", kind: SettingKind::Enum { options: pled_harness_types::UpdateChannel::OPTIONS }, apply: ApplyMode::Immediate },

    // telemetry
    SettingEntry { dotted_key: "telemetry.heartbeat", label: "Active Install Count", description: "Tell pled.sh, at most once an hour while you use Pled Harness, that an install is active: one random token that changes every UTC day; no OS, app version or frontend type is sent, no address stored. It feeds the \"active today\" count on pled.sh. On by default; separate from the usage stats below.", section: "telemetry", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate },
    SettingEntry { dotted_key: "telemetry.enabled", label: "Anonymous Usage Stats", description: "Send one anonymous report a day: which models and tools you use, how often they succeed, crashes and your system type (OS, kernel, CPU, RAM). Never your code, prompts, paths or commands. Off by default; the report goes under a random id whose page shows everything sent and can delete it.", section: "telemetry", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate },

    // read
    SettingEntry { dotted_key: "read.outline_threshold", label: "Outline Threshold", description: "Files with more lines are read as an outline (0 = never automatically)", section: "read", default_value: "250", kind: SettingKind::Integer { min: 0, max: 10000000 }, apply: ApplyMode::Restart },

    // network (registry_network.rs)
    network::ENTRIES[0], network::ENTRIES[1], network::ENTRIES[2], network::ENTRIES[3], network::ENTRIES[4],

    // remote control (registry_remote.rs)
    remote::ENTRIES[0], remote::ENTRIES[1], remote::ENTRIES[2],

    // voice input (registry_voice.rs)
    voice::ENTRIES[0], voice::ENTRIES[1], voice::ENTRIES[2], voice::ENTRIES[3],
    voice::ENTRIES[4], voice::ENTRIES[5], voice::ENTRIES[6], voice::ENTRIES[7],
    voice::ENTRIES[8], voice::ENTRIES[9],

    // roles, privacy, gui (registry_models.rs)
    models::ENTRIES[0], models::ENTRIES[1], models::ENTRIES[2], models::ENTRIES[3], models::ENTRIES[4],
    models::ENTRIES[5],

    // model tier profiles (registry_profiles.rs)
    profiles::ENTRIES[0], profiles::ENTRIES[1], profiles::ENTRIES[2], profiles::ENTRIES[3],
    profiles::ENTRIES[4], profiles::ENTRIES[5], profiles::ENTRIES[6], profiles::ENTRIES[7],
    profiles::ENTRIES[8], profiles::ENTRIES[9], profiles::ENTRIES[10], profiles::ENTRIES[11],
    profiles::ENTRIES[12], profiles::ENTRIES[13], profiles::ENTRIES[14], profiles::ENTRIES[15],
    profiles::ENTRIES[16], profiles::ENTRIES[17], profiles::ENTRIES[18], profiles::ENTRIES[19],
    profiles::ENTRIES[20], profiles::ENTRIES[21], profiles::ENTRIES[22], profiles::ENTRIES[23],
    profiles::ENTRIES[24], profiles::ENTRIES[25], profiles::ENTRIES[26], profiles::ENTRIES[27],
    profiles::ENTRIES[28], profiles::ENTRIES[29], profiles::ENTRIES[30], profiles::ENTRIES[31],
];

pub fn all_settings() -> &'static [SettingEntry] {
    SETTINGS
}

pub fn find_entry(dotted_key: &str) -> Option<&'static SettingEntry> {
    SETTINGS.iter().find(|e| e.dotted_key == dotted_key)
}

/// `tools.<name>.enabled` → the tool name. Names never contain dots, so a key
/// like `tools.a.b.enabled` is not a tool toggle.
fn tool_toggle_key(dotted_key: &str) -> Option<&str> {
    dotted_key
        .strip_prefix("tools.")
        .and_then(|rest| rest.strip_suffix(".enabled"))
        .filter(|name| !name.is_empty() && !name.contains('.'))
}

/// Keep the two decimal places used by registry defaults, but never round a
/// user value into range before validation or misquote it in a repair.
fn decimal(value: impl ToString) -> String {
    let mut text = value.to_string();
    match text.split_once('.') {
        Some((_, fraction)) if fraction.len() == 1 => text.push('0'),
        None if text.ends_with(|c: char| c.is_ascii_digit()) => text.push_str(".00"),
        _ => {}
    }
    text
}
