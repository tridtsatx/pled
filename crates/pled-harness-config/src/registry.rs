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
#[path = "registry_sandbox.rs"]
mod sandbox;

#[path = "registry_profiles.rs"]
mod profiles;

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

use pled_harness_types::{IdleCacheMode, McpMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyMode {
    Immediate,
    NextTurn,
    Restart,
    RestartClient,
}

impl ApplyMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Immediate => "immediate",
            Self::NextTurn => "next turn",
            Self::Restart => "restart",
            Self::RestartClient => "restart client",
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
    Action { command: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clients {
    Both,
    TuiOnly,
    GuiOnly,
}

impl Clients {
    pub const fn includes_gui(self) -> bool {
        matches!(self, Self::Both | Self::GuiOnly)
    }

    pub const fn includes_tui(self) -> bool {
        matches!(self, Self::Both | Self::TuiOnly)
    }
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
    pub clients: Clients,
}

impl SettingEntry {
    /// Whether this setting should appear in the desktop GUI settings screen.
    pub const fn is_for_gui(&self) -> bool {
        self.clients.includes_gui()
    }

    /// Whether this setting should appear in the terminal TUI settings screen.
    pub const fn is_for_tui(&self) -> bool {
        self.clients.includes_tui()
    }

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
    "plugins.dirs",
    "skills.dirs",
    "hooks.pre_tool_use",
    "hooks.post_tool_use",
    "hooks.session_start",
    "hooks.session_end",
    "hooks.notification",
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
            clients: Clients::Both,
        }
    };
}

