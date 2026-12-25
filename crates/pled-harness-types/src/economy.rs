//! Context economy types shared by the core, the providers, the config and the clients:
//! the harness profile of a model tier and what is known about a model's prompt cache.
//! Design: `docs/superpowers/specs/2026-12-11-context-economy-design.md`.

use serde::{Deserialize, Serialize};

use crate::model::{Effort, ModelTier};

/// Which system prompt a model gets: shorter variants drop examples and long guidance.
/// `Freehand` is not a shorter rule list but another way of working (see
/// [`PromptVariant::is_freehand`]): the default for [`ModelTier::Frontier`], opt-in on
/// other tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptVariant {
    Full,
    Standard,
    Compact,
    Minimal,
    /// `bash` and `context` only, a short descriptive prompt, the model manages its own
    /// context and the harness compacts only when the window overflows.
    Freehand,
}

impl PromptVariant {
    /// Every variant, longest rule list first and `freehand` last; the config and
    /// settings spellings.
    pub const OPTIONS: &'static [&'static str] =
        &["full", "standard", "compact", "minimal", "freehand"];

    /// The freehand way of working: the tool set, the prompt and the compaction policy
    /// all follow from this one value.
    pub fn is_freehand(self) -> bool {
        self == Self::Freehand
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Standard => "standard",
            Self::Compact => "compact",
            Self::Minimal => "minimal",
            Self::Freehand => "freehand",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "full" => Some(Self::Full),
            "standard" => Some(Self::Standard),
            "compact" => Some(Self::Compact),
            "minimal" => Some(Self::Minimal),
            "freehand" => Some(Self::Freehand),
            _ => None,
        }
    }
}

/// How a model edits files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EditFormat {
    /// Exact old/new blocks.
    StrReplace,
    /// Exact blocks; after a failed match the model rewrites the whole file.
    StrReplaceThenWholeFile,
    /// Whole-file writes for files shorter than `lines`, exact blocks above.
    WholeFileUnder { lines: u32 },
    /// Whole-file writes only.
    WholeFile,
}

/// Who decides which old context goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PruningMode {
    /// The model marks stale history (`context` tool); the harness applies the marks, and
    /// its own rules' marks, at a cheap moment when the formula says they pay off.
    ModelMarks,
    /// The harness's rules, with the model's hints (remaining work, subtask boundaries).
    RulesWithHints,
    /// The harness's rules only.
    Rules,
    /// The harness's rules, keeping only the last `keep_turns` turns verbatim.
    AggressiveRules { keep_turns: u32 },
}

/// The harness profile of a model tier (the cards of Settings › Model).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelProfile {
    pub prompt: PromptVariant,
    pub edit: EditFormat,
    pub pruning: PruningMode,
    /// Hard ceiling: compact once the prompt reaches this fraction of the window,
    /// whatever the cost formula says. The formula may compact earlier.
    pub compact_ceiling: f32,
    /// Effort when neither the user nor a spawn chose one.
    pub default_effort: Effort,
    /// Append the `[pled] ctx …` counter line to tool results.
    pub counter_line: bool,
}

impl ModelProfile {
    /// The built-in profile of `tier`. Values change only by measurement.
    pub fn builtin(tier: ModelTier) -> Self {
        match tier {
            ModelTier::Frontier => Self {
                prompt: PromptVariant::Freehand,
                edit: EditFormat::StrReplace,
                pruning: PruningMode::ModelMarks,
                compact_ceiling: 0.85,
                default_effort: Effort::High,
                counter_line: true,
            },
            ModelTier::Standard => Self {
                prompt: PromptVariant::Standard,
                edit: EditFormat::StrReplaceThenWholeFile,
                pruning: PruningMode::RulesWithHints,
                compact_ceiling: 0.80,
                default_effort: Effort::Medium,
                counter_line: true,
            },
            ModelTier::Flash => Self {
                prompt: PromptVariant::Compact,
                edit: EditFormat::WholeFileUnder { lines: 200 },
                pruning: PruningMode::Rules,
                compact_ceiling: 0.70,
                default_effort: Effort::Low,
                counter_line: false,
            },
            ModelTier::Nano => Self {
                prompt: PromptVariant::Minimal,
                edit: EditFormat::WholeFile,
                pruning: PruningMode::AggressiveRules { keep_turns: 3 },
                compact_ceiling: 0.60,
                default_effort: Effort::Low,
                counter_line: false,
            },
        }
    }
}

