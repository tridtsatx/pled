//! What the scenarios measured, as plain data the analysis reads. Nothing here is a
//! conclusion: the numbers are exactly what the provider reported.

use serde::Serialize;

use crate::quality::QualityRun;

/// A request that extends (or repeats) an earlier one: how much of its prefix was read back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Hit {
    /// Prompt tokens of the request whose prefix was cached.
    pub expected: u64,
    pub read: u64,
}

impl Hit {
    /// Read back at least half of the cached prefix.
    pub fn is_hit(&self) -> bool {
        pled_harness_types::cache_evidence::ttl_hit(self.read, self.expected)
    }
}

/// A request whose history was edited at a known point.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CutSample {
    pub label: String,
    /// Tokens before the first changed one: the most any cache can reuse.
    pub kept: u64,
    pub read: u64,
    pub input: u64,
}

/// A cold request: how long the first token took for how many uncached tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LatencyPoint {
    pub uncached: u64,
    pub ttft_ms: u64,
}

/// A request repeated after `gap_secs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TtlProbe {
    pub gap_secs: u32,
    pub hit: Hit,
}

/// An identical pair of requests of `tokens` tokens: did the second read anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct MinProbe {
    pub tokens: u64,
    pub read: u64,
}

/// What a request with edited or stripped reasoning came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Outcome {
    /// Answered; the prompt it counted.
    Ok {
        input_tokens: u64,
    },
    Rejected {
        status: u16,
        message: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum MidEdit {
    /// The model produced no reasoning to keep: nothing could be measured.
    NoReasoning,
    Measured {
        /// The unmodified history with its reasoning.
        baseline: Outcome,
        /// A user message edited, every later reply keeps its reasoning.
        edit_user: Outcome,
        /// An assistant reply edited, later replies keep their reasoning.
        edit_reply: Outcome,
        /// The history unchanged with every reply's reasoning removed.
        stripped: Outcome,
        /// Characters of reasoning the history carried (the scale of the token difference).
        reasoning_chars: u64,
    },
}

/// The cache scenarios on one base dialog.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CacheRun {
    /// Characters of filler per prompt token, as the provider's tokenizer counted them.
    pub chars_per_token: f64,
    /// Prompt tokens of an empty dialog: the system prompt, the question and the wire's frame.
    pub overhead_tokens: u64,
    /// The base prompt, in tokens.
    pub base_tokens: u64,
    pub repeats: Vec<Hit>,
    pub appends: Vec<Hit>,
    pub cuts: Vec<CutSample>,
    /// Prompt sizes at which an earlier request of the dialog ended: where a cache that
    /// stores only what was sent can resume.
    pub points: Vec<u64>,
    pub latency: Vec<LatencyPoint>,
    pub min_probes: Vec<MinProbe>,
    /// Scenarios left out, with the reason.
    pub skipped: Vec<String>,
}

/// Everything one run measured.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Measurements {
    pub cache: Option<CacheRun>,
    pub ttl: Vec<TtlProbe>,
    pub mid_edit: Option<MidEdit>,
    pub quality: Option<QualityRun>,
    /// Scenario failures that did not stop the run (the request error, clipped).
    pub errors: Vec<String>,
}
