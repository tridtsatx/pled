//! `[context.idle]`: what the daemon does with the provider's prompt cache while the
//! main agent sits idle. Default `off` arms nothing — no timer exists at rest. Any
//! other mode arms one one-shot deadline per idle main agent, just before the cache
//! would expire, and any turn cancels it.

use serde::{Deserialize, Serialize};

/// `warm_for` when the configured value does not parse.
pub const DEFAULT_IDLE_WARM_FOR_SECS: u64 = 30 * 60;
/// Floor of a `ttl` override: no provider caches for less, and a typo like `5s`
/// must not turn keep-warm into a request every few seconds.
pub const MIN_IDLE_TTL_SECS: u64 = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IdleCacheMode {
    /// Nothing is armed.
    #[default]
    Off,
    /// Re-send the cached prefix before it expires, until `warm_for` has passed.
    Warm,
    /// Compact once, at the first pre-expiry deadline, while the cache is hot.
    Compact,
    /// Warm until `warm_for`, then compact at the last pre-expiry deadline.
    WarmThenCompact,
}

impl IdleCacheMode {
    pub const OPTIONS: &'static [&'static str] = &["off", "warm", "compact", "warm-then-compact"];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Warm => "warm",
            Self::Compact => "compact",
            Self::WarmThenCompact => "warm-then-compact",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "off" => Some(Self::Off),
            "warm" => Some(Self::Warm),
            "compact" => Some(Self::Compact),
            "warm-then-compact" => Some(Self::WarmThenCompact),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdleCacheConfig {
    pub mode: IdleCacheMode,
    /// How long after the last turn the cache is kept warm (`90s`, `30m`, `2h`).
    pub warm_for: String,
    /// Idle compaction runs only at or above this context size; `0` = half the
    /// model's context window.
    pub compact_min_tokens: u32,
    /// Cache lifetime override (`5m`, `1h`); empty = what the provider documents for
    /// the model, and a model with no documented lifetime leaves the feature inert.
    pub ttl: String,
}

impl Default for IdleCacheConfig {
    fn default() -> Self {
        Self {
            mode: IdleCacheMode::Off,
            warm_for: "30m".to_string(),
            compact_min_tokens: 0,
            ttl: String::new(),
        }
    }
}

impl IdleCacheConfig {
    pub fn warm_for_secs(&self) -> u64 {
        crate::schedule::parse_interval_secs(&self.warm_for).unwrap_or(DEFAULT_IDLE_WARM_FOR_SECS)
    }

    /// The `ttl` override, at least [`MIN_IDLE_TTL_SECS`]; `None` when empty (or
    /// malformed — the registry refuses those, so only a hand-edited file gets here).
    pub fn ttl_secs(&self) -> Option<u64> {
        crate::schedule::parse_interval_secs(&self.ttl).map(|secs| secs.max(MIN_IDLE_TTL_SECS))
    }
}