/// Where a provider can reuse a cached prefix after the history changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CacheGranularity {
    /// Up to the exact token where the prompt changed (Gemini explicit, DeepSeek in practice).
    ExactToken,
    /// Up to the last whole step of `tokens` before the change (OpenAI: 128).
    Step { tokens: u32 },
    /// Only at cache breakpoints the client set, each found within `lookback_blocks` content
    /// blocks before it; at most `max_breakpoints` per request (Anthropic: 20 and 4).
    Breakpoints {
        lookback_blocks: u32,
        max_breakpoints: u32,
    },
    /// No guarantee: hits come and go (implicit caches).
    BestEffort,
}

/// What a provider does when an earlier part of the history changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidEditLoss {
    /// Nothing is lost.
    None,
    /// Reasoning after the change is dropped without an error.
    SilentDrop,
    /// The request is rejected unless the reasoning after the change is removed the
    /// documented way (Anthropic thinking signatures).
    Rejected,
    /// Every kept assistant message must carry its reasoning back (DeepSeek with tools).
    RequiresReasoning,
}

/// What a provider's usage is counted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingUnit {
    /// Pay per token at the model's prices.
    Money,
    /// A plan whose limit counts tokens.
    PlanTokens,
    /// A plan whose limit counts requests or prompts.
    PlanRequests,
    /// An opaque plan: use the reference tariff as a proxy, never as billed USD.
    Unknown,
}

/// What is known about a model's prompt cache and long-context quality.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheProfile {
    /// How long a cached prefix lives after its last use.
    pub ttl_secs: Option<u32>,
    /// The longer lifetime a client can ask for (Anthropic: 1 h at a higher write price).
    pub ttl_long_secs: Option<u32>,
    pub granularity: CacheGranularity,
    /// Expected share of its cached prefix an append-only request reads back: the hit
    /// probability times how much of the prefix a hit reads. Money is in read tokens, so
    /// a cache that reads half the prefix is 0.5 here, not a "hit".
    pub p_hit: f32,
    /// Expected share of the prefix before a cut that the request after it reads back,
    /// on top of what the granularity allows; `None`: by granularity alone (a best-effort
    /// cache then promises nothing until traffic shows a share).
    pub cut_reuse: Option<f32>,
    /// Prefill speed of uncached tokens, for the time term.
    pub rewrite_tokens_per_s: Option<u32>,
    /// Shorter prompts are never cached.
    pub min_cacheable_tokens: u32,
    pub mid_edit: MidEditLoss,
    /// θ_q: prompt size above which answers measurably degrade.
    pub quality_threshold_tokens: Option<u32>,
    /// Where `quality_threshold_tokens` comes from (benchmark name or "pled calibrate").
    pub quality_source: Option<String>,
}

impl Default for CacheProfile {
    /// Nothing known: no lifetime (a cache is never assumed to have gone cold, nor kept
    /// warm by pings), an exact cache that always hits, no quality limit.
    fn default() -> Self {
        Self {
            ttl_secs: None,
            ttl_long_secs: None,
            granularity: CacheGranularity::ExactToken,
            p_hit: 1.0,
            cut_reuse: None,
            rewrite_tokens_per_s: None,
            min_cacheable_tokens: 1024,
            mid_edit: MidEditLoss::None,
            quality_threshold_tokens: None,
            quality_source: None,
        }
    }
}

impl CacheProfile {
    /// The expected share of the prefix before a cut read back after it: the measured
    /// one, else what the granularity promises (a best-effort cache: nothing).
    pub fn cut_reuse(&self) -> f32 {
        self.cut_reuse.unwrap_or(match self.granularity {
            CacheGranularity::BestEffort => 0.0,
            CacheGranularity::ExactToken
            | CacheGranularity::Step { .. }
            | CacheGranularity::Breakpoints { .. } => 1.0,
        })
    }
}
