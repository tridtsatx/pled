//! Wire contracts for the `/usage` overview: live provider quotas, credit balances,
//! and aggregated local SQLite spend/token breakdowns.

use serde::{Deserialize, Serialize};

use crate::protocol::RateWindowInfo;
use crate::reset_credits::ResetCredits;

/// Time range for aggregated local usage & spend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsagePeriod {
    Today,
    Days7,
    #[default]
    Days30,
    AllTime,
}

impl UsagePeriod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::AllTime => "all",
        }
    }
}

/// Monetary credit/balance snapshot reported by pay-per-token providers
/// (e.g. OpenRouter, DeepSeek, Moonshot).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProviderBalanceInfo {
    /// Currency code such as `"USD"` or `"CNY"`.
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Token & spend rollup shared across overview totals and breakdowns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageRollup {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub requests: u64,
    pub unpriced_requests: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Reference pay-per-token API equivalent for usage without a billed API cost
    /// (subscriptions, OAuth logins, CLI transports, gateways).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_api_cost_usd: Option<f64>,
    /// Estimated USD saved via prompt cache hits against catalog input pricing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_savings_usd: Option<f64>,
}

/// Per-provider row combining live quotas/balances with local spend for the period.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProviderUsageRow {
    pub provider: String,
    pub display_name: String,
    pub auth_kind: String,
    pub signed_in: bool,
    #[serde(default)]
    pub rate_windows: Vec<RateWindowInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<ProviderBalanceInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_credits: Option<ResetCredits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_error: Option<String>,
    pub local: UsageRollup,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectUsageRow {
    pub cwd: String,
    pub sessions: u64,
    pub totals: UsageRollup,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelUsageRow {
    pub route: String,
    pub provider: String,
    pub model: String,
    pub totals: UsageRollup,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DailyUsagePoint {
    /// Local calendar date `YYYY-MM-DD`.
    pub day: String,
    pub totals: UsageRollup,
}

/// Answer to `Request::GetUsageOverview`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageOverview {
    pub period: UsagePeriod,
    pub generated_at_ms: u64,
    pub totals: UsageRollup,
    #[serde(default)]
    pub providers: Vec<ProviderUsageRow>,
    #[serde(default)]
    pub projects: Vec<ProjectUsageRow>,
    #[serde(default)]
    pub models: Vec<ModelUsageRow>,
    #[serde(default)]
    pub daily: Vec<DailyUsagePoint>,
    /// Always up to 365 trailing local calendar days for the contribution heatmap,
    /// independent of `period`.
    #[serde(default)]
    pub heatmap_daily: Vec<DailyUsagePoint>,
}
