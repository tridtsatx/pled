//! Wire quirks of the curated pay-per-token and plan providers
//! ([`crate::builtin_gateways`], [`crate::builtin_plans`]). Facts about an
//! endpoint live here; an effort level an endpoint rejects without our knowing is
//! stepped down at request time ([`crate::effort_fallback`]).

use pled_harness_types::Effort;

use crate::compat::{Compat, ReasoningHistory, ReasoningWire, ToolIdRule};

/// Model ids on Alibaba's platforms (DashScope, Coding Plan, Qwen Token Plan) that
/// reason: the 3.5+ Qwen generations, Qwen3-Max, and the GLM / Kimi / DeepSeek /
/// MiniMax models those platforms resell.
const QWEN_PLATFORM_HINTS: &[&str] = &[
    "qwen3.5",
    "qwen3.6",
    "qwen3.7",
    "qwen3.8",
    "qwen4",
    "qwen3-max",
    "qwq",
    "glm-5",
    "kimi-k",
    "deepseek-v4",
    "minimax",
    "thinking",
];

/// Effort ladders of the model families Alibaba's platforms serve, verified against
/// the Qwen Token Plan on 2026-12-09. The gateway validates `reasoning_effort` per
/// model, so the ladder belongs to the family, not to the gateway:
///
/// - GLM: `low`, `high`, `max` (a 400 on `medium` / `xhigh`);
/// - Qwen 3.8: `low`, `medium`, `xhigh` (documented; default `xhigh`);
/// - Qwen 4: `low`, `high`, `xhigh` (`minimal`/`low` → low, `medium`/`high` → high,
///   `xhigh`/`max` → xhigh).
///
/// A family not listed (`qwen3.7`, DeepSeek, Kimi) is learned from the 400 that
/// names its values ([`crate::learned_efforts`]).
const ALIBABA_LADDERS: &[(&str, &[Effort])] = &[
    ("glm-", &[Effort::Low, Effort::High, Effort::Max]),
    ("qwen3.8", &[Effort::Low, Effort::Medium, Effort::XHigh]),
    ("qwen4", &[Effort::Low, Effort::High, Effort::XHigh]),
];

/// DashScope pay-as-you-go and the Coding Plan: `reasoning_effort` as OpenAI's,
/// the accepted values depend on the model.
pub(crate) const DASHSCOPE_COMPAT: Compat = Compat {
    reasoning_hints: Some(QWEN_PLATFORM_HINTS),
    reasoning_history: ReasoningHistory::Alibaba,
    effort_ladders: ALIBABA_LADDERS,
    ..Compat::DEFAULT
};

/// The Qwen Token Plan: the same per-model ladders as DashScope. The gateway used to
/// be modelled with one `low` / `high` / `max` ladder for every model behind it,
/// which sent GLM's scale to Qwen.
pub(crate) const QWEN_TOKEN_PLAN_COMPAT: Compat = DASHSCOPE_COMPAT;

/// DeepSeek V4: `reasoning_effort` is `low` / `high` / `max` (api-docs.deepseek.com),
/// and requests with tools need the retained assistants' `reasoning_content`.
pub(crate) const DEEPSEEK_COMPAT: Compat = Compat {
    reasoning: ReasoningWire::ReasoningEffortTiered,
    reasoning_hints: Some(&["deepseek-v4", "deepseek-r", "reasoner"]),
    ..Compat::DEFAULT
};

/// Mistral answers 400 to a tool-call id that is not exactly nine ASCII
/// alphanumerics (`Tool call id was X but must be a-z, A-Z, 0-9, with a length of 9`).
/// No effort level is sent: its ladder is not modelled, so the picker offers none
/// rather than a value that may be rejected.
pub(crate) const MISTRAL_COMPAT: Compat = Compat {
    reasoning: ReasoningWire::Unsupported,
    tool_id: ToolIdRule {
        max_len: None,
        safe_charset: false,
        hashed_len: Some(9),
    },
    ..Compat::DEFAULT
};
