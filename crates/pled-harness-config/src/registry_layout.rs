//! Where every registry key sits on the settings screen: its tab, its group
//! inside the tab, and its row order inside the group.
//!
//! [`LAYOUT`] is the one table. Tab order is [`SettingsTab::ALL`], group order
//! is table order, row order is the order of each group's `keys`. A key the
//! registry gains has to be listed here exactly once — `registry_layout_tests`
//! fails on a key with no place, a key placed twice, and a placed key the
//! registry does not know. Adding one is a single string in the right group.

/// One tab of the settings screen, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsTab {
    Appearance,
    Model,
    Input,
    Context,
    Files,
    Shell,
    Tools,
    Providers,
    Network,
    Remote,
    Updates,
    Privacy,
    Disk,
    Plugins,
}

impl SettingsTab {
    /// Every tab, in display order.
    pub const ALL: [SettingsTab; 14] = [
        Self::Appearance,
        Self::Model,
        Self::Input,
        Self::Context,
        Self::Files,
        Self::Shell,
        Self::Tools,
        Self::Providers,
        Self::Network,
        Self::Remote,
        Self::Updates,
        Self::Privacy,
        Self::Disk,
        Self::Plugins,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Model => "Model",
            Self::Input => "Input",
            Self::Context => "Context",
            Self::Files => "Files",
            Self::Shell => "Shell",
            Self::Tools => "Tools",
            Self::Providers => "Providers",
            Self::Network => "Network",
            Self::Remote => "Remote",
            Self::Updates => "Updates",
            Self::Privacy => "Privacy",
            Self::Disk => "Disk",
            Self::Plugins => "Plugins",
        }
    }

    /// Position in [`SettingsTab::ALL`].
    pub fn index(self) -> usize {
        match self {
            Self::Appearance => 0,
            Self::Model => 1,
            Self::Input => 2,
            Self::Context => 3,
            Self::Files => 4,
            Self::Shell => 5,
            Self::Tools => 6,
            Self::Providers => 7,
            Self::Network => 8,
            Self::Remote => 9,
            Self::Updates => 10,
            Self::Privacy => 11,
            Self::Disk => 12,
            Self::Plugins => 13,
        }
    }
}

/// One group of rows inside a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsGroup {
    pub tab: SettingsTab,
    pub name: &'static str,
    /// Dotted registry keys, in row order.
    pub keys: &'static [&'static str],
}

const fn group(
    tab: SettingsTab,
    name: &'static str,
    keys: &'static [&'static str],
) -> SettingsGroup {
    SettingsGroup { tab, name, keys }
}

use SettingsTab::{
    Appearance, Context, Disk, Files, Input, Model, Network, Plugins, Privacy, Providers, Remote,
    Shell, Tools, Updates,
};

