//! `[context.economy]`: the weights of the context cost formula (spec
//! `2026-12-11-context-economy-design.md` §1). One cost unit sums money, waiting and plan
//! quota: `usd + time_weight·seconds + quota_weight·quota_units`.

use serde::{Deserialize, Serialize};

/// `time_weight` default: USD per second of uncached prefill the user waits through
/// ($36 an hour).
pub const DEFAULT_ECONOMY_TIME_WEIGHT: f64 = 0.01;
/// `quota_weight` default: one decision unit per unit of plan allowance.
pub const DEFAULT_ECONOMY_QUOTA_WEIGHT: f64 = 1.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EconomyConfig {
    /// Decide cuts and compaction by expected cost; off = compact at the tier ceiling only.
    pub enabled: bool,
    /// USD per second of uncached prefill.
    pub time_weight: f64,
    /// Weight of one request or token, or of the reference-price proxy if the
    /// plan's metering is unknown. Plan usage is not billed USD.
    pub quota_weight: f64,
    /// When the main agent ends its turn waiting for subagents and its cache would go
    /// cold before they report, apply pending cuts and decide compaction while the
    /// cache is still hot.
    pub delegation: bool,
}

impl Default for EconomyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            time_weight: DEFAULT_ECONOMY_TIME_WEIGHT,
            quota_weight: DEFAULT_ECONOMY_QUOTA_WEIGHT,
            delegation: true,
        }
    }
}
