//! Apply a validated value or restore the registry default.

mod runtime;

use pled_harness_types::model::Effort;
use pled_harness_types::state::Mode;
use pled_harness_types::{Config, McpMode, Ups};

use super::{
    allowlist, find_entry, instructions, models, network, parse_fusion_pair, parse_transport_args,
    profiles, remote, sandbox, skills, tool_toggle_key, validate_candidate,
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
    if sandbox::apply(config, dotted_key, value) {
        return;
    }
    if models::apply(config, dotted_key, value) {
        return;
    }
    if profiles::apply(config, dotted_key, value) {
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
        "ui.ascii_only" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.ascii_only = *b;
            }
        }
        "ui.mouse" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.mouse = *b;
            }
        }
        "ui.auto_copy" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.auto_copy = *b;
            }
        }
        "ui.ups" => match value {
            toml::Value::Integer(n) => config.ui.ups = Ups::Fixed(*n as u16),
            toml::Value::String(s) if s == "dynamic" => config.ui.ups = Ups::Dynamic,
            toml::Value::String(s) if s == "auto" => config.ui.ups = Ups::Auto,
            _ => {}
        },
        "ui.animation" => {
            if let toml::Value::String(s) = value
                && let Some(mode) = pled_harness_types::config::AnimationMode::parse(s)
            {
                config.ui.animation = mode;
            }
        }
        "ui.shimmer" => {
            if let toml::Value::String(s) = value
                && let Some(mode) = pled_harness_types::config::ShimmerMode::parse(s)
            {
                config.ui.shimmer = mode;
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
        "ui.analyze_checkpoint_every" => {
            if let toml::Value::Integer(n) = value {
                config.ui.analyze_checkpoint_every = (*n).max(0) as u32;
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
        "ui.color" => {
            if let toml::Value::String(s) = value {
                config.ui.color = s.clone();
            }
        }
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
        "ui.images" => {
            if let toml::Value::String(s) = value {
                config.ui.images = s.clone();
            }
        }
        "ui.image_max_width" => {
            if let toml::Value::Integer(n) = value
                && let Ok(n) = u16::try_from(*n)
            {
                config.ui.image_max_width = n;
            }
        }
        "ui.image_max_height" => {
            if let toml::Value::Integer(n) = value
                && let Ok(n) = u16::try_from(*n)
            {
                config.ui.image_max_height = n;
            }
        }
        "ui.images_live" => {
            if let toml::Value::Integer(n) = value
                && let Ok(n) = u16::try_from(*n)
            {
                config.ui.images_live = n;
            }
        }
        "ui.image_thumbnails" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.image_thumbnails = *b;
            }
        }
        "ui.image_show_path" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.image_show_path = *b;
            }
        }
        "ui.image_halfblocks" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.image_halfblocks = *b;
            }
        }
        "ui.vim" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.vim = *b;
            }
        }
        "ui.show_thinking" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.show_thinking = *b;
            }
        }
        "ui.easter_eggs" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.easter_eggs = *b;
            }
        }
        "ui.notify" => {
            if let toml::Value::String(s) = value
                && let Some(mode) = pled_harness_types::config::NotifyMode::parse(s)
            {
                config.ui.notify = mode;
            }
        }
        "ui.notify_after_secs" => {
            if let toml::Value::Integer(n) = value {
                config.ui.notify_after_secs = (*n).max(0) as u64;
            }
        }
        "ui.terminal_title" => {
            if let toml::Value::Boolean(b) = value {
                config.ui.terminal_title = *b;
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
        "ui.agent_view" => {
            if let toml::Value::String(v) = value
                && let Some(parsed) = pled_harness_types::config::AgentView::parse(v)
            {
                config.ui.agent_view = parsed;
            }
        }
        "ui.folder_picker" => {
            if let toml::Value::String(v) = value
                && let Some(parsed) = pled_harness_types::config::FolderPicker::parse(v)
            {
                config.ui.folder_picker = parsed;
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
        "theme.name" => {
            if let toml::Value::String(s) = value {
                config.theme.name = s.clone();
            }
        }
        "font.family" => {
            if let toml::Value::String(s) = value {
                config.font.family = if s.is_empty() { None } else { Some(s.clone()) };
            }
        }
        "font.size" => match value {
            toml::Value::Integer(n) => config.font.size = Some(*n as u16),
            toml::Value::String(s) if s.is_empty() => config.font.size = None,
            _ => {}
        },
        "font.weight" => {
            if let toml::Value::String(s) = value {
                config.font.weight = if s.is_empty() { None } else { Some(s.clone()) };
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
        "memory.embedder" => {
            if let toml::Value::String(s) = value
                && let Some(embedder) = pled_harness_types::MemoryEmbedder::parse(s)
            {
                config.memory.embedder = embedder;
            }
        }
        "memory.embedding_model" => {
            if let toml::Value::String(s) = value {
                config.memory.embedding_model = s.trim().to_string();
            }
        }
        "memory.local_model" => {
            if let toml::Value::String(s) = value {
                config.memory.local_model = s.trim().to_string();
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
