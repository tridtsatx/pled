//! Apply execution, resource, agent, daemon, context and skill limits.

use std::path::PathBuf;

use pled_harness_types::{Config, IdleCacheMode};

use crate::registry::parse_restricted_models;

pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) {
    match dotted_key {
        "skills.enabled" => {
            if let toml::Value::Boolean(b) = value {
                config.skills.enabled = *b;
            }
        }
        "skills.max_body_bytes" => {
            if let toml::Value::Integer(n) = value {
                config.skills.max_body_bytes = *n as usize;
            }
        }
        "skills.inline_bytes" => {
            if let toml::Value::Integer(n) = value {
                config.skills.inline_bytes = *n as usize;
            }
        }
        "skills.max_listed" => {
            if let toml::Value::Integer(n) = value {
                config.skills.max_listed = *n as usize;
            }
        }
        "skills.listing_budget_tokens" => {
            if let toml::Value::Integer(n) = value {
                config.skills.listing_budget_tokens = *n as usize;
            }
        }
        "skills.auto_pinned" => {
            if let toml::Value::Integer(n) = value {
                config.skills.auto_pinned = *n as usize;
            }
        }
        "exec.yield_after_secs" => {
            if let toml::Value::Integer(n) = value {
                config.exec.yield_after_secs = *n as u64;
            }
        }
        "exec.stall_secs" => {
            if let toml::Value::Integer(n) = value {
                config.exec.stall_secs = *n as u64;
            }
        }
        "exec.max_spool_bytes" => {
            if let toml::Value::Integer(n) = value {
                config.exec.max_spool_bytes = *n as u64;
            }
        }
        "exec.tail_bytes" => {
            if let toml::Value::Integer(n) = value {
                config.exec.tail_bytes = *n as usize;
            }
        }
        "exec.intercept_commands" => {
            if let toml::Value::Boolean(b) = value {
                config.exec.intercept_commands = *b;
            }
        }
        "exec.strip_co_authored_by" => {
            if let toml::Value::Boolean(b) = value {
                config.exec.strip_co_authored_by = *b;
            }
        }
        "exec.kill_grace_secs" => {
            if let toml::Value::Integer(n) = value {
                config.exec.kill_grace_secs = *n as u64;
            }
        }
        "exec.max_tasks" => {
            if let toml::Value::Integer(n) = value {
                config.exec.max_tasks = *n as usize;
            }
        }
        "exec.default_timeout_secs" => {
            if let toml::Value::Integer(n) = value {
                config.exec.default_timeout_secs = *n as u64;
            }
        }
        "resources.enabled" => {
            if let toml::Value::Boolean(b) = value {
                config.resources.enabled = *b;
            }
        }
        "resources.min_free_percent" => {
            if let toml::Value::Integer(n) = value {
                config.resources.min_free_percent = *n as u8;
            }
        }
        "resources.overshoot_mb" => {
            if let toml::Value::Integer(n) = value {
                config.resources.overshoot_mb = *n as u64;
            }
        }
        "resources.grace_secs" => {
            if let toml::Value::Integer(n) = value {
                config.resources.grace_secs = *n as u64;
            }
        }
        "resources.term_wait_secs" => {
            if let toml::Value::Integer(n) = value {
                config.resources.term_wait_secs = *n as u64;
            }
        }
        "resources.max_process_percent" => {
            if let toml::Value::Integer(n) = value {
                config.resources.max_process_percent = *n as u8;
            }
        }
        "resources.nice" => {
            if let toml::Value::Integer(n) = value {
                config.resources.nice = *n as i32;
            }
        }
        "resources.min_free_disk_mb" => {
            if let toml::Value::Integer(n) = value {
                config.resources.min_free_disk_mb = *n as u64;
            }
        }
        "resources.min_free_disk_percent" => {
            if let toml::Value::Integer(n) = value {
                config.resources.min_free_disk_percent = *n as u8;
            }
        }
        "resources.sample_ms_idle_headroom" => {
            if let toml::Value::Integer(n) = value {
                config.resources.sample_ms_idle_headroom = *n as u64;
            }
        }
        "resources.sample_ms_pressure" => {
            if let toml::Value::Integer(n) = value {
                config.resources.sample_ms_pressure = *n as u64;
            }
        }
        "agents.max_live" => {
            if let toml::Value::Integer(n) = value {
                config.agents.max_live = *n as usize;
            }
        }
        "agents.max_turns" => {
            if let toml::Value::Integer(n) = value {
                config.agents.max_turns = *n as u32;
            }
        }
        "agents.allow_restricted" => {
            if let toml::Value::Boolean(b) = value {
                config.agents.allow_restricted = *b;
            }
        }
        "agents.restricted_models" => match value {
            toml::Value::Array(items) => {
                config.agents.restricted_models = items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            toml::Value::String(s) => {
                config.agents.restricted_models = parse_restricted_models(s);
            }
            _ => {}
        },
        "limits.max_provider_concurrency" => {
            if let toml::Value::Integer(value) = value {
                config.limits.max_provider_concurrency = *value as u32;
            }
        }
        "daemon.idle_timeout_secs" => {
            if let toml::Value::Integer(n) = value {
                config.daemon.idle_timeout_secs = *n as u64;
            }
        }
        "daemon.socket" => {
            if let toml::Value::String(s) = value {
                config.daemon.socket = if s.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(s))
                };
            }
        }
        "context.compaction_threshold" => match value {
            toml::Value::Float(f) => config.context.compaction_threshold = Some(*f as f32),
            toml::Value::String(s) if s.trim().is_empty() => {
                config.context.compaction_threshold = None;
            }
            _ => {}
        },
        "context.tool_output_cap_chars" => {
            if let toml::Value::Integer(n) = value {
                config.context.tool_output_cap_chars = *n as usize;
            }
        }
        "context.injection_cap_chars" => {
            if let toml::Value::Integer(n) = value {
                config.context.injection_cap_chars = *n as usize;
            }
        }
        "context.injection_budget_chars" => {
            if let toml::Value::Integer(n) = value {
                config.context.injection_budget_chars = *n as usize;
            }
        }
        "context.instructions_cap_chars" => {
            if let toml::Value::Integer(n) = value {
                config.context.instructions_cap_chars = *n as usize;
            }
        }
        "context.discover_foreign_instructions" => {
            if let toml::Value::Boolean(b) = value {
                config.context.discover_foreign_instructions = *b;
            }
        }
        "context.memory_cap_chars" => {
            if let toml::Value::Integer(n) = value {
                config.context.memory_cap_chars = *n as usize;
            }
        }
        "context.compaction_model" => {
            if let toml::Value::String(s) = value {
                config.context.compaction_model = if s.is_empty() { None } else { Some(s.clone()) };
            }
        }
        "context.keep_recent_messages" => {
            if let toml::Value::Integer(n) = value {
                config.context.keep_recent_messages = *n as usize;
            }
        }
        "context.compaction_target_ratio" => {
            if let toml::Value::Float(f) = value {
                config.context.compaction_target_ratio = *f as f32;
            }
        }
        "context.keep_recent_turns" => {
            if let toml::Value::Integer(n) = value {
                config.context.keep_recent_turns = *n as usize;
            }
        }
        "context.default_context_window" => {
            if let toml::Value::Integer(n) = value {
                config.context.default_context_window = *n as u32;
            }
        }
        "context.idle.mode" => {
            if let toml::Value::String(s) = value
                && let Some(mode) = IdleCacheMode::parse(s)
            {
                config.context.idle.mode = mode;
            }
        }
        "context.idle.warm_for" => {
            if let toml::Value::String(s) = value {
                config.context.idle.warm_for = s.clone();
            }
        }
        "context.idle.compact_min_tokens" => {
            if let toml::Value::Integer(n) = value {
                config.context.idle.compact_min_tokens = *n as u32;
            }
        }
        "context.idle.ttl" => {
            if let toml::Value::String(s) = value {
                config.context.idle.ttl = s.clone();
            }
        }
        "context.economy.enabled" => {
            if let toml::Value::Boolean(b) = value {
                config.context.economy.enabled = *b;
            }
        }
        "context.economy.time_weight" => {
            if let toml::Value::Float(f) = value {
                config.context.economy.time_weight = *f;
            }
        }
        "context.economy.quota_weight" => {
            if let toml::Value::Float(f) = value {
                config.context.economy.quota_weight = *f;
            }
        }
        "context.economy.delegation" => {
            if let toml::Value::Boolean(b) = value {
                config.context.economy.delegation = *b;
            }
        }
        _ => {}
    }
}