/// Every registry key, placed. Groups of one tab stay together and the tabs
/// come in [`SettingsTab::ALL`] order, so a walk of the table is a walk of the
/// screen.
#[rustfmt::skip]
pub static LAYOUT: &[SettingsGroup] = &[
    group(Appearance, "Interface", &["ui.beginner_mode"]),
    group(Appearance, "Transcript", &["ui.show_thinking", "ui.transcript_cells"]),
    group(Appearance, "Motion", &["ui.easter_eggs"]),
    group(Appearance, "Notifications", &["ui.notify_after_secs", "ui.desktop_notifications", "ui.live_window_title"]),
    group(Appearance, "Language", &["ui.language"]),

    group(Model, "Defaults", &["provider.default", "provider.effort", "ui.new_session_model", "ui.new_session_custom_model", "provider.allowed_models"]),
    group(Model, "Fusion", &["ui.fusion"]),
    group(Model, "Role defaults", &["roles.subagent", "roles.title", "roles.compaction", "roles.sidekick", "roles.effort_decider"]),
    group(Model, "Helper models", &["session.title_model", "session.effort_decider_model", "context.compaction_model", "permissions.explain_model"]),
    group(Model, "Frontier profile", &["profiles.frontier.prompt", "profiles.frontier.edit", "profiles.frontier.whole_file_lines", "profiles.frontier.pruning", "profiles.frontier.keep_turns", "profiles.frontier.compact_ceiling", "profiles.frontier.default_effort", "profiles.frontier.counter_line"]),
    group(Model, "Standard profile", &["profiles.standard.prompt", "profiles.standard.edit", "profiles.standard.whole_file_lines", "profiles.standard.pruning", "profiles.standard.keep_turns", "profiles.standard.compact_ceiling", "profiles.standard.default_effort", "profiles.standard.counter_line"]),
    group(Model, "Flash profile", &["profiles.flash.prompt", "profiles.flash.edit", "profiles.flash.whole_file_lines", "profiles.flash.pruning", "profiles.flash.keep_turns", "profiles.flash.compact_ceiling", "profiles.flash.default_effort", "profiles.flash.counter_line"]),
    group(Model, "Nano profile", &["profiles.nano.prompt", "profiles.nano.edit", "profiles.nano.whole_file_lines", "profiles.nano.pruning", "profiles.nano.keep_turns", "profiles.nano.compact_ceiling", "profiles.nano.default_effort", "profiles.nano.counter_line"]),

    group(Input, "Keys", &["keys.double_shift", "keys.double_shift_ms"]),
    group(Input, "Mouse", &["ui.auto_copy"]),
    group(Input, "Voice", &["voice.model", "voice.language", "voice.input_mode", "voice.transport", "voice.auto_send", "voice.max_duration_secs", "voice.device", "voice.noise_suppression", "voice.live_mode", "voice.silence_timeout_ms"]),

    group(Context, "Compaction", &["context.compaction_threshold", "context.compaction_target_ratio", "context.keep_recent_messages", "context.keep_recent_turns", "context.default_context_window"]),
    group(Context, "Idle cache", &["context.idle.mode", "context.idle.warm_for", "context.idle.compact_min_tokens", "context.idle.ttl"]),
    group(Context, "Cost formula", &["context.economy.enabled", "context.economy.time_weight", "context.economy.quota_weight", "context.economy.delegation"]),
    group(Context, "Size caps", &["context.tool_output_cap_chars", "context.injection_cap_chars", "context.injection_budget_chars"]),
    group(Context, "Instructions", &["context.instruction_files", "context.discover_foreign_instructions", "context.instructions_cap_chars"]),
    group(Context, "Memory", &["memory.enabled", "memory.default_scope", "memory.embeddings", "context.memory_cap_chars"]),
    group(Context, "Session", &["session.history_page", "session.plan_reminders", "session.plan_reminders_max"]),

    group(Files, "Reading", &["read.outline_threshold"]),
    group(Files, "Folders", &["ui.folder_picker", "ui.new_session_dir", "ui.new_session_custom_dir"]),

    group(Shell, "Execution", &["exec.yield_after_secs", "exec.default_timeout_secs", "exec.stall_secs", "exec.kill_grace_secs", "exec.max_tasks", "exec.intercept_commands", "exec.strip_co_authored_by"]),
    group(Shell, "Output", &["exec.max_spool_bytes", "exec.tail_bytes"]),
    group(Shell, "Memory ceiling", &["ui.tool_memory_percent", "ui.tool_memory_split_sessions"]),
    group(Shell, "Resource guard", &["resources.enabled", "resources.min_free_percent", "resources.overshoot_mb", "resources.grace_secs", "resources.term_wait_secs", "resources.max_process_percent", "resources.nice", "resources.sample_ms_idle_headroom", "resources.sample_ms_pressure"]),
    group(Shell, "Daemon", &["daemon.idle_timeout_secs", "daemon.socket"]),

    group(Tools, "Built-in tools", &["tools.read.enabled", "tools.write.enabled", "tools.edit.enabled", "tools.bash.enabled", "tools.batch.enabled", "tools.ask_question.enabled", "tools.bg.enabled", "tools.cron.enabled", "tools.monitor.enabled", "tools.grep.enabled", "tools.glob.enabled", "tools.ls.enabled", "tools.plan.enabled", "tools.agent.enabled", "tools.webfetch.enabled", "tools.websearch.enabled", "tools.report_status.enabled", "tools.memory.enabled", "tools.skill.enabled", "tools.skill_search.enabled", "tools.generate_image.enabled", "tools.generate_video.enabled"]),
    group(Tools, "Media", &["media.image_model", "media.video_model", "media.output_dir", "media.default_image_size", "media.default_video_duration_secs"]),
    group(Tools, "Permissions", &["permissions.default_mode", "permissions.allow_catastrophic"]),
    group(Tools, "Subagents", &["agents.max_live", "agents.max_turns", "agents.allow_restricted", "agents.restricted_models"]),
    group(Tools, "Web", &["web.search_backend", "web.search_url", "web.default_num_results", "web.request_timeout_secs"]),
    group(Tools, "MCP", &["mcp.sampling", "mcp.sampling_max_tokens", "mcp.idle_timeout_secs", "mcp.mode", "mcp.cli_threshold_tokens"]),

    group(Providers, "Subscriptions via CLI", &["transports.claude.command", "transports.claude.max_live", "transports.claude.native_web_search", "transports.antigravity.command", "transports.antigravity.args", "transports.antigravity.native_web_search", "transports.antigravity.max_live", "transports.antigravity.process_mode", "transports.antigravity.mcp_transport", "transports.antigravity.cli_dir_name", "transports.antigravity.mcp_tool_timeout_secs"]),
    group(Providers, "Requests", &["provider.stream_idle_secs", "provider.max_retries"]),
    group(Providers, "Concurrency", &["limits.max_provider_concurrency", "provider.max_concurrent"]),
    group(Providers, "Catalog", &["provider.catalog_ttl_secs"]),
    group(Providers, "ChatGPT saved resets", &["provider.codex.auto_redeem", "provider.codex.min_blocked_minutes", "provider.codex.keep_credits", "provider.codex.salvage_horizon_hours"]),
    group(Providers, "Privacy", &["zdr", "privacy.zdr_only"]),

    group(Network, "DNS", &["network.dns.mode", "network.dns.encrypted_only"]),
    group(Network, "Connections", &["network.ip_family", "network.autotune.http1_fallback", "network.autotune.prewarm"]),

    group(Remote, "Remote control", &["remote.enabled", "remote.relay_url", "remote.local_listen"]),

    group(Updates, "Updates", &["update.check", "update.auto", "update.channel"]),

    group(Privacy, "Anonymous usage stats", &["telemetry.enabled", "telemetry.heartbeat"]),

    group(Disk, "Free space", &["resources.min_free_disk_mb", "resources.min_free_disk_percent"]),

    group(Plugins, "Plugins", &["plugins.enabled", "plugins.wasm_memory_mb", "plugins.lua_memory_mb", "plugins.hook_timeout_ms"]),
    group(Plugins, "Marketplace", &["plugins.marketplace"]),
    group(Plugins, "Skills", &["skills.enabled", "skills.pinned", "skills.disabled", "skills.max_listed", "skills.listing_budget_tokens", "skills.auto_pinned", "skills.inline_bytes", "skills.max_body_bytes"]),
];

/// The group a key is placed in, `None` for a key the layout does not list
/// (a plugin or MCP tool toggle, an unknown key).
pub fn placement(dotted_key: &str) -> Option<&'static SettingsGroup> {
    LAYOUT.iter().find(|g| g.keys.contains(&dotted_key))
}

/// The groups of `tab`, in display order.
pub fn tab_groups(tab: SettingsTab) -> impl Iterator<Item = &'static SettingsGroup> {
    LAYOUT.iter().filter(move |g| g.tab == tab)
}
