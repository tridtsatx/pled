//! Compaction (spec §6.4): one strategy, a four-stage pipeline that stops as soon as the
//! context is back under control.
//!
//! 1. **Shake** (`shake`): old, large tool results become stubs; the last
//!    `[context].keep_recent_turns` turns, the latest result per file path and pinned
//!    items are never touched.
//! 2. **Summary** (`prompt`, `pipeline`): the older part is folded into a structured,
//!    iterative LLM summary (an existing summary is UPDATED, never re-summarised).
//! 3. **Pinned data** (`pinned`): plan, background tasks, rules pointers and the
//!    [`CompactionPinned`] hook are appended verbatim after the summary.
//! 4. **Validation**: if the result is still above `compaction_target_ratio` of the
//!    window, K is halved and shake retried until it fits or K is 1 (`max_rounds`: log2 K + 1).
//!    A failed optional summary leaves history untouched. At a hard ceiling a
//!    deterministic digest replaces the older span instead.
//!
//! Automatic runs are decided by the economy (`crate::economy`); its hard ceiling is the
//! model's tier profile `compact_ceiling` (frontier 0.85 … nano 0.60;
//! `context.compaction_threshold`, when set, for every tier) capped by the model's quality
//! threshold. Defaults (`[context]`):
//! `compaction_target_ratio = 0.40`, `keep_recent_turns = 6` (nano: its profile's
//! `keep_turns`), `keep_recent_messages = 6`. Each run is recorded in
//! the store's `compaction` table with its method (`shake` | `summary`) and the token
//! estimates before and after. Shaken stubs are in-memory only; persisted messages stay
//! unmodified, so a reloaded session is simply shaken again when it grows.

use pled_harness_types::ModelRoute;

use crate::session::Session;

mod boundary;
mod fold;
mod hot;
mod orchestration;
mod pinned;
mod pipeline;
mod prompt;
mod request;
mod selection;
mod shake;
mod summarizer;
mod transport;
mod trigger;

pub use boundary::{ActiveRequest, CompactionSplit, split_for_compaction};
pub use orchestration::compact;
#[cfg(test)]
pub(crate) use orchestration::reply_room_threshold;
pub(crate) use orchestration::{
    Compacted, compact_cancellable, compact_decided, compact_idle, compact_overflow,
    compact_priced, compact_requested, keep_recent_turns,
};
pub use request::{active_request_note, build_summary_request};
pub(crate) use trigger::{Cached, CachedPrefix, cached_prefix};

pub use pinned::{CompactionPinned, PINNED_MARKER, PinnedBlock, collect_pinned, split_pinned};
pub use pipeline::{
    CompactionMethod, PipelineConfig, PipelineInput, PipelineOutput, Summarizer,
    build_summary_request as build_structured_summary_request, max_rounds, render_transcript,
};
pub(crate) use pipeline::{Density, REPLY_RESERVE_TOKENS};
pub(crate) use selection::{Choice, preview, select};
pub(crate) use shake::{
    PINNED_TOOLS, collect_calls, history_call, key_arg, protected_from, shrinking_stub,
};
pub use shake::{PruneOutcome, STUB_PREFIX, ShakeOutcome, ShakeParams, shake, shake_calls};

/// Default fallback context window when neither provider nor config specifies one.
pub const DEFAULT_FALLBACK_CONTEXT_WINDOW: u32 = 128_000;

/// Resolves the effective context window for a model per spec §6.4.
///
/// Resolution order:
/// 1. `window` if present and > 0 (the registry's per-model resolution,
///    [`pled_harness_provider::ProviderRegistry::context_window`]).
/// 2. `config_default` if > 0 (from `[context].default_context_window`).
/// 3. [`DEFAULT_FALLBACK_CONTEXT_WINDOW`] (128,000 tokens).
pub fn resolve_context_window(window: Option<u32>, config_default: u32) -> u32 {
    window.filter(|&w| w > 0).unwrap_or(if config_default > 0 {
        config_default
    } else {
        DEFAULT_FALLBACK_CONTEXT_WINDOW
    })
}

/// The window `route` runs with — the one value compaction, the context gauge
/// and the picker agree on.
pub fn context_window(session: &Session, route: &ModelRoute) -> u32 {
    resolve_context_window(
        session.providers.context_window(route),
        session.config.context.default_context_window,
    )
}

/// True when the last reported input tokens (or the estimate) exceed
/// `threshold × context_window`.
pub fn needs_compaction(context_tokens: u32, context_window: u32, threshold: f32) -> bool {
    context_window > 0 && (context_tokens as f32) >= (context_window as f32) * threshold
}

#[cfg(test)]
#[path = "compaction_tests.rs"]
pub(crate) mod compaction_tests;
