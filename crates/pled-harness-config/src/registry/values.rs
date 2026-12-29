//! Read effective setting values and identify their origin.

use pled_harness_types::Config;
use pled_harness_types::model::Effort;

use super::{
    SettingEntry, allowlist, decimal, instructions, models, network, profiles, remote, skills,
    tool_toggle_key, voice,
};

#[cfg(test)]
#[path = "values_tests.rs"]
mod values_tests;

pub fn read_value(config: &Config, dotted_key: &str) -> Option<String> {
    if let Some(name) = tool_toggle_key(dotted_key) {
        return Some(config.tool_enabled(name).to_string());
    }
    if let Some(value) = allowlist::read(config, dotted_key) {
        return Some(value);
    }
    if let Some(value) = skills::read(config, dotted_key) {
        return Some(value);
    }
    if let Some(value) = instructions::read(config, dotted_key) {
        return Some(value);
    }
    if let Some(value) = network::read(config, dotted_key) {
        return Some(value);
    }
    if let Some(value) = remote::read(config, dotted_key) {
        return Some(value);
    }
    if let Some(value) = models::read(config, dotted_key) {
        return Some(value);
    }
    if let Some(value) = profiles::read(config, dotted_key) {
        return Some(value);
    }
    if let Some(value) = voice::read(config, dotted_key) {
        return Some(value);
    }
    match dotted_key {
        "provider.default" => Some(config.provider.default.clone().unwrap_or_default()),
        "provider.effort" => Some(
            config
                .provider
                .effort
                .map_or("", Effort::as_str)
                .to_string(),
        ),
        "provider.stream_idle_secs" => Some(config.provider.stream_idle_secs.to_string()),
        "provider.max_retries" => Some(config.provider.max_retries.to_string()),
        "provider.max_concurrent" => Some(config.provider.max_concurrent.to_string()),
        "provider.catalog_ttl_secs" => Some(config.provider.catalog_ttl_secs.to_string()),
        "provider.codex.auto_redeem" => Some(config.provider.codex.auto_redeem.to_string()),
        "provider.codex.min_blocked_minutes" => {
            Some(config.provider.codex.min_blocked_minutes.to_string())
        }
        "provider.codex.keep_credits" => Some(config.provider.codex.keep_credits.to_string()),
        "provider.codex.salvage_horizon_hours" => {
            Some(config.provider.codex.salvage_horizon_hours.to_string())
        }
        "transports.claude.command" => Some(config.transports.claude.command.clone()),
        "transports.claude.max_live" => Some(config.transports.claude.max_live.to_string()),
        "transports.claude.native_web_search" => {
            Some(config.transports.claude.native_web_search.to_string())
        }
        "transports.antigravity.command" => Some(config.transports.antigravity.command.clone()),
        "transports.antigravity.args" => Some(config.transports.antigravity.args.join(" ")),
        "transports.antigravity.native_web_search" => {
            Some(config.transports.antigravity.native_web_search.to_string())
        }
        "transports.antigravity.max_live" => {
            Some(config.transports.antigravity.max_live.to_string())
        }
        "transports.antigravity.process_mode" => Some(
            config
                .transports
                .antigravity
                .process_mode
                .as_str()
                .to_string(),
        ),
        "transports.antigravity.mcp_transport" => Some(
            config
                .transports
                .antigravity
                .mcp_transport
                .as_str()
                .to_string(),
        ),
        "transports.antigravity.cli_dir_name" => {
            Some(config.transports.antigravity.cli_dir_name.clone())
        }
        "transports.antigravity.mcp_tool_timeout_secs" => Some(
            config
                .transports
                .antigravity
                .mcp_tool_timeout_secs
                .to_string(),
        ),
        "ui.language" => Some(config.ui.language.clone()),
        "ui.auto_copy" => Some(config.ui.auto_copy.to_string()),
        "ui.tool_memory_percent" => Some(config.ui.tool_memory_percent.to_string()),
        "ui.tool_memory_split_sessions" => Some(config.ui.tool_memory_split_sessions.to_string()),
        "ui.fusion" => Some(
            config
                .ui
                .fusion
                .as_ref()
                .map(|f| format!("{} -> {}", f.planner, f.implementer))
                .unwrap_or_default(),
        ),
        "ui.transcript_cells" => Some(config.ui.transcript_cells.to_string()),
        "ui.show_thinking" => Some(config.ui.show_thinking.to_string()),
        "ui.beginner_mode" => Some(config.ui.beginner_mode.to_string()),
        "ui.notify_after_secs" => Some(config.ui.notify_after_secs.to_string()),
        "ui.desktop_notifications" => Some(config.ui.desktop_notifications.to_string()),
        "ui.live_window_title" => Some(config.ui.live_window_title.to_string()),
        "media.image_model" => Some(config.media.image_model.clone().unwrap_or_default()),
        "media.video_model" => Some(config.media.video_model.clone().unwrap_or_default()),
        "media.output_dir" => Some(config.media.output_dir.clone().unwrap_or_default()),
        "media.default_image_size" => {
            Some(config.media.default_image_size.clone().unwrap_or_default())
        }
        "media.default_video_duration_secs" => {
            Some(config.media.default_video_duration_secs.to_string())
        }
        "ui.easter_eggs" => Some(config.ui.easter_eggs.to_string()),
        "ui.folder_picker" => Some(config.ui.folder_picker.as_str().to_string()),
        "ui.new_session_dir" => Some(config.ui.new_session_dir.as_str().to_string()),
        "ui.new_session_custom_dir" => {
            Some(config.ui.new_session_custom_dir.clone().unwrap_or_default())
        }
        "ui.new_session_model" => Some(config.ui.new_session_model.as_str().to_string()),
        "ui.new_session_custom_model" => Some(
            config
                .ui
                .new_session_custom_model
                .clone()
                .unwrap_or_default(),
        ),
        "plugins.marketplace" => Some(config.plugins.marketplace.clone()),
        "exec.yield_after_secs" => Some(config.exec.yield_after_secs.to_string()),
        "exec.stall_secs" => Some(config.exec.stall_secs.to_string()),
        "exec.max_spool_bytes" => Some(config.exec.max_spool_bytes.to_string()),
        "exec.tail_bytes" => Some(config.exec.tail_bytes.to_string()),
        "exec.intercept_commands" => Some(config.exec.intercept_commands.to_string()),
        "exec.strip_co_authored_by" => Some(config.exec.strip_co_authored_by.to_string()),
        "exec.kill_grace_secs" => Some(config.exec.kill_grace_secs.to_string()),
        "exec.max_tasks" => Some(config.exec.max_tasks.to_string()),
        "exec.default_timeout_secs" => Some(config.exec.default_timeout_secs.to_string()),
        "resources.enabled" => Some(config.resources.enabled.to_string()),
        "resources.min_free_percent" => Some(config.resources.min_free_percent.to_string()),
        "resources.overshoot_mb" => Some(config.resources.overshoot_mb.to_string()),
        "resources.grace_secs" => Some(config.resources.grace_secs.to_string()),
        "resources.term_wait_secs" => Some(config.resources.term_wait_secs.to_string()),
        "resources.max_process_percent" => Some(config.resources.max_process_percent.to_string()),
        "resources.nice" => Some(config.resources.nice.to_string()),
        "resources.min_free_disk_mb" => Some(config.resources.min_free_disk_mb.to_string()),
        "resources.min_free_disk_percent" => {
            Some(config.resources.min_free_disk_percent.to_string())
        }
        "resources.sample_ms_idle_headroom" => {
            Some(config.resources.sample_ms_idle_headroom.to_string())
        }
        "resources.sample_ms_pressure" => Some(config.resources.sample_ms_pressure.to_string()),
        "agents.max_live" => Some(config.agents.max_live.to_string()),
        "agents.max_turns" => Some(config.agents.max_turns.to_string()),
        "agents.allow_restricted" => Some(config.agents.allow_restricted.to_string()),
        "agents.restricted_models" => Some(config.agents.restricted_models.join(", ")),
        "limits.max_provider_concurrency" => {
            Some(config.limits.max_provider_concurrency.to_string())
        }
        "daemon.idle_timeout_secs" => Some(config.daemon.idle_timeout_secs.to_string()),
        "daemon.socket" => Some(
            config
                .daemon
                .socket
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
        ),
        "context.compaction_threshold" => Some(
            config
                .context
                .compaction_threshold
                .map(decimal)
                .unwrap_or_default(),
        ),
        "context.tool_output_cap_chars" => Some(config.context.tool_output_cap_chars.to_string()),
        "context.injection_cap_chars" => Some(config.context.injection_cap_chars.to_string()),
        "context.injection_budget_chars" => Some(config.context.injection_budget_chars.to_string()),
        "context.instructions_cap_chars" => Some(config.context.instructions_cap_chars.to_string()),
        "context.discover_foreign_instructions" => {
            Some(config.context.discover_foreign_instructions.to_string())
        }
        "context.memory_cap_chars" => Some(config.context.memory_cap_chars.to_string()),
        "context.compaction_model" => {
            Some(config.context.compaction_model.clone().unwrap_or_default())
        }
        "context.keep_recent_messages" => Some(config.context.keep_recent_messages.to_string()),
        "context.compaction_target_ratio" => Some(decimal(config.context.compaction_target_ratio)),
        "context.keep_recent_turns" => Some(config.context.keep_recent_turns.to_string()),
        "context.default_context_window" => Some(config.context.default_context_window.to_string()),
        "context.idle.mode" => Some(config.context.idle.mode.as_str().to_string()),
        "context.idle.warm_for" => Some(config.context.idle.warm_for.clone()),
        "context.idle.compact_min_tokens" => {
            Some(config.context.idle.compact_min_tokens.to_string())
        }
        "context.idle.ttl" => Some(config.context.idle.ttl.clone()),
        "context.economy.enabled" => Some(config.context.economy.enabled.to_string()),
        "context.economy.time_weight" => Some(decimal(config.context.economy.time_weight)),
        "context.economy.quota_weight" => Some(decimal(config.context.economy.quota_weight)),
        "context.economy.delegation" => Some(config.context.economy.delegation.to_string()),
        "permissions.default_mode" => Some(config.permissions.default_mode.as_str().to_string()),
        "permissions.allow_catastrophic" => Some(config.permissions.allow_catastrophic.to_string()),
        "permissions.explain_model" => {
            Some(config.permissions.explain_model.clone().unwrap_or_default())
        }
        "mcp.sampling" => Some(config.mcp.sampling.to_string()),
        "mcp.sampling_max_tokens" => Some(config.mcp.sampling_max_tokens.to_string()),
        "mcp.idle_timeout_secs" => Some(config.mcp.idle_timeout_secs.to_string()),
        "mcp.mode" => Some(config.mcp.mode.as_str().to_string()),
        "mcp.cli_threshold_tokens" => Some(config.mcp.cli_threshold_tokens.to_string()),
        "session.title_model" => Some(config.session.title_model.clone().unwrap_or_default()),
        "session.effort_decider_model" => Some(
            config
                .session
                .effort_decider_model
                .clone()
                .unwrap_or_default(),
        ),
        "session.history_page" => Some(config.session.history_page.to_string()),
        "session.plan_reminders" => Some(config.session.plan_reminders.to_string()),
        "session.plan_reminders_max" => Some(config.session.plan_reminders_max.to_string()),
        "zdr" => Some(config.zdr.as_str().to_string()),
        "plugins.enabled" => Some(config.plugins.enabled.to_string()),
        "plugins.wasm_memory_mb" => Some(config.plugins.wasm_memory_mb.to_string()),
        "plugins.lua_memory_mb" => Some(config.plugins.lua_memory_mb.to_string()),
        "plugins.hook_timeout_ms" => Some(config.plugins.hook_timeout_ms.to_string()),
        "skills.enabled" => Some(config.skills.enabled.to_string()),
        "skills.max_body_bytes" => Some(config.skills.max_body_bytes.to_string()),
        "skills.inline_bytes" => Some(config.skills.inline_bytes.to_string()),
        "skills.max_listed" => Some(config.skills.max_listed.to_string()),
        "skills.listing_budget_tokens" => Some(config.skills.listing_budget_tokens.to_string()),
        "skills.auto_pinned" => Some(config.skills.auto_pinned.to_string()),
        "keys.double_shift" => Some(config.keys.double_shift_enabled().to_string()),
        "keys.double_shift_ms" => Some(config.keys.double_shift_threshold_ms().to_string()),
        "web.search_backend" => Some(config.web.search_backend.as_str().to_string()),
        "web.search_url" => Some(config.web.search_url.clone().unwrap_or_default()),
        "web.default_num_results" => Some(config.web.default_num_results.to_string()),
        "web.request_timeout_secs" => Some(config.web.request_timeout_secs.to_string()),
        "memory.enabled" => Some(config.memory.enabled.to_string()),
        "memory.default_scope" => Some(config.memory.default_scope.as_str().to_string()),
        "memory.embeddings" => Some(config.memory.embeddings.to_string()),
        "update.check" => Some(config.update.check.to_string()),
        "update.auto" => Some(config.update.auto.to_string()),
        "update.channel" => Some(config.update.channel.as_str().to_string()),
        "telemetry.enabled" => Some(config.telemetry.enabled.to_string()),
        "telemetry.heartbeat" => Some(config.telemetry.heartbeat.to_string()),
        "read.outline_threshold" => Some(config.read.outline_threshold.to_string()),
        _ => None,
    }
}

