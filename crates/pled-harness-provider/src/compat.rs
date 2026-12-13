//! Per-endpoint wire quirks of OpenAI-compatible providers.
//!
//! One [`Compat`] value describes everything a given endpoint does differently from
//! plain OpenAI `/chat/completions`: the max-token field name, how reasoning is
//! requested, tool-call id restrictions, JSON-schema keywords it rejects, and so on.
//! [`crate::OpenAiCompat`] resolves it from the base URL host, so a user's own config
//! entry pointing at e.g. `api.moonshot.ai` gets the same treatment as the builtin
//! entry. Unknown hosts (Ollama, LM Studio, custom gateways) get [`Compat::DEFAULT`].

use pled_harness_types::Effort;
use serde_json::Value;

#[cfg(test)]
#[path = "compat_tests.rs"]
mod compat_tests;

/// Only where a required non-empty field has no eligible text.
pub(crate) const PLACEHOLDER: &str = ".";

pub(crate) const DEFAULT_REASONING_KEYWORDS: &[&str] = &[
    "gemini",
    "o1",
    "o3",
    "o4",
    "gpt-5",
    "deepseek-r",
    "qwq",
    "thinking",
    "reason",
    "glm-5",
    "kimi-k2",
    "kimi-k3",
    "minimax",
    "gpt-oss",
    "deepseek-v4",
];

/// Name of the output-token limit field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaxTokensField {
    /// `max_tokens` (everything except official OpenAI).
    MaxTokens,
    /// `max_completion_tokens` (official OpenAI; o-series and gpt-5 reject `max_tokens`).
    MaxCompletionTokens,
}

impl MaxTokensField {
    pub fn key(self) -> &'static str {
        match self {
            Self::MaxTokens => "max_tokens",
            Self::MaxCompletionTokens => "max_completion_tokens",
        }
    }
}

/// How a reasoning level is put on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReasoningWire {
    /// The endpoint takes no reasoning control; never send one.
    Unsupported,
    /// `"reasoning_effort": "<level>"` (OpenAI, Gemini).
    ReasoningEffort,
    /// `"reasoning_effort"` on a three-step scale (`low` / `high` / `max`): Kimi K3,
    /// DeepSeek V4, and the Qwen Token Plan gateway (answers 400 `must be one of
    /// 'low', 'high', 'max'` to `medium`). `medium` goes out as `high`.
    ReasoningEffortTiered,
    /// `"reasoning": {"effort": "<level>"}` (OpenRouter).
    ReasoningObject,
    /// Binary `"thinking": {"type": "enabled"}` (Z.AI GLM, Moonshot K2.x).
    ThinkingToggle,
}

/// Endpoint overrides for plaintext thinking history. Gateways can carry several
/// model families with different rules (see `openai_compat::reasoning`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReasoningHistory {
    ByModel,
    Moonshot,
    Zai,
    Alibaba,
    OpenCode,
    OpenRouter,
    Cerebras,
    Fireworks,
}

/// Restrictions on tool-call ids echoed back in history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolIdRule {
    /// Keep only the last `max_len` characters.
    pub max_len: Option<usize>,
    /// Replace everything outside `[A-Za-z0-9_-]` with `_`.
    pub safe_charset: bool,
    /// Ids must be exactly this many ASCII alphanumerics (Mistral: `^[a-zA-Z0-9]{9}$`).
    /// An id that already fits stays; any other becomes a stable base-62 hash of it, so
    /// a call and its result still match. Takes precedence over the two rules above.
    pub hashed_len: Option<usize>,
}

/// Wire quirks of one endpoint family.
#[derive(Clone, Copy, Debug)]
pub struct Compat {
    pub max_tokens_field: MaxTokensField,
    /// Sent when the request carries no limit (Kimi meters TPM on `max_tokens`).
    pub default_max_tokens: Option<u32>,
    pub reasoning: ReasoningWire,
    /// `(model id substring, wire)` pairs checked before [`Compat::reasoning`].
    pub reasoning_overrides: &'static [(&'static str, ReasoningWire)],
    /// Substrings marking reasoning-capable models; `None` = built-in heuristic.
    pub reasoning_hints: Option<&'static [&'static str]>,
    pub tool_id: ToolIdRule,
    /// JSON-schema keywords removed from tool parameters.
    pub strip_schema_keys: &'static [&'static str],
    /// Prefix the `/models` listing adds to ids (`models/` on Gemini).
    pub strip_model_prefix: Option<&'static str>,
    pub reasoning_history: ReasoningHistory,
    /// Assistant tool-call turns must carry non-empty text.
    pub text_for_tool_calls: bool,
    /// Send OpenCode client/session/request headers per request.
    pub opencode_headers: bool,
    /// Model-id prefixes of a gateway that relays Anthropic's `cache_control` on message
    /// parts (`anthropic/` on OpenRouter); empty = no explicit breakpoints are sent.
    pub explicit_cache_prefixes: &'static [&'static str],
    /// `(lower-case id substring, levels)`: the effort ladder of a model family
    /// on this gateway, first match wins. The gateway validates `reasoning_effort`
    /// per model and answers 400 to a level outside it.
    pub effort_ladders: &'static [(&'static str, &'static [Effort])],
}

