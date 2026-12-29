//! Settings rows of `[roles]` (which tier of model each helper role runs on) and
//! `[privacy]` (the ZDR-only switch), plus the read/apply of `gui.theme`: the
//! GUI's own theme has no generic row, the Theme page edits it.

use pled_harness_types::{Config, RoleTier};

use super::{ApplyMode, SettingEntry, SettingKind};

const fn role(
    dotted_key: &'static str,
    label: &'static str,
    description: &'static str,
    default_value: &'static str,
) -> SettingEntry {
    SettingEntry {
        dotted_key,
        label,
        description,
        section: "roles",
        default_value,
        kind: SettingKind::Enum {
            options: RoleTier::OPTIONS,
        },
        apply: ApplyMode::NextTurn,
    }
}

/// Every row of these sections, in registry order.
pub(super) const ENTRIES: [SettingEntry; 6] = [
    role(
        "roles.subagent",
        "Subagent Tier",
        "Model tier for a subagent that names no model (frontier, standard, flash, nano; session = the session's own model). Picked among the session provider's models; a spawn's own model wins",
        "flash",
    ),
    role(
        "roles.title",
        "Title Tier",
        "Model tier for session titles and other small service calls, when session.title_model is empty",
        "nano",
    ),
    role(
        "roles.compaction",
        "Compaction Tier",
        "Model tier for the compaction summary, when context.compaction_model is empty; one tier up when the model's window cannot hold the history",
        "flash",
    ),
    role(
        "roles.sidekick",
        "Sidekick Tier",
        "Model tier of the Devin Fusion sidekick when you do not pick one yourself",
        "standard",
    ),
    role(
        "roles.effort_decider",
        "Effort Decider Tier",
        "Model tier for selecting reasoning effort before each turn in decider auto-effort mode, when session.effort_decider_model is empty",
        "nano",
    ),
    SettingEntry {
        dotted_key: "privacy.zdr_only",
        label: "ZDR Only",
        description: "Hide models that are not zero-data-retention and refuse requests to them. A model whose policy is unknown counts as not ZDR; local Ollama / LM Studio always count as ZDR. For OpenRouter, requests are routed to ZDR endpoints only. Subscriptions (Claude, ChatGPT login, Antigravity, Devin, coding and token plans) are never ZDR",
        section: "privacy",
        default_value: "false",
        kind: SettingKind::Bool,
        apply: ApplyMode::NextTurn,
    },
];

/// The current value of one of these rows, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    let roles = &config.roles;
    match dotted_key {
        "roles.subagent" => Some(roles.subagent.as_str().to_string()),
        "roles.title" => Some(roles.title.as_str().to_string()),
        "roles.compaction" => Some(roles.compaction.as_str().to_string()),
        "roles.sidekick" => Some(roles.sidekick.as_str().to_string()),
        "roles.effort_decider" => Some(roles.effort_decider.as_str().to_string()),
        "privacy.zdr_only" => Some(config.privacy.zdr_only.to_string()),
        "gui.theme" => Some(config.gui.theme_name().to_string()),
        _ => None,
    }
}

/// Apply `value` when `dotted_key` is one of these rows; `false` for any other key.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    match (dotted_key, value) {
        ("roles.subagent", toml::Value::String(s)) => set_role(&mut config.roles.subagent, s),
        ("roles.title", toml::Value::String(s)) => set_role(&mut config.roles.title, s),
        ("roles.compaction", toml::Value::String(s)) => set_role(&mut config.roles.compaction, s),
        ("roles.sidekick", toml::Value::String(s)) => set_role(&mut config.roles.sidekick, s),
        ("roles.effort_decider", toml::Value::String(s)) => {
            set_role(&mut config.roles.effort_decider, s)
        }
        ("privacy.zdr_only", toml::Value::Boolean(b)) => config.privacy.zdr_only = *b,
        ("gui.theme", toml::Value::String(s)) => {
            config.gui.theme = Some(s.trim().to_string()).filter(|name| !name.is_empty());
        }
        (key, _) => return key == "gui.theme" || ENTRIES.iter().any(|e| e.dotted_key == key),
    }
    true
}

fn set_role(slot: &mut RoleTier, raw: &str) {
    if let Some(tier) = RoleTier::parse(raw) {
        *slot = tier;
    }
}
