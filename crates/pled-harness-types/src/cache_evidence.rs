//! What a route's real traffic says about its prompt cache: aggregated, a few counters per
//! route, never a log of requests. The daemon folds one [`CacheObservation`] per model
//! response into the route's [`CacheEvidence`] and [`CacheEvidence::apply`] corrects the
//! built-in prior of the route's [`CacheProfile`] with it (spec
//! `2026-12-11-context-economy-design.md` §6, "online correction").
//!
//! Pure arithmetic: persistence is `pled-harness-store`, the in-memory copy the registry's.

use serde::{Deserialize, Serialize};

use crate::economy::{CacheGranularity, CacheProfile};

#[cfg(test)]
#[path = "cache_evidence_tests.rs"]
mod cache_evidence_tests;

/// A prefix is surely cached within this gap of the request that wrote it (every provider's
/// lifetime is longer): a miss inside it is the cache's unreliability, not its expiry, so the
/// request feeds `p_hit` and never the lifetime bounds.
pub const SHORT_GAP_SECS: u32 = 60;
/// `p_hit` is a running mean over this many samples, an EWMA of that weight after them.
pub const P_HIT_WINDOW: u32 = 20;
/// `p_hit` is applied to the profile from this many samples on.
pub const MIN_P_SAMPLES: u32 = 5;
/// The granularity is corrected from this many cuts on.
pub const MIN_CUTS: u32 = 3;
/// A cut that reuses all but this many tokens of the kept prefix counts as exact.
pub const EXACT_SLACK_TOKENS: u64 = 16;

/// `read` over `expected`, within 0..=1 (a gateway may report reads past the prompt).
pub fn share(read: u64, expected: u64) -> f32 {
    if expected == 0 {
        return 0.0;
    }
    (read as f64 / expected as f64).min(1.0) as f32
}

/// Evidence of a live prefix for TTL probes, not a token estimate.
pub fn ttl_hit(read: u64, expected: u64) -> bool {
    expected > 0 && read.saturating_mul(2) >= expected
}

/// One finished request, compared with what the previous request left in the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheObservation {
    /// The request extended the previous one (same history, new messages appended).
    Append {
        /// Seconds between the end of the previous response and this request.
        gap_secs: u32,
        /// Prompt tokens of the previous request: the prefix that was cached.
        expected_tokens: u64,
        /// `cache_read_tokens` this response reported.
        read_tokens: u64,
    },
    /// The history was cut between the two requests.
    Cut {
        gap_secs: u32,
        /// Tokens before the first changed one: the most a provider can reuse.
        kept_tokens: u64,
        read_tokens: u64,
    },
}

/// The aggregate of one route's observations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheEvidence {
    /// Mean share of the cached prefix that short-gap append requests read back (read
    /// tokens over expected, not "read at least half": money is in tokens).
    pub p_hit: f32,
    pub p_samples: u32,
    /// Mean share of the kept prefix that requests after a cut read back.
    pub cut_share: f32,
    /// The longest gap after which a prefix was still read.
    pub ttl_lo_secs: Option<u32>,
    /// The shortest gap after which it was not.
    pub ttl_hi_secs: Option<u32>,
    /// Cuts applied while the cache was alive, and how they went.
    pub cuts: u32,
    /// Cuts that reused the whole kept prefix (within [`EXACT_SLACK_TOKENS`]).
    pub cuts_exact: u32,
    /// Cuts that reused (almost) nothing.
    pub cuts_none: u32,
    /// The most kept tokens a partially reusing cut failed to read.
    pub cut_lost_max: u32,
    /// Observations folded so far (saturating): the row's version, so a stale write loses.
    pub observations: u32,
}