impl Compat {
    pub const DEFAULT: Compat = Compat {
        max_tokens_field: MaxTokensField::MaxTokens,
        default_max_tokens: None,
        reasoning: ReasoningWire::ReasoningEffort,
        reasoning_overrides: &[],
        reasoning_hints: None,
        tool_id: ToolIdRule {
            max_len: None,
            safe_charset: false,
            hashed_len: None,
        },
        strip_schema_keys: &[],
        strip_model_prefix: None,
        reasoning_history: ReasoningHistory::ByModel,
        text_for_tool_calls: false,
        opencode_headers: false,
        explicit_cache_prefixes: &[],
        effort_ladders: &[],
    };

    /// Compat for the endpoint behind `base_url`, matched on its host.
    pub fn for_base_url(base_url: &str) -> Compat {
        builtin_for_base_url(base_url).map_or(Compat::DEFAULT, |b| b.compat)
    }

    /// The levels `model` takes on this gateway, when [`Compat::effort_ladders`] knows its family.
    pub fn model_ladder(&self, model: &str) -> Option<Vec<Effort>> {
        let lower = model.to_ascii_lowercase();
        self.effort_ladders
            .iter()
            .find(|(needle, _)| lower.contains(needle))
            .map(|(_, levels)| levels.to_vec())
    }

    pub fn reasoning_wire(&self, model: &str) -> ReasoningWire {
        let lower = model.to_ascii_lowercase();
        self.reasoning_overrides
            .iter()
            .find(|(needle, _)| lower.contains(*needle))
            .map(|(_, wire)| *wire)
            .unwrap_or(self.reasoning)
    }

    /// Whether `model` is assumed to support reasoning when nothing is configured.
    pub fn heuristic_reasoning(&self, model: &str) -> bool {
        let lower = model.to_ascii_lowercase();
        let hints = self.reasoning_hints.unwrap_or(DEFAULT_REASONING_KEYWORDS);
        hints.iter().any(|k| lower.contains(*k))
    }

    /// Apply the tool-call id restrictions. Deterministic, so the id on the assistant
    /// message and on the matching tool result stay equal.
    pub fn tool_id(&self, id: &str) -> String {
        if let Some(len) = self.tool_id.hashed_len {
            return hashed_tool_id(id, len);
        }
        let mut out: String = if self.tool_id.safe_charset {
            id.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        } else {
            id.to_string()
        };
        if let Some(max) = self.tool_id.max_len {
            let count = out.chars().count();
            if count > max {
                out = out.chars().skip(count - max).collect();
            }
        }
        out
    }

    /// Tool parameter schema with the rejected keywords removed.
    pub fn clean_schema(&self, schema: &Value) -> Value {
        if self.strip_schema_keys.is_empty() {
            return schema.clone();
        }
        let mut cleaned = schema.clone();
        strip_keys(&mut cleaned, self.strip_schema_keys);
        cleaned
    }

    /// Wire string for `effort` on `wire`, before any user `effort_map` override.
    ///
    /// The level the user chose goes out as such: OpenAI-style `reasoning_effort`
    /// names `xhigh` (gpt-5.x) and gateways in front of Anthropic take `max`;
    /// OpenRouter documents `reasoning.effort` as `max`, `xhigh`, `high`,
    /// `medium`, `low`, `minimal`, `none`
    /// (openrouter.ai/docs/guides/best-practices/reasoning-tokens). An endpoint
    /// that rejects a level gets the next lower one on a retry
    /// (`effort_fallback`), so nothing is collapsed here in advance.
    pub fn effort_str(wire: ReasoningWire, effort: Effort) -> &'static str {
        match wire {
            ReasoningWire::ReasoningEffortTiered => match effort {
                Effort::Low => "low",
                Effort::Medium | Effort::High => "high",
                Effort::XHigh | Effort::Max => "max",
            },
            // `Unsupported` and `ThinkingToggle` send no level; the name is the
            // one `thinking_mode = "always"` falls back to.
            ReasoningWire::Unsupported
            | ReasoningWire::ReasoningEffort
            | ReasoningWire::ReasoningObject
            | ReasoningWire::ThinkingToggle => effort.as_str(),
        }
    }

    /// Model id as Pled Harness should refer to it (listing prefix removed).
    pub fn model_id<'a>(&self, id: &'a str) -> &'a str {
        match self.strip_model_prefix {
            Some(prefix) => id.strip_prefix(prefix).unwrap_or(id),
            None => id,
        }
    }
}

impl Default for Compat {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `id` itself when it is `len` ASCII alphanumerics, else `len` base-62 digits of its
/// 64-bit FNV-1a hash (not `DefaultHasher`: that one is not stable across releases).
/// 64 bits carry about 10 digits; `len` beyond that pads with `0`.
fn hashed_tool_id(id: &str, len: usize) -> String {
    if id.len() == len && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return id.to_string();
    }
    const DIGITS: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    (0..len)
        .map(|_| {
            let digit = DIGITS[(hash % 62) as usize] as char;
            hash /= 62;
            digit
        })
        .collect()
}

fn strip_keys(value: &mut Value, keys: &[&str]) {
    match value {
        Value::Object(map) => {
            for key in keys {
                map.remove(*key);
            }
            for child in map.values_mut() {
                strip_keys(child, keys);
            }
        }
        Value::Array(items) => {
            for child in items.iter_mut() {
                strip_keys(child, keys);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// Lower-cased host of `url` without scheme, credentials, port or path.
/// The builtin provider serving `base_url`, matched on its host.
pub fn builtin_for_base_url(base_url: &str) -> Option<&'static crate::builtin::BuiltinProvider> {
    let host = host_of(base_url);
    crate::builtin::builtin_providers().find(|b| b.hosts.iter().any(|h| *h == host))
}

pub(crate) fn host_of(url: &str) -> String {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("");
    host.to_ascii_lowercase()
}
