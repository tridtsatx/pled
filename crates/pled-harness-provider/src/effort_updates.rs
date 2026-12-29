//! Cache-safe mid-conversation reasoning-effort update capability matrix and helpers.
//!
//! Only specific vendor/gateway + model combinations accept an in-history effort
//! marker without invalidating the prompt cache (see
//! `docs/superpowers/archive/effort-cache-support.md`).

use std::sync::Arc;

use pled_harness_types::{Effort, Message, ProviderDialect};

/// Anthropic beta header enabling `{"role":"system","content":[],"output_config":{"effort":"..."}}`.
pub const MID_CONVERSATION_OUTPUT_CONFIG_BETA: &str = "mid-conversation-output-config-2026-07-01";

/// Wire shape used to change reasoning effort mid-conversation without busting prompt cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffortUpdateWire {
    /// Anthropic Messages API: `{"role":"system","content":[],"output_config":{"effort":...}}`
    AnthropicOutputConfig,
    /// OpenAI Responses / Codex API: `{"type":"configuration_update","reasoning":{"effort":...}}`
    OpenAiResponsesConfigUpdate,
    /// OpenRouter Chat Completions: `{"role":"system","content":"","configuration_update":{"reasoning":{"effort":...}}}`
    OpenRouterChatConfigUpdate,
}

impl EffortUpdateWire {
    /// Whether an update inserted inside a tool loop takes effect before the next user turn.
    pub fn applies_next_user_turn(self) -> bool {
        match self {
            Self::AnthropicOutputConfig | Self::OpenRouterChatConfigUpdate => true,
            Self::OpenAiResponsesConfigUpdate => false,
        }
    }
}

const ANTHROPIC_MODELS: &[&str] = &[
    "fable-5-1",
    "fable-5-2",
    "mythos-5-1",
    "mythos-5-2",
    "opus-5",
    "sonnet-5-5",
    "haiku-5-5",
];

const OPENROUTER_ANTHROPIC_MODELS: &[&str] = &[
    "fable-5-1",
    "fable-5-2",
    "opus-5",
    "sonnet-5-5",
    "haiku-5-5",
];

const OPENAI_GPT6_MODELS: &[&str] = &[
    "gpt-6-astra",
    "gpt-6-sol",
    "gpt-6-luna",
    "gpt-6-1-sol",
    "gpt-6-1-terra",
    "gpt-6-2-astra",
    "gpt-6-2-sol",
];

const OPENAI_GPT56_MODELS: &[&str] = &["gpt-5-6"];

/// Return the cache-safe mid-conversation effort wire format supported by
/// `(provider_id, base_url, dialect, model)`, or `None` when changing effort
/// would invalidate the prompt cache or be rejected.
pub fn effort_update_wire(
    provider_id: &str,
    base_url: &str,
    dialect: ProviderDialect,
    model: &str,
) -> Option<EffortUpdateWire> {
    let lower = model.trim().to_ascii_lowercase().replace('.', "-");
    if lower.is_empty() {
        return None;
    }
    let provider_lower = provider_id.trim().to_ascii_lowercase();
    let url_lower = base_url.trim().to_ascii_lowercase();

    // OpenRouter must be checked before generic vendor heuristics because it relays
    // both Claude and GPT-6 models over Chat Completions and rejects GPT-5.6 / -pro.
    if provider_lower == "openrouter" || url_lower.contains("openrouter.ai") {
        if has_pro_suffix(&lower) || contains_any(&lower, OPENAI_GPT56_MODELS) {
            return None;
        }
        let is_anthropic = lower.starts_with("anthropic/") || lower.starts_with("claude-");
        let is_openai = lower.starts_with("openai/") || lower.starts_with("gpt-6");
        let bare = lower.split_once('/').map_or(lower.as_str(), |(_, m)| m);
        if is_anthropic && contains_any(bare, OPENROUTER_ANTHROPIC_MODELS) {
            return Some(EffortUpdateWire::OpenRouterChatConfigUpdate);
        }
        if is_openai && contains_any(bare, OPENAI_GPT6_MODELS) {
            return Some(EffortUpdateWire::OpenRouterChatConfigUpdate);
        }
        return None;
    }

    if dialect == ProviderDialect::Anthropic || provider_lower == "anthropic" {
        let is_direct_anthropic = url_lower.is_empty()
            || url::Url::parse(&url_lower)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .is_some_and(|h| h == "api.anthropic.com");
        if !is_direct_anthropic {
            return None;
        }
        return contains_any(&lower, ANTHROPIC_MODELS)
            .then_some(EffortUpdateWire::AnthropicOutputConfig);
    }

    let is_responses_provider = dialect == ProviderDialect::Codex;
    if is_responses_provider {
        if has_pro_suffix(&lower) {
            return None;
        }
        if contains_any(&lower, OPENAI_GPT6_MODELS) || matches_gpt56_direct(&lower) {
            return Some(EffortUpdateWire::OpenAiResponsesConfigUpdate);
        }
        return None;
    }

    None
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn has_pro_suffix(normalized_model: &str) -> bool {
    normalized_model.contains("-pro")
}

fn matches_gpt56_direct(normalized_model: &str) -> bool {
    let bare = normalized_model
        .split_once('/')
        .map_or(normalized_model, |(_, m)| m);
    bare == "gpt-5-6"
        || bare.starts_with("gpt-5-6-luna")
        || bare.starts_with("gpt-5-6-sol")
        || bare.starts_with("gpt-5-6-terra")
}

/// Top-level effort pinned for the whole cached prefix: the `from` value of the
/// earliest `effort_before` marker in history, or `fallback` when none exist.
pub fn pinned_initial_effort(messages: &[Arc<Message>], fallback: Effort) -> Effort {
    messages
        .iter()
        .find_map(|msg| msg.meta.effort_before.map(|upd| upd.from))
        .unwrap_or(fallback)
}

/// Whether any message in history carries a mid-conversation effort transition.
pub fn has_effort_updates(messages: &[Arc<Message>]) -> bool {
    messages.iter().any(|msg| msg.meta.effort_before.is_some())
}

#[cfg(test)]
#[path = "effort_updates_tests.rs"]
mod effort_updates_tests;
