//! How long a provider keeps a prompt prefix cached after its last write or reuse —
//! the input of the idle keep-warm / pre-expiry compaction in `pled-harness-core`.
//!
//! Only lifetimes a vendor documents for the request Pled Harness actually sends are
//! listed; everything else is `None`, which leaves the idle feature inert for that
//! model (the user can still set `[context.idle] ttl`).
//!
//! OpenAI (automatic caching, no request field needed; checked 2026-10-19 against
//! developers.openai.com/api/docs/guides/prompt-caching):
//! - GPT-5.6 and later: 30 minutes after the most recent write or reuse.
//! - The extended-retention list (gpt-5.5, gpt-5.4, gpt-5.2, gpt-5.1*, gpt-5,
//!   gpt-5-codex, gpt-4.1), which organizations without Zero Data Retention get by
//!   default: "typically keeps entries available for around 30 minutes and can
//!   retain them for up to 24 hours" — 30 minutes. ZDR organizations default to
//!   `in_memory` instead, invisible from here: they set `ttl = "5m"`.
//! - Every other model: `in_memory`, "around 5 to 10 minutes of inactivity" — the
//!   lower bound, 5 minutes.
//!
//! Anthropic caches only behind explicit `cache_control` breakpoints: 5 minutes from
//! the last write or read with the default marker the Messages wire sends (1 h only
//! when asked, which it does not) — [`ANTHROPIC_TTL`]. Kimi, Z.AI, Gemini, DeepSeek,
//! gateways and local servers document no lifetime for automatic caching: `None`.

use std::sync::Arc;
use std::time::Duration;

use pled_harness_types::{ContentBlock, Message, MessageMeta, Role};

use crate::CompletionRequest;

#[cfg(test)]
#[path = "prompt_cache_tests.rs"]
mod prompt_cache_tests;

/// Output cap of a warm request: the smallest `max_output_tokens` the OpenAI
/// Responses API accepts.
pub const WARM_MAX_OUTPUT_TOKENS: u32 = 16;
/// The trailing user message of a warm request. Fixed, so consecutive warm
/// requests are byte-identical and each one reads the whole prefix back.
pub const WARM_PING_TEXT: &str = "[cache keep-alive ping: reply with OK only, call no tools]";

/// `req` (the cached prefix: the system prompt, tools and history a real turn
/// would send) turned into a keep-warm request: one fixed trailing user message and
/// a minimal output cap. The caller never stores the message nor runs a tool call
/// the reply may carry.
pub fn warm_request(mut req: CompletionRequest) -> CompletionRequest {
    // Default meta (no timestamp): the ping is never stored, and equal pings compare equal.
    req.messages.push(Arc::new(Message {
        role: Role::User,
        content: vec![ContentBlock::Text {
            text: WARM_PING_TEXT.to_string(),
        }],
        meta: MessageMeta::default(),
    }));
    req.max_output_tokens = Some(WARM_MAX_OUTPUT_TOKENS);
    req
}

/// Anthropic's default `cache_control` lifetime (platform.claude.com prompt-caching,
/// checked 2026-12-11).
pub const ANTHROPIC_TTL: Duration = Duration::from_secs(5 * 60);

/// OpenAI `in_memory` retention, lower bound.
pub const OPENAI_IN_MEMORY_TTL: Duration = Duration::from_secs(5 * 60);
/// OpenAI retention for GPT-5.6 and later, and the typical lifetime under
/// extended retention.
pub const OPENAI_30_MIN_TTL: Duration = Duration::from_secs(30 * 60);

/// Models with extended retention (the default for non-ZDR organizations).
const OPENAI_EXTENDED_RETENTION: &[&str] = &[
    "gpt-5.5",
    "gpt-5.5-pro",
    "gpt-5.4",
    "gpt-5.2",
    "gpt-5.1-codex-max",
    "gpt-5.1",
    "gpt-5.1-codex",
    "gpt-5.1-codex-mini",
    "gpt-5.1-chat-latest",
    "gpt-5",
    "gpt-5-codex",
    "gpt-4.1",
];

/// Cache lifetime of an OpenAI model id (`gpt-5.6-codex`, `gpt-4.1-2025-04-14`).
pub fn openai_ttl(model: &str) -> Duration {
    let id = model.trim().to_ascii_lowercase();
    let base = strip_date_suffix(&id);
    let gpt_5_6_or_later = gpt_version(base).is_some_and(|version| version >= (5, 6));
    if gpt_5_6_or_later || OPENAI_EXTENDED_RETENTION.contains(&base) {
        OPENAI_30_MIN_TTL
    } else {
        OPENAI_IN_MEMORY_TTL
    }
}

/// Cache lifetime behind an OpenAI-compatible endpoint, by its host.
pub fn openai_compat_ttl(host: &str, model: &str) -> Option<Duration> {
    match host {
        "api.openai.com" => Some(openai_ttl(model)),
        // OpenRouter passes OpenAI's automatic caching through for `openai/*`, and the
        // `cache_control` markers this wire sets on `anthropic/*` (`compat_cache`).
        "openrouter.ai" => model
            .strip_prefix("openai/")
            .map(openai_ttl)
            .or_else(|| model.starts_with("anthropic/").then_some(ANTHROPIC_TTL)),
        _ => None,
    }
}

/// `gpt-4.1-2025-04-14` → `gpt-4.1`.
fn strip_date_suffix(id: &str) -> &str {
    let bytes = id.as_bytes();
    if bytes.len() > 11 {
        let tail = &bytes[bytes.len() - 11..];
        let shape = tail.iter().enumerate().all(|(i, b)| match i {
            0 | 5 | 8 => *b == b'-',
            _ => b.is_ascii_digit(),
        });
        if shape {
            return &id[..id.len() - 11];
        }
    }
    id
}

/// `gpt-5.6-codex` → `(5, 6)`, `gpt-6` → `(6, 0)`, `gpt-4o` → `(4, 0)`.
fn gpt_version(id: &str) -> Option<(u32, u32)> {
    let rest = id.strip_prefix("gpt-")?;
    let digits = |s: &str| -> (Option<u32>, usize) {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        (s[..end].parse().ok(), end)
    };
    let (major, end) = digits(rest);
    let major = major?;
    let minor = rest[end..]
        .strip_prefix('.')
        .and_then(|after| digits(after).0)
        .unwrap_or(0);
    Some((major, minor))
}
