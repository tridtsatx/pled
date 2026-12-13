//! What a calibration run measures and how hard it presses.

use std::time::Duration;

/// Knobs of one run. [`Options::new`] has the defaults the owner asked for (spec §6).
#[derive(Clone, Debug)]
pub struct Options {
    /// Prompt size of the cache scenarios (the base dialog), in tokens.
    pub history_tokens: u32,
    /// Output cap of every probe request; the smallest the OpenAI Responses API accepts.
    pub max_output_tokens: u32,
    /// Identical requests sent in a row for `p_hit`, and requests that each extend the last.
    pub repeats: u32,
    pub appends: u32,
    /// Run the TTL probes (about two hours of wall time).
    pub ttl: bool,
    /// Gaps of the TTL probes, each on its own freshly cached prompt.
    pub ttl_gaps: Vec<Duration>,
    /// Prompt size of a TTL probe.
    pub ttl_tokens: u32,
    /// After the grid, probe once more between the longest hit and the shortest miss.
    pub ttl_refine: bool,
    /// Run the long-context quality test (θ_q).
    pub quality: bool,
    /// Fractions of the window the quality prompts fill.
    pub quality_fills: Vec<f32>,
    /// Independent trials per fill and task.
    pub quality_seeds: u32,
    /// The window is cut to this many tokens (models advertise up to 1M).
    pub quality_max_tokens: u32,
    /// A fill passes at this accuracy or above.
    pub quality_pass: f32,
    /// Unique per run: no two runs share a cached prefix.
    pub run_seed: u64,
    /// `YYYY-MM-DD`, the `measured_at` of the produced entry.
    pub today: String,
}

impl Options {
    pub fn new(run_seed: u64, today: String) -> Self {
        Self {
            history_tokens: 64_000,
            max_output_tokens: 16,
            repeats: 5,
            appends: 6,
            ttl: false,
            ttl_gaps: [3, 6, 16, 40, 65]
                .into_iter()
                .map(|m| Duration::from_secs(m * 60))
                .collect(),
            ttl_tokens: 8_000,
            ttl_refine: true,
            quality: false,
            quality_fills: vec![0.25, 0.5, 0.75, 0.9],
            quality_seeds: 3,
            quality_max_tokens: 1_000_000,
            quality_pass: 0.8,
            run_seed,
            today,
        }
    }
}

/// Today's date (`YYYY-MM-DD`) and a sortable stamp for a run's directory, both UTC.
pub fn now_stamp() -> (String, String) {
    let now = chrono::Utc::now();
    (
        now.format("%Y-%m-%d").to_string(),
        now.format("%Y%m%d-%H%M%S").to_string(),
    )
}
