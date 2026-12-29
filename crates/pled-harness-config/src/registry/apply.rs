//! Apply a validated value or restore the registry default.

mod runtime;

use pled_harness_types::model::Effort;
use pled_harness_types::state::Mode;
use pled_harness_types::{Config, McpMode};

use super::{
    allowlist, find_entry, instructions, models, network, parse_fusion_pair, parse_transport_args,
    profiles, remote, skills, tool_toggle_key, validate_candidate, voice,
};

pub fn apply_to_config(config: &mut Config, dotted_key: &str, value: &toml::Value) {
    if let Some(name) = tool_toggle_key(dotted_key) {
        if let toml::Value::Boolean(enabled) = value {
            config.tools.entry(name.to_string()).or_default().enabled = *enabled;
        }
        return;
    }
    if allowlist::apply(config, dotted_key, value) {
        return;
    }
    if skills::apply(config, dotted_key, value) {
        return;
    }
    if instructions::apply(config, dotted_key, value) {
        return;
    }
    if network::apply(config, dotted_key, value) {
        return;
    }
    if remote::apply(config, dotted_key, value) {
        return;
    }
    if models::apply(config, dotted_key, value) {
        return;
    }
    if profiles::apply(config, dotted_key, value) {
        return;
    }
    if voice::apply(config, dotted_key, value) {
        return;
    }
    match dotted_key {
        "provider.default" => {
            if let toml::Value::String(s) = value {
                config.provider.default = if s.is_empty() { None } else { Some(s.clone()) };
            }
        }
        "provider.effort" => {
            if let toml::Value::String(s) = value {
                if s.trim().is_empty() {
                    config.provider.effort = None;
                } else if let Some(eff) = Effort::parse(s) {
                    config.provider.effort = Some(eff);
                }
            }
        }
        "provider.stream_idle_secs" => {
            if let toml::Value::Integer(n) = value {
                config.provider.stream_idle_secs = *n as u64;
            }
        }
        "provider.max_retries" => {
            if let toml::Value::Integer(n) = value {
                config.provider.max_retries = *n as u32;
            }
        }
        "provider.max_concurrent" => {
            if let toml::Value::Integer(n) = value {
                config.provider.max_concurrent = *n as u32;
            }
        }
        "provider.catalog_ttl_secs" => {
            if let toml::Value::Integer(n) = value {
                config.provider.catalog_ttl_secs = *n as u64;
            }
        }
        "provider.codex.auto_redeem" => {
            if let toml::Value::Boolean(b) = value {
                config.provider.codex.auto_redeem = *b;
            }
        }
        "provider.codex.min_blocked_minutes" => {
            if let toml::Value::Integer(n) = value {
                config.provider.codex.min_blocked_minutes = *n as u32;
            }
        }
        "provider.codex.keep_credits" => {
            if let toml::Value::Integer(n) = value {
                config.provider.codex.keep_credits = *n as u32;
            }
        }
        "provider.codex.salvage_horizon_hours" => {
            if let toml::Value::Integer(n) = value {
                config.provider.codex.salvage_horizon_hours = *n as u32;
            }
        }
        "transports.claude.command" => {
            if let toml::Value::String(s) = value {
                config.transports.claude.command = s.clone();
            }
        }
        "transports.claude.max_live" => {
            if let toml::Value::Integer(n) = value {
                config.transports.claude.max_live = (*n).max(1) as usize;
            }
        }
        "transports.claude.native_web_search" => {
            if let toml::Value::Boolean(b) = value {
                config.transports.claude.native_web_search = *b;
            }
        }
        "transports.antigravity.command" => {
            if let toml::Value::String(s) = value {
                config.transports.antigravity.command = s.clone();
            }
        }
        "transports.antigravity.args" => match value {
            toml::Value::Array(items) => {
                config.transports.antigravity.args = items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            toml::Value::String(s) => {
                config.transports.antigravity.args = parse_transport_args(s);
            }
            _ => {}
        },
        "transports.antigravity.native_web_search" => {
            if let toml::Value::Boolean(b) = value {
                config.transports.antigravity.native_web_search = *b;
            }
        }
        "transports.antigravity.max_live" => {
            if let toml::Value::Integer(n) = value {
                config.transports.antigravity.max_live = (*n).clamp(1, 32) as usize;
            }
        }
        "transports.antigravity.process_mode" => {
            if let toml::Value::String(s) = value
                && let Some(parsed) = pled_harness_types::AntigravityProcessMode::parse(s)
            {
                config.transports.antigravity.process_mode = parsed;
            }
        }
        "transports.antigravity.mcp_transport" => {
            if let toml::Value::String(s) = value
                && let Some(parsed) = pled_harness_types::AntigravityMcpTransport::parse(s)
            {
                config.transports.antigravity.mcp_transport = parsed;
            }
        }
        "transports.antigravity.cli_dir_name" => {
            if let toml::Value::String(s) = value {
                config.transports.antigravity.cli_dir_name = s.trim().to_string();
            }
        }
        "transports.antigravity.mcp_tool_timeout_secs" => {
            if let toml::Value::Integer(n) = value {
                config.transports.antigravity.mcp_tool_timeout_secs = (*n).clamp(30, 86400) as u32;
            }
        }
        "ui.auto_copy" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.auto_copy = *b;
            }
        }
        "ui.tool_memory_percent" => {
            if let toml::Value::Integer(n) = value {
                config.ui.tool_memory_percent = (*n).clamp(
                    0,
                    i64::from(pled_harness_types::config::TOOL_MEMORY_MAX_PERCENT),
                ) as u8;
            }
        }
        "ui.tool_memory_split_sessions" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.tool_memory_split_sessions = *b;
            }
        }
        "ui.fusion" => match value {
            // The `[ui.fusion]` table `validate_candidate` produces.
            toml::Value::Table(_) => config.ui.fusion = value.clone().try_into().ok(),
            // The one-line form; empty (the default, and a reset) is off. A
            // half-written pair is not a pair, and a half-configured pipeline
            // would silently bill the expensive model for the work.
            toml::Value::String(s) => config.ui.fusion = parse_fusion_pair(s),
            _ => {}
        },
        "ui.language" => {
            if let toml::Value::String(s) = value {
                config.ui.language = s.clone();
            }
        }
        "ui.transcript_cells" => {
            if let toml::Value::Integer(n) = value {
                config.ui.transcript_cells = *n as usize;
            }
        }
        "ui.show_thinking" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.show_thinking = *b;
            }
        }
        "ui.beginner_mode" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.beginner_mode = *b;
            }
        }
        "ui.easter_eggs" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.easter_eggs = *b;
            }
        }
        "ui.notify_after_secs" => {
            if let toml::Value::Integer(n) = value {
                config.ui.notify_after_secs = (*n).max(0) as u64;
            }
        }
        "ui.desktop_notifications" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.desktop_notifications = *b;
            }
        }
        "ui.live_window_title" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.live_window_title = *b;
            }
        }
        "media.image_model" => {
            if let toml::Value::String(s) = value {
                let trimmed = s.trim();
                config.media.image_model = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
        "media.video_model" => {
            if let toml::Value::String(s) = value {
                let trimmed = s.trim();
                config.media.video_model = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
        "media.output_dir" => {
            if let toml::Value::String(s) = value {
                let trimmed = s.trim();
                config.media.output_dir = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
        "media.default_image_size" => {
            if let toml::Value::String(s) = value {
                let trimmed = s.trim();
                config.media.default_image_size =
                    (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
        "media.default_video_duration_secs" => {
            if let toml::Value::Integer(n) = value {
                config.media.default_video_duration_secs = (*n).clamp(1, 60) as u32;
            }
        }
        "plugins.marketplace" => {
            if let toml::Value::String(v) = value {
                config.plugins.marketplace = v.clone();
            }
        }
        "keys.double_shift" => {
            if let toml::Value::Boolean(b) = value {
                config.keys.double_shift = Some(*b);
            }
        }
        "keys.double_shift_ms" => {
            if let toml::Value::Integer(n) = value {
                config.keys.double_shift_ms = Some(*n as u64);
            }
        }
        "ui.folder_picker" => {
            if let toml::Value::String(v) = value
                && let Some(parsed) = pled_harness_types::config::FolderPicker::parse(v)
            {
                config.ui.folder_picker = parsed;
            }
        }
        "ui.new_session_dir" => {
            if let toml::Value::String(v) = value
                && let Some(parsed) = pled_harness_types::config::NewSessionDir::parse(v)
            {
                config.ui.new_session_dir = parsed;
            }
        }
        "ui.new_session_custom_dir" => {
            if let toml::Value::String(v) = value {
                let trimmed = v.trim();
                config.ui.new_session_custom_dir =
                    (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
        "ui.new_session_model" => {
            if let toml::Value::String(v) = value
                && let Some(parsed) = pled_harness_types::config::NewSessionModel::parse(v)
            {
                config.ui.new_session_model = parsed;
            }
        }
        "ui.new_session_custom_model" => {
            if let toml::Value::String(v) = value {
                let trimmed = v.trim();
                config.ui.new_session_custom_model =
                    (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
        "permissions.default_mode" => {
            if let toml::Value::String(s) = value
                && let Some(m) = Mode::parse(s)
            {
                config.permissions.default_mode = m;
            }
        }
        "permissions.allow_catastrophic" => {
            if let toml::Value::Boolean(b) = value {
                config.permissions.allow_catastrophic = *b;
            }
        }
        "permissions.explain_model" => {
            if let toml::Value::String(s) = value {
                config.permissions.explain_model =
                    if s.is_empty() { None } else { Some(s.clone()) };
            }
        }
        "mcp.sampling" => {
            if let toml::Value::Boolean(b) = value {
                config.mcp.sampling = *b;
            }
        }
        "mcp.sampling_max_tokens" => {
            if let toml::Value::Integer(n) = value {
                config.mcp.sampling_max_tokens = *n as u32;
            }
        }
        "mcp.idle_timeout_secs" => {
            if let toml::Value::Integer(n) = value {
                config.mcp.idle_timeout_secs = *n as u64;
            }
        }
        "mcp.mode" => {
            if let toml::Value::String(s) = value
                && let Some(mode) = McpMode::parse(s)
            {
                config.mcp.mode = mode;
            }
        }
        "mcp.cli_threshold_tokens" => {
            if let toml::Value::Integer(n) = value {
                config.mcp.cli_threshold_tokens = *n as u32;
            }
        }
        "session.title_model" => {
            if let toml::Value::String(s) = value {
                config.session.title_model = if s.is_empty() { None } else { Some(s.clone()) };
            }
        }
        "session.effort_decider_model" => {
            if let toml::Value::String(s) = value {
                config.session.effort_decider_model =
                    if s.is_empty() { None } else { Some(s.clone()) };
            }
        }
        "session.history_page" => {
            if let toml::Value::Integer(n) = value {
                config.session.history_page = *n as u32;
            }
        }
        "session.plan_reminders" => {
            if let toml::Value::Boolean(b) = value {
                config.session.plan_reminders = *b;
            }
        }
        "session.plan_reminders_max" => {
            if let toml::Value::Integer(n) = value {
                config.session.plan_reminders_max = *n as u32;
            }
        }
        "zdr" => {
            if let toml::Value::String(s) = value
                && let Some(m) = pled_harness_types::config::ZdrMode::parse(s)
            {
                config.zdr = m;
            }
        }
        "plugins.enabled" => {
            if let toml::Value::Boolean(b) = value {
                config.plugins.enabled = *b;
            }
        }
        "plugins.wasm_memory_mb" => {
            if let toml::Value::Integer(n) = value {
                config.plugins.wasm_memory_mb = *n as u32;
            }
        }
        "plugins.lua_memory_mb" => {
            if let toml::Value::Integer(n) = value {
                config.plugins.lua_memory_mb = *n as u32;
            }
        }
        "plugins.hook_timeout_ms" => {
            if let toml::Value::Integer(n) = value {
                config.plugins.hook_timeout_ms = *n as u64;
            }
        }
        "web.search_backend" => {
            if let toml::Value::String(v) = value
                && let Some(parsed) = pled_harness_types::config::WebSearchBackend::parse(v)
            {
                config.web.search_backend = parsed;
            }
        }
        "web.search_url" => {
            if let toml::Value::String(v) = value {
                let trimmed = v.trim();
                config.web.search_url = (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
        "web.default_num_results" => {
            if let toml::Value::Integer(n) = value {
                config.web.default_num_results = *n as usize;
            }
        }
        "web.request_timeout_secs" => {
            if let toml::Value::Integer(n) = value {
                config.web.request_timeout_secs = *n as u64;
            }
        }
        "read.outline_threshold" => {
            if let toml::Value::Integer(n) = value {
                config.read.outline_threshold = *n as usize;
            }
        }
        "memory.enabled" => {
            if let toml::Value::Boolean(b) = value {
                config.memory.enabled = *b;
            }
        }
        "memory.default_scope" => {
            if let toml::Value::String(s) = value
                && let Some(scope) = pled_harness_types::MemoryDefaultScope::parse(s)
            {
                config.memory.default_scope = scope;
            }
        }
        "memory.embeddings" => {
            if let toml::Value::Boolean(b) = value {
                config.memory.embeddings = *b;
            }
        }
        "update.check" => {
            if let toml::Value::Boolean(b) = value {
                config.update.check = *b;
            }
        }
        "telemetry.enabled" => {
            if let toml::Value::Boolean(b) = value {
                config.telemetry.enabled = *b;
            }
        }
        "telemetry.heartbeat" => {
            if let toml::Value::Boolean(b) = value {
                config.telemetry.heartbeat = *b;
            }
        }
        "update.auto" => {
            if let toml::Value::Boolean(b) = value {
                config.update.auto = *b;
            }
        }
        "update.channel" => {
            if let toml::Value::String(s) = value
                && let Some(ch) = pled_harness_types::UpdateChannel::parse(s)
            {
                config.update.channel = ch;
            }
        }
        _ => runtime::apply(config, dotted_key, value),
    }
}

pub fn reset_in_config(config: &mut Config, dotted_key: &str) {
    if profiles::reset(config, dotted_key) {
        return;
    }
    if let Some(entry) = find_entry(dotted_key)
        && let Ok(val) = validate_candidate(entry, entry.default_value)
    {
        apply_to_config(config, dotted_key, &val);
        return;
    }
    apply_to_config(config, dotted_key, &toml::Value::String(String::new()));
}