impl CacheEvidence {
    /// Folds `obs` in. `min_cacheable` is the route's shortest cacheable prompt: shorter
    /// prefixes say nothing. Returns whether the aggregate changed.
    pub fn fold(&mut self, obs: CacheObservation, min_cacheable: u32) -> bool {
        let before = *self;
        match obs {
            CacheObservation::Append {
                gap_secs,
                expected_tokens,
                read_tokens,
            } => {
                if expected_tokens < u64::from(min_cacheable) {
                    return false;
                }
                if self.known_alive(gap_secs) {
                    self.fold_share(share(read_tokens, expected_tokens));
                } else if ttl_hit(read_tokens, expected_tokens) {
                    self.ttl_lo_secs =
                        Some(self.ttl_lo_secs.map_or(gap_secs, |lo| lo.max(gap_secs)));
                    // A hit past the recorded miss: that miss was not the lifetime.
                    if self.ttl_hi_secs.is_some_and(|hi| hi <= gap_secs) {
                        self.ttl_hi_secs = None;
                    }
                } else {
                    self.ttl_hi_secs =
                        Some(self.ttl_hi_secs.map_or(gap_secs, |hi| hi.min(gap_secs)));
                }
            }
            CacheObservation::Cut {
                gap_secs,
                kept_tokens,
                read_tokens,
            } => {
                if kept_tokens < u64::from(min_cacheable) || !self.known_alive(gap_secs) {
                    return false;
                }
                let lost = kept_tokens.saturating_sub(read_tokens);
                // Running mean over the cuts (the count is the window: cuts are rare).
                let n = self.cuts.min(P_HIT_WINDOW) as f32;
                self.cut_share += (share(read_tokens, kept_tokens) - self.cut_share) / (n + 1.0);
                self.cuts = self.cuts.saturating_add(1);
                if lost <= EXACT_SLACK_TOKENS {
                    self.cuts_exact = self.cuts_exact.saturating_add(1);
                } else if read_tokens.saturating_mul(10) < kept_tokens {
                    self.cuts_none = self.cuts_none.saturating_add(1);
                } else {
                    let lost = u32::try_from(lost).unwrap_or(u32::MAX);
                    self.cut_lost_max = self.cut_lost_max.max(lost);
                }
            }
        }
        self.observations = self.observations.saturating_add(1);
        *self != before
    }

    /// Whether a prefix last used `gap_secs` ago is known to still be cached.
    fn known_alive(&self, gap_secs: u32) -> bool {
        gap_secs <= SHORT_GAP_SECS || self.ttl_lo_secs.is_some_and(|lo| gap_secs <= lo)
    }

    fn fold_share(&mut self, share: f32) {
        let n = self.p_samples.min(P_HIT_WINDOW);
        let weight = 1.0 / (n as f32 + 1.0);
        self.p_hit += (share - self.p_hit) * weight;
        self.p_samples = self.p_samples.saturating_add(1);
    }

    /// Corrects `profile` (the prior) with what was observed. Only what the evidence can
    /// state changes; everything else stays as the prior had it. With few samples the
    /// lower of the prior and the evidence is taken: thin data never makes the cache
    /// look better than either says.
    pub fn apply(&self, profile: &mut CacheProfile) {
        let blend = |prior: f32, seen: f32, samples: u32, enough: u32| {
            let seen = seen.clamp(0.0, 1.0);
            if samples >= enough {
                seen
            } else {
                prior.min(seen)
            }
        };
        if self.p_samples > 0 {
            profile.p_hit = blend(profile.p_hit, self.p_hit, self.p_samples, MIN_P_SAMPLES);
        }
        if self.cuts > 0 {
            let prior = profile.cut_reuse();
            profile.cut_reuse = Some(blend(prior, self.cut_share, self.cuts, MIN_CUTS));
        }
        self.apply_ttl(profile);
        self.apply_granularity(profile);
    }

    fn apply_ttl(&self, profile: &mut CacheProfile) {
        let prior = profile.ttl_secs;
        // A miss can rule out a prior, but only a hit supplies a lower bound.
        profile.ttl_secs = prior
            .filter(|p| self.ttl_lo_secs.is_none_or(|lo| *p >= lo))
            .filter(|p| self.ttl_hi_secs.is_none_or(|hi| *p < hi))
            .or(self.ttl_lo_secs)
            // A refuted prior with no hit to bound the lifetime from below: it lies in
            // [`SHORT_GAP_SECS`, miss), a quarter under the miss is the estimate. With none
            // at all, every gap, a night's included, would read as warm.
            .or_else(|| {
                prior
                    .and(self.ttl_hi_secs)
                    .map(|hi| (hi - hi / 4).max(SHORT_GAP_SECS))
            });
    }

    /// Only the strong signal is learnt from traffic: most cuts read (almost) nothing back,
    /// so the cache is best-effort. Kept sizes are the history's token estimate, whose error
    /// on a long prompt exceeds any cache step, so exact-vs-step is left to the known sizes of
    /// `pled calibrate`. A breakpoint cache is the client's own protocol, never relearnt: a
    /// cut deeper than its breakpoints reads nothing by design.
    fn apply_granularity(&self, profile: &mut CacheProfile) {
        if self.cuts < MIN_CUTS
            || matches!(profile.granularity, CacheGranularity::Breakpoints { .. })
        {
            return;
        }
        if self.cuts_none * 2 > self.cuts {
            profile.granularity = CacheGranularity::BestEffort;
        }
    }
}
