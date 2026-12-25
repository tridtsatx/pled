//! How many requests will carry this context (N), how likely the cache is warm when
//! they go out, and how much a summary loses (λ). Pure functions over what the caller
//! gathered; the sources, in order: the model's own hint, the project's statistics,
//! fixed defaults, then hard bounds.

use pled_harness_types::ModelTier;

use super::cost::MAX_HORIZON;
use super::state::Phase;

/// Maximum expected remaining requests inferred from a high-tool-step loop.
pub(crate) const TOOL_LOOP_MAX_HORIZON: u32 = 32;
/// Only large windows apply a soft context-pressure bonus for tool pruning.
pub(crate) const LARGE_WINDOW_MIN: u32 = 500_000;
/// Prompt size above which soft context pressure starts encouraging tool pruning.
pub(crate) const PRESSURE_START_TOKENS: u32 = 160_000;
/// Prompt size at which soft context pressure reaches full strength (`1.0`).
pub(crate) const PRESSURE_FULL_TOKENS: u32 = 400_000;
/// Requests per subagent run when the project has no history yet.
pub(crate) const DEFAULT_SUBAGENT_REQUESTS: u32 = 20;
/// Share of user think times longer than the cache TTL when none was observed.
pub(crate) const DEFAULT_P_THINK_LONGER: f64 = 0.5;

/// λ mid-work: a summary makes the model re-read about a quarter of what it held.
pub(crate) const LAMBDA_MID_WORK: f64 = 0.25;
/// λ at a subtask boundary: little of the old context is still needed.
pub(crate) const LAMBDA_BOUNDARY: f64 = 0.02;

pub(crate) fn lambda(phase: Phase) -> f64 {
    match phase {
        Phase::MidWork => LAMBDA_MID_WORK,
        Phase::Boundary => LAMBDA_BOUNDARY,
        Phase::Requested => 0.0,
    }
}

/// Where N came from (for the decision log).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Hint,
    Stats,
    Default,
}

/// N for an agent that has sent `done` requests this turn (a subagent: this run).
/// The main agent's context also carries the next user turn; a subagent ends with its
/// task. A hard ceiling on the way does not shorten N: the cost model charges each
/// branch the compaction it forces (`cost::Inputs::branch`).
pub(crate) fn horizon(
    hint: Option<u32>,
    typical: Option<u32>,
    done: u32,
    main: bool,
) -> (u32, Source) {
    let (n, source) = match (hint.filter(|n| *n > 0), typical) {
        (Some(n), _) => (n, Source::Hint),
        (None, Some(t)) => (expected(t, done, main), Source::Stats),
        (None, None) => {
            let t = if main {
                DEFAULT_REQUESTS_PER_TURN
            } else {
                DEFAULT_SUBAGENT_REQUESTS
            };
            (expected(t, done, main), Source::Default)
        }
    };
    (n.min(MAX_HORIZON), source)
}

/// Requests per user turn when the project has no history yet.
pub(crate) const DEFAULT_REQUESTS_PER_TURN: u32 = 10;

/// Scale `base` upward when recent history shows a high-tool-step loop (many tool steps
/// per prose reply). Returns `base` unchanged when there are too few tool steps or the
/// tool-to-prose ratio is low.
pub(crate) fn tool_loop_horizon(base: u32, tool_steps: u32, prose_replies: u32) -> u32 {
    if tool_steps < 4 {
        return base;
    }
    let ratio = tool_steps / prose_replies.max(1);
    let by_ratio = match ratio {
        0..=2 => return base,
        3 => 16,
        4..=5 => 20,
        6..=7 => 24,
        8..=9 => 28,
        _ => TOOL_LOOP_MAX_HORIZON,
    };
    base.max(by_ratio).min(MAX_HORIZON)
}

/// Soft context-pressure factor in `[0.0, 1.0]` for large (`>= 500K`) windows once the
/// prompt grows past `160K` tokens, ramping linearly to `1.0` at `400K`.
pub(crate) fn context_pressure(context: u32, window: u32) -> f64 {
    if window < LARGE_WINDOW_MIN || context <= PRESSURE_START_TOKENS {
        return 0.0;
    }
    let span = f64::from(PRESSURE_FULL_TOKENS.saturating_sub(PRESSURE_START_TOKENS)).max(1.0);
    (f64::from(context - PRESSURE_START_TOKENS) / span).clamp(0.0, 1.0)
}

fn expected(typical: u32, done: u32, main: bool) -> u32 {
    let rest = typical.saturating_sub(done).max(1);
    if main {
        rest.saturating_add(typical)
    } else {
        rest
    }
}

/// Warm odds of a request after the next one: a turn boundary every `per_turn`
/// requests finds the cache cold with probability `p_think_longer`.
pub(crate) fn later_warm(p_hit: f64, p_think_longer: f64, per_turn: u32) -> f64 {
    p_hit * (1.0 - p_think_longer / f64::from(per_turn.max(1)))
}

/// How long a subagent on a model of `tier` runs when the project has no record.
pub(crate) fn fallback_run_secs(tier: Option<ModelTier>) -> u64 {
    match tier {
        Some(ModelTier::Frontier) => 600,
        Some(ModelTier::Standard) | None => 300,
        Some(ModelTier::Flash) => 120,
        Some(ModelTier::Nano) => 60,
    }
}

/// One live subagent: how long it has run, past runs of its model (seconds,
/// ascending), and the fallback length.
pub(crate) struct Live<'a> {
    pub elapsed: u64,
    pub past: &'a [u64],
    pub fallback: u64,
}

/// Probability that no live subagent reports within `ttl` seconds, i.e. that the main
/// agent's cache is cold when the first report starts its next turn. Per subagent the
/// survival of past runs: P(D > e + ttl | D > e).
pub(crate) fn p_wait_longer(live: &[Live<'_>], ttl: u64) -> f64 {
    live.iter()
        .map(|l| {
            let longer = |t: u64| l.past.len() - l.past.partition_point(|d| *d <= t);
            match longer(l.elapsed) {
                _ if l.past.is_empty() => {
                    if l.fallback > l.elapsed.saturating_add(ttl) {
                        1.0
                    } else {
                        0.0
                    }
                }
                // Longer than every past run: no evidence either way.
                0 => 0.5,
                alive => longer(l.elapsed.saturating_add(ttl)) as f64 / alive as f64,
            }
        })
        .product()
}

#[cfg(test)]
#[path = "horizon_tests.rs"]
mod horizon_tests;