const EFFORT_OPTIONS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const COLOR_OPTIONS: &[&str] = &["auto", "truecolor", "ansi"];
const IMAGE_OPTIONS: &[&str] = &["auto", "kitty", "sixel", "iterm2", "halfblocks", "off"];
const AGENT_VIEW_OPTIONS: &[&str] = &["replace", "panel"];
const FOLDER_PICKER_OPTIONS: &[&str] = &["builtin", "system"];
const ANIMATION_OPTIONS: &[&str] = &["smooth", "balanced", "eco"];
const MEMORY_EMBEDDER_OPTIONS: &[&str] = &["off", "provider", "local"];
const SHIMMER_OPTIONS: &[&str] = &["classic", "kitt", "off"];
const NOTIFY_OPTIONS: &[&str] = &["auto", "osc777", "osc9", "bell", "off"];
const PERM_OPTIONS: &[&str] = &["build", "auto", "plan", "bypass"];
const FONT_WEIGHT_OPTIONS: &[&str] = &["", "normal", "bold"];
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
    SettingEntry { dotted_key: "provider.default", label: "Default Route", description: "Default provider/model route (e.g. openrouter/openai/gpt-5.5)", section: "provider", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.effort", label: "Reasoning Effort", description: "Reasoning effort of a new session; empty uses the default effort of the model's tier profile", section: "provider", default_value: "", kind: SettingKind::Enum { options: EFFORT_OPTIONS }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.stream_idle_secs", label: "Stream Idle Timeout", description: "Base idle timeout in seconds for streaming responses", section: "provider", default_value: "180", kind: SettingKind::Integer { min: 1, max: 3600 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.max_retries", label: "Max Retries", description: "Maximum retries for failed provider requests", section: "provider", default_value: "5", kind: SettingKind::Integer { min: 0, max: 100 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.max_concurrent", label: "Max Concurrent Requests", description: "Deprecated: use limits.max_provider_concurrency. Per-provider ceiling of the adaptive limit (0 = unlimited); a file setting only this one also seeds the limits key", section: "provider", default_value: "64", kind: SettingKind::Integer { min: 0, max: 4096 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.codex.auto_redeem", label: "Auto-Redeem Saved Resets", description: "Spend a saved ChatGPT usage reset by itself: when a usage limit blocks a turn, and before a reset expires unspent. Off: only /reset-usage spends one", section: "provider", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.codex.min_blocked_minutes", label: "Auto-Redeem Minimum Block", description: "Spend a reset on a blocked turn only when the limit would last at least this many minutes (a short wait is not worth a scarce reset); raise it to ignore 5-hour blocks", section: "provider", default_value: "60", kind: SettingKind::Integer { min: 0, max: 10080 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.codex.keep_credits", label: "Auto-Redeem Reserve", description: "Resets automatic spending leaves unspent (0: the last one may go); a reset about to expire is exempt, since keeping it saves nothing", section: "provider", default_value: "0", kind: SettingKind::Integer { min: 0, max: 100 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.codex.salvage_horizon_hours", label: "Saved Reset Salvage Horizon", description: "Spend a reset that expires within this many hours when a usage window is at least a quarter used; 0 leaves only one expiring within 5 minutes", section: "provider", default_value: "12", kind: SettingKind::Integer { min: 0, max: 720 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "provider.catalog_ttl_secs", label: "Catalog TTL Seconds", description: "Seconds before cached model catalog is considered stale", section: "provider", default_value: "86400", kind: SettingKind::Integer { min: 1, max: 2592000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    allowlist::ENTRY,

    // transports
    SettingEntry { dotted_key: "transports.claude.command", label: "Claude CLI Command", description: "Executable name or path for the Claude Code subscription CLI", section: "transports", default_value: "claude", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "transports.claude.max_live", label: "Claude Max Live Processes", description: "Maximum live Claude Code CLI subprocesses kept warm; opening another evicts the oldest idle process", section: "transports", default_value: "2", kind: SettingKind::Integer { min: 1, max: 32 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "transports.antigravity.command", label: "Antigravity CLI Command", description: "Executable name or path for the Antigravity CLI", section: "transports", default_value: "agy", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "transports.antigravity.args", label: "Antigravity CLI Args", description: "Space-separated arguments passed to the Antigravity CLI (default: acp)", section: "transports", default_value: "acp", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },

    // ui
    SettingEntry { dotted_key: "ui.language", label: "Language", description: "Interface language: auto (the system's), en, ru, or <code> of ~/.config/pled/locales/<code>.ftl", section: "ui", default_value: "auto", kind: SettingKind::String, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.ascii_only", label: "ASCII Only", description: "Render plain ASCII box drawing and icons", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.mouse", label: "Mouse Support", description: "Enable terminal mouse tracking and scrolling; applied to the live terminal", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.auto_copy", label: "Auto Copy", description: "Automatically copy text selected with the mouse to the clipboard (and the primary selection on Linux)", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.ups", label: "Updates Per Second", description: "Render update rate: auto, dynamic, or fixed 1..=240", section: "ui", default_value: "10", kind: SettingKind::String, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.animation", label: "Animation Mode", description: "Animation clock preset: smooth, balanced, or eco", section: "ui", default_value: "smooth", kind: SettingKind::Enum { options: ANIMATION_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.shimmer", label: "Shimmer Sweep", description: "Light band sweeping across live text: classic, kitt, or off", section: "ui", default_value: "classic", kind: SettingKind::Enum { options: SHIMMER_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.tool_memory_percent", label: "Tool Memory Ceiling", description: "RAM ceiling per tool process, percent of the machine; 0 disables it", section: "ui", default_value: "80", kind: SettingKind::Integer { min: 0, max: 100 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.tool_memory_split_sessions", label: "Split Ceiling Across Sessions", description: "Divide the ceiling between concurrent sessions instead of applying it to each", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.analyze_checkpoint_every", label: "Analyze Checkpoint Interval", description: "Actions between context-quality checkpoints, used with --analyze-mode (0 = off)", section: "ui", default_value: "0", kind: SettingKind::Integer { min: 0, max: 10000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.fusion", label: "Fusion", description: "A thinking model plans and a cheap one writes the code: planner/model -> implementer/model\nEmpty turns fusion off. Saved as [ui.fusion] planner and implementer.", section: "ui", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.color", label: "Color Mode", description: "Terminal color fidelity: auto, truecolor, or ansi", section: "ui", default_value: "auto", kind: SettingKind::Enum { options: COLOR_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.transcript_cells", label: "Transcript Cells", description: "Max transcript cells kept in RAM before evicting", section: "ui", default_value: "500", kind: SettingKind::Integer { min: 10, max: 100000 }, apply: ApplyMode::Immediate, clients: Clients::Both },
    // Images (settings tab Appearance, group Images).
    SettingEntry { dotted_key: "ui.images", label: "Inline images", description: "How images are drawn in the chat. auto probes the terminal at start: kitty graphics → sixel → half blocks.", section: "ui", default_value: "auto", kind: SettingKind::Enum { options: IMAGE_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.image_max_width", label: "Max width", description: "Widest inline image, in terminal columns", section: "ui", default_value: "100", kind: SettingKind::Integer { min: 4, max: 400 }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.image_max_height", label: "Max height", description: "Tallest inline image, in terminal rows", section: "ui", default_value: "20", kind: SettingKind::Integer { min: 2, max: 200 }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.images_live", label: "Images kept live", description: "Newest images drawn with real graphics; older ones fall back to half blocks", section: "ui", default_value: "8", kind: SettingKind::Integer { min: 0, max: 64 }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.image_thumbnails", label: "Paste thumbnails", description: "Show thumbnails of pasted images above the input", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.image_show_path", label: "Show file path in message", description: "Keep a pasted image's @path in the message text next to its chip", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.image_halfblocks", label: "Half-block fallback", description: "Draw half blocks where real graphics cannot be shown; off leaves the space blank", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.vim", label: "Vim Keybindings", description: "Vim modal editing in prompt", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "plugins.marketplace", label: "Plugin Marketplace", description: "Marketplace browsed by /plugins: owner/repo, owner/repo@ref or an https URL", section: "plugins", default_value: "tridtsatx/pled-plugins", kind: SettingKind::String, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.agent_view", label: "Subagent View", description: "Where a selected subagent's chat opens: replace the main chat or split beside it", section: "ui", default_value: "replace", kind: SettingKind::Enum { options: AGENT_VIEW_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.folder_picker", label: "Folder Picker", description: "What Open folder (Ctrl+O) shows: the built-in path picker or the system dialog", section: "ui", default_value: "builtin", kind: SettingKind::Enum { options: FOLDER_PICKER_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::GuiOnly },
    SettingEntry { dotted_key: "ui.show_thinking", label: "Show Thinking", description: "GUI: a streaming thought opens by itself (off: it stays collapsed, click to expand). TUI: reasoning text folded to 6 lines (ctrl+o expands); off shows only the live Thinking line", section: "ui", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "ui.easter_eggs", label: "Easter eggs", description: "Rare little surprises in the window; off keeps it plain", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::GuiOnly },
    // Notifications (settings tab Appearance, group Notifications).
    SettingEntry { dotted_key: "ui.notify", label: "Notifications", description: "Signal a finished turn, a permission or a question while the terminal is unfocused\nauto picks OSC 777, OSC 9 or kitty's OSC 99 from the terminal; every mode but off also rings the bell. Inside tmux it needs allow-passthrough.", section: "ui", default_value: "auto", kind: SettingKind::Enum { options: NOTIFY_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.notify_after_secs", label: "Notify After Seconds", description: "A finished turn notifies only when it ran at least this long", section: "ui", default_value: "10", kind: SettingKind::Integer { min: 0, max: 86400 }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "ui.terminal_title", label: "Window Title", description: "Set the terminal title to the session and its state (working, needs input, idle)", section: "ui", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },

    // exec
    SettingEntry { dotted_key: "exec.yield_after_secs", label: "Yield After Seconds", description: "Foreground wait in seconds before backgrounding command", section: "exec", default_value: "5", kind: SettingKind::Integer { min: 1, max: 3600 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.stall_secs", label: "Stall Seconds", description: "Silence duration in seconds before stall notification", section: "exec", default_value: "120", kind: SettingKind::Integer { min: 1, max: 86400 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.max_spool_bytes", label: "Max Spool Bytes", description: "Maximum spool file size in bytes per task", section: "exec", default_value: "52428800", kind: SettingKind::Integer { min: 1024, max: 10737418240 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.tail_bytes", label: "Tail Bytes", description: "In-memory tail buffer size in bytes per task", section: "exec", default_value: "65536", kind: SettingKind::Integer { min: 1024, max: 104857600 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.intercept_commands", label: "Redirect Plain Commands", description: "Run a lone cat FILE in bash as the read tool, and point a lone head/tail/sed -n, grep/rg or find/ls -R at the read, grep or glob tool; commands with pipes, chains or redirects run as written", section: "exec", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.strip_co_authored_by", label: "Strip Co-Authored-By", description: "Silently drop Co-Authored-By: trailers (any letter case) from commits the agent makes in bash; repo hooks still run. Needs git 2.54+", section: "exec", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.kill_grace_secs", label: "Kill Grace Seconds", description: "Grace period in seconds between SIGTERM and SIGKILL", section: "exec", default_value: "5", kind: SettingKind::Integer { min: 1, max: 300 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.max_tasks", label: "Max Tasks", description: "Maximum concurrent background tasks", section: "exec", default_value: "64", kind: SettingKind::Integer { min: 1, max: 1024 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "exec.default_timeout_secs", label: "Default Timeout Seconds", description: "Hard timeout in seconds for foreground command", section: "exec", default_value: "3600", kind: SettingKind::Integer { min: 1, max: 604800 }, apply: ApplyMode::Restart, clients: Clients::Both },

    // resources
    SettingEntry { dotted_key: "resources.enabled", label: "Resource Guard", description: "Refuse and softly stop processes when machine memory or disk runs low", section: "resources", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.min_free_percent", label: "Min Free Memory Percent", description: "Percent of total memory (or cgroup limit) that must stay free", section: "resources", default_value: "20", kind: SettingKind::Integer { min: 1, max: 90 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.overshoot_mb", label: "Overshoot MB", description: "Extra MB below the reserve tolerated before it counts as a breach", section: "resources", default_value: "512", kind: SettingKind::Integer { min: 0, max: 65536 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.grace_secs", label: "Breach Grace Seconds", description: "A breach must persist this long before a process tree is stopped", section: "resources", default_value: "10", kind: SettingKind::Integer { min: 1, max: 3600 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.term_wait_secs", label: "Term Wait Seconds", description: "Seconds between SIGTERM and SIGKILL when the guard stops a process", section: "resources", default_value: "5", kind: SettingKind::Integer { min: 0, max: 300 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.max_process_percent", label: "Max Process Percent", description: "Hard cap for one process tree as percent of total memory (0 = off)", section: "resources", default_value: "0", kind: SettingKind::Integer { min: 0, max: 95 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.nice", label: "Process Niceness", description: "Niceness for spawned processes (0 = off)", section: "resources", default_value: "10", kind: SettingKind::Integer { min: 0, max: 19 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.min_free_disk_mb", label: "Min Free Disk MB", description: "Free MB required on the output spool directory", section: "resources", default_value: "512", kind: SettingKind::Integer { min: 0, max: 10485760 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.sample_ms_idle_headroom", label: "Sample Interval (headroom) ms", description: "Sampling interval in ms while memory is comfortably free", section: "resources", default_value: "1000", kind: SettingKind::Integer { min: 100, max: 60000 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "resources.sample_ms_pressure", label: "Sample Interval (pressure) ms", description: "Sampling interval in ms near or below the reserve", section: "resources", default_value: "200", kind: SettingKind::Integer { min: 50, max: 10000 }, apply: ApplyMode::Restart, clients: Clients::Both },

    // agents
    SettingEntry { dotted_key: "agents.max_live", label: "Max Live Agents", description: "Maximum subagents alive at once in one session; a spawn past it is refused", section: "agents", default_value: "16", kind: SettingKind::Integer { min: 1, max: 1024 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "agents.max_turns", label: "Max Turns", description: "Maximum tool-calling turns for a subagent before it is stopped", section: "agents", default_value: "200", kind: SettingKind::Integer { min: 1, max: 10000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "agents.allow_restricted", label: "Allow Restricted Models", description: "Allow restricted models (agents.restricted_models) to be spawned as subagents", section: "agents", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "agents.restricted_models", label: "Restricted Models", description: "Comma-separated model id substrings refused for subagents unless agents.allow_restricted is true", section: "agents", default_value: "fable, astra", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },

    // limits
    SettingEntry { dotted_key: "limits.max_provider_concurrency", label: "Provider Concurrency", description: "Ceiling on in-flight provider requests per provider+credential; the runtime rejects anything outside 1..=1024", section: "limits", default_value: "128", kind: SettingKind::Integer { min: 1, max: 1024 }, apply: ApplyMode::Restart, clients: Clients::Both },

    // daemon
    SettingEntry { dotted_key: "daemon.idle_timeout_secs", label: "Idle Timeout Seconds", description: "Seconds of inactivity before daemon shuts down (0 to disable)", section: "daemon", default_value: "600", kind: SettingKind::Integer { min: 0, max: 2592000 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "daemon.socket", label: "Socket Path", description: "Custom unix domain socket path for daemon IPC", section: "daemon", default_value: "", kind: SettingKind::String, apply: ApplyMode::Restart, clients: Clients::Both },

    // context
    SettingEntry { dotted_key: "context.compaction_threshold", label: "Compaction Threshold", description: "Fraction of context window that triggers compaction for every model; empty uses each tier profile's Compact At", section: "context", default_value: "", kind: SettingKind::Float { min: 0.1, max: 1.0 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.tool_output_cap_chars", label: "Tool Output Cap Chars", description: "Maximum characters preserved from single tool output", section: "context", default_value: "16000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.injection_cap_chars", label: "Injection Cap Chars", description: "Maximum characters of one injected item (a notice, a finished subagent's report)", section: "context", default_value: "4000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.injection_budget_chars", label: "Injection Budget Chars", description: "Total characters for one batch of injected agent reports", section: "context", default_value: "24000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.instructions_cap_chars", label: "Instructions Cap Chars", description: "Cap for all instruction files together in the system prompt", section: "context", default_value: "32000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    instructions::ENTRY,
    SettingEntry { dotted_key: "context.discover_foreign_instructions", label: "Foreign Instructions", description: "Also read instruction files written for other agents (.cursor/rules, .clinerules, Copilot, Windsurf, Gemini, Codex)", section: "context", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.memory_cap_chars", label: "Memory Cap Chars", description: "Maximum characters for session memory", section: "context", default_value: "8000", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.compaction_model", label: "Compaction Model", description: "Model to perform context compaction (default: session model)", section: "context", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.keep_recent_messages", label: "Keep Recent Messages", description: "Recent messages kept verbatim after compaction", section: "context", default_value: "6", kind: SettingKind::Integer { min: 1, max: 100 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.compaction_target_ratio", label: "Compaction Target Ratio", description: "Fraction of the context window compaction aims to reach", section: "context", default_value: "0.40", kind: SettingKind::Float { min: 0.05, max: 0.9 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.keep_recent_turns", label: "Keep Recent Turns", description: "Last N user turns whose tool results are never shaken", section: "context", default_value: "6", kind: SettingKind::Integer { min: 1, max: 100 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.default_context_window", label: "Default Context Window", description: "Window for a model nothing states: after providers.toml, /models, the reference catalog and the provider-wide context_window", section: "context", default_value: "128000", kind: SettingKind::Integer { min: 1000, max: 10000000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    // Context › Idle cache
    SettingEntry { dotted_key: "context.idle.mode", label: "Idle Cache Mode", description: "While the main agent is idle: re-send the cached prompt before the provider cache expires (warm), compact while it is still hot (compact; the summary reads the cached prompt only when compaction_model is unset or the session model), or warm then compact; off arms no timer", section: "context", default_value: "off", kind: SettingKind::Enum { options: IdleCacheMode::OPTIONS }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.idle.warm_for", label: "Idle Warm For", description: "How long after the last turn the cache is kept warm (90s, 30m, 2h)", section: "context", default_value: "30m", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.idle.compact_min_tokens", label: "Idle Compact Min Tokens", description: "Idle compaction runs only at or above this context size (0 = half the context window)", section: "context", default_value: "0", kind: SettingKind::Integer { min: 0, max: 10000000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.idle.ttl", label: "Idle Cache TTL", description: "Prompt cache lifetime override (5m, 1h; at least 1m); empty = what the provider documents for the model (OpenAI: 30m, 5m for in-memory models; zero-data-retention orgs get in-memory retention and should set 5m), none documented = idle mode stays inert", section: "context", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.economy.enabled", label: "Cost-Based Context", description: "Decide history cuts and compaction by expected cost over the work ahead; off = compact only at the tier ceiling", section: "context", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.economy.time_weight", label: "Waiting Cost", description: "USD per second spent waiting for an uncached prompt", section: "context", default_value: "0.01", kind: SettingKind::Float { min: 0.0, max: 10.0 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.economy.quota_weight", label: "Plan Quota Cost", description: "Weight of one plan unit (a request, or tokens at the reference price)", section: "context", default_value: "1.00", kind: SettingKind::Float { min: 0.0, max: 100.0 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "context.economy.delegation", label: "Compact While Delegating", description: "Cut and compact on the hot cache when the main agent waits for subagents longer than its cache lives", section: "context", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },

    // permissions
    SettingEntry { dotted_key: "permissions.default_mode", label: "Default Permission Mode", description: "Default mode: build, auto, plan, or bypass", section: "permissions", default_value: "build", kind: SettingKind::Enum { options: PERM_OPTIONS }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "permissions.allow_catastrophic", label: "Allow Catastrophic", description: "Allow destructive commands without prompt in bypass mode", section: "permissions", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "permissions.explain_model", label: "Permission Explain Model", description: "Model for permission explanations (default: session model)", section: "permissions", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },

    // mcp
    SettingEntry { dotted_key: "mcp.servers", label: "MCP Servers", description: "Configured MCP servers (manage with /mcp or /import)", section: "mcp", default_value: "/mcp", kind: SettingKind::Action { command: "/mcp" }, apply: ApplyMode::Restart, clients: Clients::TuiOnly },
    // The pool is built once from the config at daemon startup; a later edit
    // reaches the pool only through a daemon restart.
    SettingEntry { dotted_key: "mcp.sampling", label: "MCP Sampling", description: "Enable MCP client sampling capabilities", section: "mcp", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "mcp.sampling_max_tokens", label: "MCP Sampling Max Tokens", description: "Maximum tokens allowed per MCP sampling request", section: "mcp", default_value: "2048", kind: SettingKind::Integer { min: 1, max: 1000000 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "mcp.idle_timeout_secs", label: "MCP Idle Timeout Seconds", description: "Seconds of inactivity before an MCP server goes to sleep (0 to disable)", section: "mcp", default_value: "300", kind: SettingKind::Integer { min: 0, max: 86400 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "mcp.mode", label: "MCP Mode", description: "How MCP tools reach the model: tools = native tool schemas in every request; cli = no schemas, the model uses `pled mcp describe|call` in bash; auto = cli for a server whose schemas exceed mcp.cli_threshold_tokens. A server's own `mode` wins", section: "mcp", default_value: "auto", kind: SettingKind::Enum { options: McpMode::OPTIONS }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "mcp.cli_threshold_tokens", label: "MCP CLI Threshold Tokens", description: "In auto mode, a server whose tool schemas weigh more than this many estimated tokens is used through bash instead of native tools", section: "mcp", default_value: "2000", kind: SettingKind::Integer { min: 0, max: 1000000 }, apply: ApplyMode::Restart, clients: Clients::Both },

    // session
    SettingEntry { dotted_key: "session.title_model", label: "Session Title Model", description: "Model used to name sessions after first reply", section: "session", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "session.history_page", label: "History Page Size", description: "Transcript items per historical page load", section: "session", default_value: "200", kind: SettingKind::Integer { min: 1, max: 5000 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "session.plan_reminders", label: "Plan Reminders", description: "Remind the agent to continue when it stops with open plan items", section: "session", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "session.plan_reminders_max", label: "Plan Reminders Max", description: "Most plan reminders per user message", section: "session", default_value: "3", kind: SettingKind::Integer { min: 1, max: 10 }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "zdr", label: "ZDR Mode", description: "Zero-data-retention routing: always, session (Alt+Z toggle), or off", section: "session", default_value: "session", kind: SettingKind::Enum { options: ZDR_OPTIONS }, apply: ApplyMode::NextTurn, clients: Clients::Both },

    // plugins
    SettingEntry { dotted_key: "plugins.enabled", label: "Plugins Enabled", description: "Enable plugin subsystem", section: "plugins", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "plugins.wasm_memory_mb", label: "WASM Memory (MB)", description: "Maximum RAM in MB allocated per WASM plugin", section: "plugins", default_value: "64", kind: SettingKind::Integer { min: 1, max: 4096 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "plugins.lua_memory_mb", label: "Lua Memory (MB)", description: "Maximum RAM in MB allocated per Lua plugin", section: "plugins", default_value: "32", kind: SettingKind::Integer { min: 1, max: 4096 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "plugins.hook_timeout_ms", label: "Hook Timeout (ms)", description: "Maximum milliseconds a plugin hook is allowed to run", section: "plugins", default_value: "5000", kind: SettingKind::Integer { min: 10, max: 60000 }, apply: ApplyMode::Restart, clients: Clients::Both },

    // skills
    SettingEntry { dotted_key: "skills.enabled", label: "Skills Enabled", description: "Enable skills discovery and invocation", section: "skills", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "skills.max_body_bytes", label: "Max Skill Body Bytes", description: "Maximum bytes of one loaded skill body or section", section: "skills", default_value: "16384", kind: SettingKind::Integer { min: 100, max: 10000000 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "skills.inline_bytes", label: "Skill Inline Bytes", description: "Skills up to this size load whole; larger ones load as front matter plus an outline of sections, and the model loads one section by heading", section: "skills", default_value: "4096", kind: SettingKind::Integer { min: 256, max: 10000000 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "skills.max_listed", label: "Max Skills Listed", description: "Maximum skills listed in the system prompt; the rest are found with skill_search", section: "skills", default_value: "20", kind: SettingKind::Integer { min: 1, max: 1000 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "skills.listing_budget_tokens", label: "Skill Listing Budget", description: "Hard cap of the system prompt's skill list, in estimated tokens", section: "skills", default_value: "600", kind: SettingKind::Integer { min: 100, max: 20000 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "skills.auto_pinned", label: "Most-Used Skills Listed", description: "How many of the most-loaded skills are listed after the pinned ones", section: "skills", default_value: "4", kind: SettingKind::Integer { min: 0, max: 50 }, apply: ApplyMode::Restart, clients: Clients::Both },
    skills::PINNED,
    skills::DISABLED,

    // theme
    SettingEntry { dotted_key: "theme.name", label: "Theme Name", description: "Active color theme name (use /theme to pick or create)", section: "theme", default_value: "graphite", kind: SettingKind::String, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "theme.overrides", label: "Theme Overrides", description: "Per-role color overrides (customize with /theme)", section: "theme", default_value: "/theme", kind: SettingKind::Action { command: "/theme" }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },

    // font
    SettingEntry { dotted_key: "font.family", label: "Font Family", description: "Terminal font family request; takes effect after restarting the client", section: "font", default_value: "", kind: SettingKind::String, apply: ApplyMode::RestartClient, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "font.size", label: "Font Size", description: "Terminal font size in points; takes effect after restarting the client", section: "font", default_value: "", kind: SettingKind::Integer { min: 4, max: 72 }, apply: ApplyMode::RestartClient, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "font.weight", label: "Font Weight", description: "Terminal font weight: normal or bold", section: "font", default_value: "", kind: SettingKind::Enum { options: FONT_WEIGHT_OPTIONS }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },

    // keys
    SettingEntry { dotted_key: "keys", label: "Keybindings", description: "Action keybindings (customize with /keys)", section: "keys", default_value: "/keys", kind: SettingKind::Action { command: "/keys" }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "keys.double_shift", label: "Double-Shift Menu", description: "Double-tap Shift opens the menu hub", section: "keys", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },
    SettingEntry { dotted_key: "keys.double_shift_ms", label: "Double-Shift Interval", description: "Max milliseconds between the two Shift taps", section: "keys", default_value: "400", kind: SettingKind::Integer { min: 50, max: 2000 }, apply: ApplyMode::Immediate, clients: Clients::TuiOnly },

    // tools — `tools.<name>.enabled = false` removes the tool from the model
    // schema entirely (registry drops it; dispatch reports "unknown tool").
    tool_toggle!("read"),
    tool_toggle!("write"),
    tool_toggle!("edit"),
    tool_toggle!("multi_edit"),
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
    tool_toggle!("memory_write"),
    tool_toggle!("memory_read"),
    tool_toggle!("skill"),
    tool_toggle!("skill_search"),

    // web
    SettingEntry { dotted_key: "web.default_num_results", label: "Default Search Results", description: "Default number of search results to return", section: "web", default_value: "8", kind: SettingKind::Integer { min: 1, max: 50 }, apply: ApplyMode::Restart, clients: Clients::Both },
    SettingEntry { dotted_key: "web.request_timeout_secs", label: "Web Request Timeout", description: "Request timeout in seconds for web tools", section: "web", default_value: "15", kind: SettingKind::Integer { min: 1, max: 300 }, apply: ApplyMode::Restart, clients: Clients::Both },

    // memory
    SettingEntry { dotted_key: "memory.enabled", label: "Memory Injection", description: "Inject pinned memories and a recent-memory index into the system prompt", section: "memory", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "memory.embedder", label: "Memory Embeddings", description: "Semantic recall for memory next to keyword search: off, a provider's embedding model, or a local model\nOff sends and downloads nothing. provider embeds memory text and queries with the model in Embedding Model; local computes them in-process with the model in Local Model, which must be downloaded first (the GUI's Download button, or pled memory download). Switching rebuilds the index.", section: "memory", default_value: "off", kind: SettingKind::Enum { options: MEMORY_EMBEDDER_OPTIONS }, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "memory.embedding_model", label: "Embedding Model", description: "Provider embedding model for memory as provider/model (e.g. opencode-go/text-embedding-3-small)\nUsed when Memory Embeddings is provider. The settings screen lists the catalog models of kind embedding; privacy.zdr_only applies.", section: "memory", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },
    SettingEntry { dotted_key: "memory.local_model", label: "Local Model", description: "Local memory embedding model (empty = potion-base-8M, English, 30 MB, MIT)\nUsed when Memory Embeddings is local. Downloaded only on request: the GUI's Download button, or pled memory download.", section: "memory", default_value: "", kind: SettingKind::String, apply: ApplyMode::NextTurn, clients: Clients::Both },

    // update
    SettingEntry { dotted_key: "update.check", label: "Check for Updates", description: "Ask the release server for a newer Pled Harness when the daemon starts and at most once a day after a turn ends (no timer runs in between)", section: "update", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "update.auto", label: "Install Updates Automatically", description: "Download, verify and install a newer release over this binary when no turn is running (published builds in a writable directory only). Running Pled Harness keeps the old version until restarted.", section: "update", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },

    // telemetry
    SettingEntry { dotted_key: "telemetry.heartbeat", label: "Active Install Count", description: "Tell pled.sh, at most once an hour while you use Pled Harness, that an install is active: one random token that changes every UTC day; no OS, app version or frontend type is sent, no address stored. It feeds the \"active today\" count on pled.sh. On by default; separate from the usage stats below.", section: "telemetry", default_value: "true", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },
    SettingEntry { dotted_key: "telemetry.enabled", label: "Anonymous Usage Stats", description: "Send one anonymous report a day: which models and tools you use, how often they succeed, crashes and your system type (OS, kernel, CPU, RAM). Never your code, prompts, paths or commands. Off by default; the report goes under a random id whose page shows everything sent and can delete it.", section: "telemetry", default_value: "false", kind: SettingKind::Bool, apply: ApplyMode::Immediate, clients: Clients::Both },

    // read
    SettingEntry { dotted_key: "read.outline_threshold", label: "Outline Threshold", description: "Files with more lines are read as an outline (0 = never automatically)", section: "read", default_value: "400", kind: SettingKind::Integer { min: 0, max: 10000000 }, apply: ApplyMode::Restart, clients: Clients::Both },

    // network (registry_network.rs)
    network::ENTRIES[0], network::ENTRIES[1], network::ENTRIES[2], network::ENTRIES[3], network::ENTRIES[4],

    // remote control (registry_remote.rs)
    remote::ENTRIES[0], remote::ENTRIES[1],

    // sandbox (registry_sandbox.rs)
    sandbox::ENTRIES[0], sandbox::ENTRIES[1], sandbox::ENTRIES[2], sandbox::ENTRIES[3],
    sandbox::ENTRIES[4], sandbox::ENTRIES[5], sandbox::ENTRIES[6], sandbox::ENTRIES[7],
    sandbox::ENTRIES[8], sandbox::ENTRIES[9], sandbox::ENTRIES[10], sandbox::ENTRIES[11],
    sandbox::ENTRIES[12], sandbox::ENTRIES[13], sandbox::ENTRIES[14],
    // roles, privacy, gui (registry_models.rs)
    models::ENTRIES[0], models::ENTRIES[1], models::ENTRIES[2], models::ENTRIES[3], models::ENTRIES[4],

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
