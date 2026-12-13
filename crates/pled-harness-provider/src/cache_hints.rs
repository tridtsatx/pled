//! What the vendors document about their prompt caches: the static priors behind
//! [`Provider::cache_profile_hint`](crate::Provider::cache_profile_hint). The calibration
//! of the economy overrides them with measurements; nothing here is measured.
//!
//! How each wire treats [`CompletionRequest::cache_breakpoints`] and
//! [`CompletionRequest::history_cut_at`]:
//!
//! | wire / vendor            | cache                          | `cache_breakpoints`            | `history_cut_at` |
//! |--------------------------|--------------------------------|--------------------------------|------------------|
//! | Anthropic Messages       | explicit, 4 breakpoints        | sent, newest 2 kept            | thinking after the cut dropped |
//! | OpenRouter `anthropic/*` | explicit, 4 breakpoints        | sent on user/system messages; the tail by the request-level automatic breakpoint | ignored (no thinking blocks are sent) |
//! | OpenRouter `google/*`    | explicit, last breakpoint only | ignored (one marker would not help the prefix) | ignored |
//! | Qwen DashScope           | implicit, or explicit (+25 % writes, exclusive with implicit) | ignored: explicit mode changes the bill | ignored |
//! | OpenAI chat / Responses  | implicit, 128-token steps      | ignored                        | Responses drops encrypted reasoning from an explicit cut on |
//! | Gemini (OpenAI layer)    | implicit, exact token          | ignored                        | ignored |
//! | DeepSeek                 | implicit, best effort          | ignored                        | every kept tool-call turn carries `reasoning_content` already |
//! | others                   | unknown                        | ignored                        | ignored |
//!
//! Sources, checked 2026-12-11:
//! - Anthropic: platform.claude.com/docs/en/build-with-claude/prompt-caching and `/thinking`
//! - OpenRouter: openrouter.ai/docs/guides/best-practices/prompt-caching
//! - DashScope: alibabacloud.com/help/en/model-studio/context-cache
//! - OpenAI: developers.openai.com/api/docs/guides/prompt-caching (see also [`crate::prompt_cache`])
//! - Gemini: ai.google.dev/gemini-api/docs/caching
//! - DeepSeek: api-docs.deepseek.com/guides/kv_cache and `/guides/thinking_mode`

use pled_harness_types::{CacheGranularity, CacheProfile, MidEditLoss};

use crate::compat::host_of;
use crate::prompt_cache::openai_ttl;

/// Anthropic's limit of cache breakpoints per request.
pub const ANTHROPIC_MAX_BREAKPOINTS: u32 = 4;
/// How many content blocks before a breakpoint Anthropic looks for an earlier entry.
pub const ANTHROPIC_LOOKBACK_BLOCKS: u32 = 20;

/// Anthropic: 5 minutes, or 1 hour at a higher write price; breakpoints only.
///
/// `mid_edit` is `Rejected`: a thinking block that no longer matches what the model
/// produced is refused, and the blocks after a cut have to be removed (the request
/// builder does it when `history_cut_at` is set).
pub fn anthropic(model: &str) -> CacheProfile {
    CacheProfile {
        ttl_secs: Some(300),
        ttl_long_secs: Some(3600),
        granularity: CacheGranularity::Breakpoints {
            lookback_blocks: ANTHROPIC_LOOKBACK_BLOCKS,
            max_breakpoints: ANTHROPIC_MAX_BREAKPOINTS,
        },
        min_cacheable_tokens: anthropic_min_tokens(model),
        mid_edit: MidEditLoss::Rejected,
        ..CacheProfile::default()
    }
}

/// The documented minimum cacheable prompt per model family; shorter prompts are not
/// cached and no error is returned.
fn anthropic_min_tokens(model: &str) -> u32 {
    let id = model.to_ascii_lowercase().replace('.', "-");
    // First match wins: `sonnet-5-5` before `sonnet-5`.
    const TABLE: &[(&str, u32)] = &[
        ("fable-5", 512),
        ("mythos-5", 512),
        ("opus-5", 512),
        ("sonnet-5-5", 512),
        ("haiku-5", 512),
        ("sonnet-5", 1024),
        ("opus-4-8", 1024),
        ("opus-4-7", 2048),
        ("mythos-preview", 2048),
        ("haiku-3-5", 2048),
        ("opus-4-6", 4096),
        ("opus-4-5", 4096),
        ("haiku-4-5", 4096),
    ];
    TABLE
        .iter()
        .find(|(key, _)| id.contains(key))
        .map_or(1024, |(_, tokens)| *tokens)
}

/// OpenAI (chat and Responses): automatic, a prefix hits in steps of 128 tokens after
/// the first 1024. A cut loses the cache past it.
pub fn openai(model: &str) -> CacheProfile {
    CacheProfile {
        ttl_secs: Some(openai_ttl(model).as_secs() as u32),
        granularity: CacheGranularity::Step { tokens: 128 },
        min_cacheable_tokens: 1024,
        mid_edit: MidEditLoss::SilentDrop,
        ..CacheProfile::default()
    }
}

/// Gemini implicit caching: matched from the first token, so a hit reaches up to the
/// first changed token; "opportunistic", no retention window promised.
fn gemini(model: &str) -> CacheProfile {
    let min = if model.contains("gemini-2.5") {
        2048
    } else {
        4096
    };
    CacheProfile {
        ttl_secs: None,
        granularity: CacheGranularity::ExactToken,
        min_cacheable_tokens: min,
        mid_edit: MidEditLoss::SilentDrop,
        ..CacheProfile::default()
    }
}

/// DeepSeek: prefixes persist at request boundaries and at "fixed token intervals" the
/// docs do not name, "best-effort", cleared after "a few hours to a few days". The
/// minimum is not stated: the default stands. With tools every earlier turn's
/// `reasoning_content` has to come back or the API answers 400.
fn deepseek() -> CacheProfile {
    CacheProfile {
        ttl_secs: None,
        granularity: CacheGranularity::BestEffort,
        mid_edit: MidEditLoss::RequiresReasoning,
        ..CacheProfile::default()
    }
}

/// The profile of `model` behind an OpenAI-compatible endpoint at `base_url`, when the
/// host (or the vendor prefix of a gateway's model id) says whose cache it is.
pub fn compat(base_url: &str, model: &str) -> Option<CacheProfile> {
    match host_of(base_url).as_str() {
        "api.openai.com" => Some(openai(model)),
        "api.deepseek.com" => Some(deepseek()),
        "generativelanguage.googleapis.com" => Some(gemini(model)),
        "openrouter.ai" => {
            let (vendor, rest) = model.split_once('/')?;
            match vendor {
                // No thinking block goes through this wire, so a cut loses nothing.
                "anthropic" => Some(CacheProfile {
                    mid_edit: MidEditLoss::None,
                    ..anthropic(rest)
                }),
                "openai" => Some(openai(rest)),
                "google" => Some(gemini(rest)),
                "deepseek" => Some(deepseek()),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "cache_hints_tests.rs"]
mod cache_hints_tests;