pub fn is_modified(config: &Config, entry: &SettingEntry) -> bool {
    read_value(config, entry.dotted_key).as_deref() != Some(entry.default_value)
}

/// Where a setting's effective value came from — the `origin` line of the
/// Settings detail card (§5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Nothing overrides it — the registry `default_value` is in effect.
    Default,
    /// Set in the user config (`config.toml` or a split sibling).
    Global,
    /// Set by a project-level config. Reserved: Pled Harness has no project config
    /// layer yet, so nothing returns this today.
    Project,
    /// Forced by an environment variable (`PLED_MODEL`, `PLED_EFFORT`,
    /// `PLED_MODE`) — env wins over every file.
    Env,
}

impl Origin {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Global => "global",
            Self::Project => "project",
            Self::Env => "env",
        }
    }
}

/// The env var owning a dotted key, when the key is env-overridable — the same
/// mapping `apply_env_overrides` applies on load.
fn env_key(dotted_key: &str) -> Option<&'static str> {
    match dotted_key {
        "provider.default" => Some("PLED_MODEL"),
        "provider.effort" => Some("PLED_EFFORT"),
        "permissions.default_mode" => Some("PLED_MODE"),
        _ => None,
    }
}

/// Where `entry`'s effective value came from (§5.1). A live env override wins
/// over files; short of that, a value differing from the registry default must
/// have come from the user config — the only settings file Pled Harness has today.
pub fn value_origin(config: &Config, entry: &SettingEntry) -> Origin {
    value_origin_with(config, entry, |var| std::env::var_os(var).is_some())
}

/// [`value_origin`] with the environment injected — tests pass a lookup
/// instead of touching the real process environment.
fn value_origin_with(
    config: &Config,
    entry: &SettingEntry,
    env_set: impl Fn(&str) -> bool,
) -> Origin {
    if env_key(entry.dotted_key).is_some_and(&env_set) {
        return Origin::Env;
    }
    if is_modified(config, entry) {
        Origin::Global
    } else {
        Origin::Default
    }
}
