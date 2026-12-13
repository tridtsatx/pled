//! Static model catalog for the Claude Code subscription transport.
//!
//! Verified against Claude Code 2.1.326 live captures (`eventsB.jsonl`,
//! `eventsC.jsonl`, `bodies.jsonl`) and `help.txt`:
//! - `--effort <level>` accepts `low`, `medium`, `high`, `xhigh`, `max`.
//! - All four 5.x models (including Haiku 5.5, which sends adaptive thinking
//!   and `output_config.effort` in `bodies.jsonl`) support effort and a 1M
//!   context window (`modelUsage.contextWindow == 1_000_000`).

use pled_harness_types::Effort;

use crate::TransportModel;

const CONTEXT_WINDOW_1M: u32 = 1_000_000;

fn supported_efforts() -> Vec<Effort> {
    vec![
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ]
}

/// Static list of Claude models exposed through Claude Code (no network call).
pub(crate) fn static_models() -> Vec<TransportModel> {
    vec![
        TransportModel {
            id: "claude-opus-5-5".to_string(),
            display_name: "Claude Opus 5.5".to_string(),
            efforts: supported_efforts(),
            default_effort: Some(Effort::Medium),
            context_window: Some(CONTEXT_WINDOW_1M),
        },
        TransportModel {
            id: "claude-sonnet-5-5".to_string(),
            display_name: "Claude Sonnet 5.5".to_string(),
            efforts: supported_efforts(),
            default_effort: Some(Effort::Medium),
            context_window: Some(CONTEXT_WINDOW_1M),
        },
        TransportModel {
            id: "claude-haiku-5-5".to_string(),
            display_name: "Claude Haiku 5.5".to_string(),
            efforts: supported_efforts(),
            default_effort: Some(Effort::Medium),
            context_window: Some(CONTEXT_WINDOW_1M),
        },
        TransportModel {
            id: "claude-fable-5-2".to_string(),
            display_name: "Claude Fable 5.2".to_string(),
            efforts: supported_efforts(),
            default_effort: Some(Effort::Medium),
            context_window: Some(CONTEXT_WINDOW_1M),
        },
    ]
}
