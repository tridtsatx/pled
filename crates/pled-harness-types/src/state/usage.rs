//! Session usage totals and turn prefixes for side requests.

use serde::{Deserialize, Serialize};

/// Turn id prefix of a persisted side request: its tokens and cost count in
/// the session totals, the request itself is not a turn.
pub const IDLE_REQUEST_TURN_PREFIX: &str = "idle_";
/// The keep-warm pings among them, counted in [`UsageTotals::warm_pings`].
pub const WARM_PING_TURN_PREFIX: &str = "idle_warm_";
/// The idle compaction summaries among them.
pub const IDLE_COMPACTION_TURN_PREFIX: &str = "idle_compact_";
/// Session title generation attempts.
pub const TITLE_TURN_PREFIX: &str = "idle_title_";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageTotals {
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub turns: u32,
    /// Idle keep-warm requests; included in the token and cost totals, not in `turns`.
    pub warm_pings: u32,
    /// The priced requests' cost (`CostLabel::Estimated`: the user's `[pricing]` or the
    /// catalog's pay-per-token price); `None` when none was priced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// API-equivalent estimate for unbilled calls whose model has catalog API pricing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_api_cost_usd: Option<f64>,
    /// Requests whose price is unknown (`CostLabel::Unpriced`, a plan's included usage
    /// among them): `cost_usd` leaves them out instead of counting them as free.
    #[serde(skip_serializing_if = "is_zero")]
    pub unpriced_requests: u32,
    /// Last known size of the main agent's context (tokens).
    pub context_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    pub started_at_ms: u64,
    pub last_activity_ms: u64,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl UsageTotals {
    /// A served request counts even without usage; an aggregate may add only a breakdown.
    pub fn add_request(&mut self, usage: &crate::Usage, cost_usd: Option<f64>, request: bool) {
        self.add_request_with_estimate(usage, cost_usd, None, request);
    }

    /// Like [`Self::add_request`], folding reference API-equivalent estimates for unbilled
    /// requests separately so they never inflate billed spend or show up as unpriced.
    pub fn add_request_with_estimate(
        &mut self,
        usage: &crate::Usage,
        cost_usd: Option<f64>,
        estimated_api_cost_usd: Option<f64>,
        request: bool,
    ) {
        self.input = self.input.saturating_add(usage.input_tokens);
        self.output = self.output.saturating_add(usage.output_tokens);
        self.reasoning = self.reasoning.saturating_add(usage.reasoning_tokens);
        self.cache_read = self.cache_read.saturating_add(usage.cache_read_tokens);
        self.cache_write = self.cache_write.saturating_add(usage.cache_write_tokens);
        match (
            cost_usd.filter(|v| v.is_finite()),
            estimated_api_cost_usd.filter(|v| v.is_finite() && *v > 0.0),
        ) {
            (Some(cost), _) => self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + cost),
            (None, Some(est)) => {
                self.estimated_api_cost_usd =
                    Some(self.estimated_api_cost_usd.unwrap_or(0.0) + est);
            }
            // A final breakdown can add only subsets (e.g. reasoning already
            // included in output). That is not another unpriced request.
            (None, None) if !request && usage.input_tokens == 0 && usage.output_tokens == 0 => {}
            (None, None) => self.unpriced_requests = self.unpriced_requests.saturating_add(1),
        }
    }

    /// Usage was just recorded at `now_ms`. The first record also starts the
    /// session's span, as the store's `MIN(created_at)` does on a resume.
    pub fn mark_activity(&mut self, now_ms: u64) {
        if self.started_at_ms == 0 {
            self.started_at_ms = now_ms;
        }
        self.last_activity_ms = now_ms;
    }

    pub fn cache_hit_percent(&self) -> Option<f32> {
        if self.input == 0 {
            return None;
        }
        Some((self.cache_read as f32 / self.input as f32 * 100.0).min(100.0))
    }

    pub fn context_percent(&self) -> Option<u8> {
        let window = self.context_window?;
        if window == 0 {
            return None;
        }
        Some(((self.context_tokens as u64 * 100) / window as u64).min(100) as u8)
    }
}
