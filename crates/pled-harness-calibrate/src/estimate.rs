//! Preflight budget: nominal prompt sizes, no cache discounts, full output caps and every
//! optional branch. Framing, retries and a foreign CLI's own context/output are not knowable.

use pled_harness_types::Pricing;

use crate::scenarios::{
    DEEP_PCT, EDIT_PCTS, LATENCY_DIVISORS, MIN_SIZES, REPLY_TOKENS, TAIL_PCT, USER_TOKENS,
};
use crate::{Options, mid_edit, quality};

#[cfg(test)]
#[path = "estimate_tests.rs"]
mod estimate_tests;

#[derive(Debug)]
pub struct Estimate {
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    pub usd: Option<f64>,
}

/// Pass a tariff only for a metered API, never a subscription's reference price.
pub fn estimate(
    opts: &Options,
    direct: bool,
    window: Option<u32>,
    pricing: Option<Pricing>,
) -> Estimate {
    let mut budget = Estimate {
        requests: 0,
        input: 0,
        output: 0,
        usd: pricing.map(|_| 0.0),
    };
    let mut add = |count: u64, input: u64, cap: u32| {
        budget.requests += count;
        budget.input += count * input;
        budget.output += count * u64::from(cap);
        if let (Some(tariff), Some(usd)) = (pricing, &mut budget.usd) {
            let p = tariff.prices_at(input);
            let rate = p.input_per_m.max(p.cache_write_per_m);
            *usd += count as f64 * (input as f64 * rate + f64::from(cap) * p.output_per_m) / 1e6;
        }
    };
    let cap = opts.max_output_tokens;
    let pair = (USER_TOKENS + REPLY_TOKENS) as u64;
    let pairs = (u64::from(opts.history_tokens) / pair).max(8);
    let mut base = pairs * pair + USER_TOKENS as u64;
    add(1 + u64::from(opts.repeats), base, cap);
    for _ in 0..opts.appends {
        base += pair / 4;
        add(1, base, cap);
    }
    if direct {
        // Density samples: question only, then 6000 characters at ~4 chars/token.
        add(1, 0, cap);
        add(1, 1_500, cap);
        add(2, base - pair, cap);
        add(EDIT_PCTS.len() as u64, base, cap);
        let turns = pairs + u64::from(opts.appends);
        for pct in [DEEP_PCT, TAIL_PCT].into_iter().chain(EDIT_PCTS) {
            let before = (turns * pct as u64 / 100).clamp(1, turns - 1);
            add(
                1,
                before.min(pairs) * pair + before.saturating_sub(pairs) * pair / 4,
                cap,
            );
        }
        for divisor in LATENCY_DIVISORS {
            add(1, u64::from(opts.history_tokens) / divisor as u64, cap);
        }
        for size in MIN_SIZES {
            add(2, size as u64, cap);
        }
        let reply = mid_edit::MAX_OUTPUT_TOKENS;
        let questions = mid_edit::QUESTIONS.len() as u64;
        for i in 0..questions {
            add(1, i * u64::from(reply), reply);
        }
        add(4, questions * u64::from(reply), reply);
    }
    if opts.ttl {
        let gaps = opts.ttl_gaps.len() as u64 + u64::from(opts.ttl_refine);
        let tokens = u64::from(opts.ttl_tokens);
        add(2 * gaps, tokens, cap);
        add(gaps, tokens + 400, cap);
    }
    if opts.quality
        && let Some(window) = window
    {
        let window = window.min(opts.quality_max_tokens);
        add(
            1,
            quality::SAMPLE_CHARS as u64 / 4,
            quality::MAX_OUTPUT_TOKENS,
        );
        for &fill in &opts.quality_fills {
            let tokens = (f64::from(window) * f64::from(fill)).round() as u64;
            add(
                2 * u64::from(opts.quality_seeds),
                tokens,
                quality::MAX_OUTPUT_TOKENS,
            );
        }
    }
    budget
}
