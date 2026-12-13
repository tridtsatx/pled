//! Types and constants for the Anthropic Messages API transport.

use pled_harness_types::Effort;

pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// `max_tokens` when the request names none. Streaming has no HTTP-timeout
/// ceiling, and adaptive thinking spends output tokens before the answer, so a
/// small cap would truncate mid-thought. 32K is within every served model's
/// output limit (the smallest is 32K).
pub const DEFAULT_MAX_OUTPUT_TOKENS: u32 = 32_000;

/// How a model takes its thinking configuration on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThinkingWire {
    /// No thinking block is sent.
    None,
    /// `{"type":"enabled","budget_tokens":N}`: Claude 4.5 and older.
    Budget,
    /// `{"type":"adaptive"}` plus `output_config.effort`: Claude 4.6 and newer
    /// (`budget_tokens` is a 400 on 4.7 and later).
    Adaptive,
}

/// Id fragments of the models that take adaptive thinking. Fragments are written
/// with `-`; ids are normalised (`4.6` to `4-6`) before matching.
const ADAPTIVE_MODELS: &[&str] = &[
    "fable",
    "mythos",
    "opus-5",
    "sonnet-5",
    "haiku-5",
    "opus-4-6",
    "opus-4-7",
    "opus-4-8",
    "sonnet-4-6",
];

/// Models of the 4.5 generation and older that think with a token budget.
const BUDGET_MODELS: &[&str] = &["3-7", "opus-4", "sonnet-4", "haiku-4", "thinking", "reason"];

/// The thinking configuration `model` takes, guessed from its id.
pub fn model_thinking_wire(model: &str) -> ThinkingWire {
    let lower = model.to_ascii_lowercase().replace('.', "-");
    if ADAPTIVE_MODELS.iter().any(|k| lower.contains(k)) {
        ThinkingWire::Adaptive
    } else if BUDGET_MODELS.iter().any(|k| lower.contains(k)) {
        ThinkingWire::Budget
    } else {
        ThinkingWire::None
    }
}

pub fn model_heuristic_reasoning(model: &str) -> bool {
    model_thinking_wire(model) != ThinkingWire::None
}

/// The `output_config.effort` value for `effort` on `model`. `xhigh` arrived with
/// Opus 4.7; the 4.6 models take `high` instead.
pub fn effort_wire(model: &str, effort: Effort) -> &'static str {
    let lower = model.to_ascii_lowercase().replace('.', "-");
    let has_xhigh = !(lower.contains("opus-4-6") || lower.contains("sonnet-4-6"));
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::XHigh if has_xhigh => "xhigh",
        Effort::XHigh => "high",
        Effort::Max => "max",
    }
}

/// Whether the model accepts `image` blocks. Every model the Anthropic API
/// serves today (claude-3 on, plus the short aliases) takes image input; only
/// the retired claude-2/instant generation did not.
pub fn model_supports_vision(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    !(lower.contains("claude-2") || lower.contains("instant"))
}
