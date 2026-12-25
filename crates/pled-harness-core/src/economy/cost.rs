//! The decision core (spec `2026-12-11-context-economy-design.md` §2): the expected cost
//! of three branches over the next N requests, in one cost unit (§1).
//!
//! - keep: every request carries the context, growing by Δ, read from the cache when it
//!   is warm and (re)written when it is cold;
//! - cut(R, T_eff): the next request rewrites T_eff tokens from the nearest cache point
//!   the provider can still reuse (nothing extra when the cache is cold anyway), then
//!   every request carries R tokens less;
//! - compact: one summary request on the chosen route (cached prompt or rendered
//!   transcript, at that request's own price step) plus the information loss
//!   λ·C·p_in, then the requests carry the overhead plus the compacted history.
//!
//! The branches are summed request by request, so cold caches, price steps, plan units
//! and the compaction a hard ceiling forces on the way fall out of one model instead of
//! one inequality per case. Pure: no IO.

use std::fmt;

use pled_harness_types::BillingUnit;

use super::horizon::LAMBDA_MID_WORK;

const PER_M: f64 = 1_000_000.0;
/// Longest horizon summed; a break-even beyond it is reported as none.
pub const MAX_HORIZON: u32 = 2_000;
/// Uncached prefill speed when nothing was measured (≈ 3 s per 70K tokens).
pub const DEFAULT_REWRITE_TOKENS_PER_S: f64 = 23_000.0;
/// Output speed when neither a measurement nor the catalog knows one (a summary of
/// 4K tokens ≈ 80 s): the low end of hosted models, so a summary's wait is not missed.
pub const DEFAULT_OUTPUT_TOKENS_PER_S: f64 = 50.0;

/// USD per million tokens at one prompt-size step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepPrices {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    /// What a (re)written prompt token costs; the input price where writes are free.
    pub cache_write: f64,
}

impl From<pled_harness_types::StepPrices> for StepPrices {
    fn from(p: pled_harness_types::StepPrices) -> Self {
        Self {
            input: p.input_per_m,
            output: p.output_per_m,
            cache_read: p.cache_read_per_m,
            cache_write: p.cache_write_per_m,
        }
    }
}

/// The route's tariff. Every request is priced at the step its own prompt selects
/// (`Pricing::prices_at`): a cut that brings the prompt back under a threshold pays the
/// lower step, a growth past it the higher one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prices(pub pled_harness_types::Pricing);

impl Prices {
    #[cfg(test)]
    pub fn flat(step: StepPrices) -> Self {
        Self(pled_harness_types::Pricing {
            input_per_m: step.input,
            output_per_m: step.output,
            cache_read_per_m: Some(step.cache_read),
            cache_write_per_m: Some(step.cache_write),
            ..Default::default()
        })
    }

    /// The step a request of `prompt_tokens` is billed at (the whole request).
    pub fn at(&self, prompt_tokens: u32) -> StepPrices {
        self.0.prices_at(u64::from(prompt_tokens)).into()
    }
}

/// `[context.economy]` weights: `cost = usd + time·seconds + quota·units`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub time_per_s: f64,
    pub quota: f64,
}

/// Probability that the cache is warm (`p_hit` included) for: a request sent right now
/// (the summary asked of the cached prompt), the next request carrying the context,
/// and each later one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CacheOdds {
    pub now: f64,
    pub first: f64,
    pub later: f64,
}

/// Everything the decision reads; filled by the caller (`economy::evaluate`).
#[derive(Clone, Debug, PartialEq)]
pub struct Inputs {
    pub tariff: Tariff,
    pub weights: Weights,
    pub rewrite_tokens_per_s: f64,
    pub cache: CacheOdds,
    /// C: the prompt the next request carries (system prompt, tools, history).
    pub context: u32,
    /// The common prefix of C and the last request actually sent on this route.
    pub reusable: u32,
    /// The part of C before the history (system prompt, tools): still cached after a
    /// compaction rewrote the history.
    pub overhead: u32,
    /// W, the window.
    pub window: u32,
    /// θ: compact at this fraction of the window whatever the cost.
    pub ceiling: f32,
    /// Room the next reply needs in the window: the ceiling never sits past `W − it`.
    pub reply_reserve: u32,
    /// θ_q: compact at this prompt size whatever the cost.
    pub quality: Option<u32>,
    /// N: requests expected to carry this context.
    pub horizon: u32,
    /// Δ: tokens each request adds.
    pub growth: u32,
    pub output_per_request: u32,
    /// λ: share of the context a summary makes the model re-acquire.
    pub lambda: f64,
    /// Entire next prompt after compaction, including overhead, in provider tokens.
    pub compacted: u32,
    /// The executable summary request. Absent for an empty fold or unknown tariff.
    pub summary: Option<Summary>,
}

/// One candidate batch of cuts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// R: tokens the batch removes.
    pub removed: u32,
    /// T_eff: tokens the next request rewrites, from the nearest reusable cache point.
    pub rewrite: u32,
    /// Reasoning the provider drops after the cut (counted at the input price).
    pub lost_reasoning: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ceiling {
    /// C ≥ θ·W.
    Window,
    /// C ≥ θ_q.
    Quality,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Keep,
    Cut,
    Compact,
    /// A hard ceiling: compact whatever the cost.
    Forced(Ceiling),
}

/// The verdict with the branch costs it compared (for logs and the counter line).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    pub verdict: Verdict,
    pub keep: f64,
    pub cut: Option<f64>,
    /// `None` when compaction cannot be priced or would not shrink the prompt.
    pub compact: Option<f64>,
}

impl fmt::Display for Decision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let opt = |v: Option<f64>| v.map_or_else(|| "-".to_string(), |v| format!("{v:.4}"));
        write!(
            f,
            "{:?} keep={:.4} cut={} compact={}",
            self.verdict,
            self.keep,
            opt(self.cut),
            opt(self.compact)
        )
    }
}

/// A verified quota needs no reference price. Unknown monetary rates, on the
/// other hand, must never turn into free input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tariff {
    Api(Prices),
    Proxy(Prices),
    Tokens,
    Requests,
}

impl Tariff {
    pub fn billing(&self) -> BillingUnit {
        match self {
            Self::Api(_) => BillingUnit::Money,
            Self::Proxy(_) => BillingUnit::Unknown,
            Self::Tokens => BillingUnit::PlanTokens,
            Self::Requests => BillingUnit::PlanRequests,
        }
    }

    fn cost(
        &self,
        weights: Weights,
        prompt: u32,
        tokens: f64,
        requests: f64,
        charge: impl FnOnce(StepPrices) -> f64,
    ) -> f64 {
        match self {
            Self::Api(prices) => charge(prices.at(prompt)) / PER_M,
            Self::Proxy(prices) => weights.quota * charge(prices.at(prompt)) / PER_M,
            Self::Tokens => weights.quota * tokens,
            Self::Requests => weights.quota * requests,
        }
    }

    fn request(&self, weights: Weights, input: u32, read: f64, output: u32) -> f64 {
        let written = f64::from(input) - read;
        let output = f64::from(output);
        self.cost(weights, input, f64::from(input) + output, 1.0, |p| {
            read * p.cache_read + written * p.cache_write + output * p.output
        })
    }
}

pub fn unit_label(billing: BillingUnit) -> &'static str {
    match billing {
        BillingUnit::Money => "USD",
        BillingUnit::Unknown => "plan proxy (reference tariff, not billed USD)",
        BillingUnit::PlanTokens => "plan tokens (input + output)",
        BillingUnit::PlanRequests => "plan requests",
    }
}

/// What one route charges, to compare a request across routes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteRates {
    pub tariff: Tariff,
    pub rewrite_tokens_per_s: f64,
    pub output_tokens_per_s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub rates: RouteRates,
    pub input: u32,
    /// Only the prefix sent previously is reusable, never the trailing instruction.
    pub reusable: u32,
    pub output: u32,
}

impl Summary {
    pub fn cost(&self, weights: Weights, warm: f64) -> f64 {
        let read = warm * f64::from(self.reusable.min(self.input));
        let written = f64::from(self.input) - read;
        let output = f64::from(self.output);
        self.rates
            .tariff
            .request(weights, self.input, read, self.output)
            + weights.time_per_s
                * (written / self.rates.rewrite_tokens_per_s.max(1.0)
                    + output / self.rates.output_tokens_per_s.max(1.0))
    }
}

impl Inputs {
    fn seconds(&self, uncached_tokens: f64) -> f64 {
        uncached_tokens / self.rewrite_tokens_per_s.max(1.0)
    }

    /// `input` already includes everything added since the previous send.
    fn request(&self, input: u32, reusable: u32, warm: f64) -> f64 {
        #[cfg(test)]
        cost_tests::STEPS.set(cost_tests::STEPS.get() + 1);
        let read = warm * f64::from(reusable.min(input));
        let written = f64::from(input) - read;
        self.tariff
            .request(self.weights, input, read, self.output_per_request)
            + self.weights.time_per_s * self.seconds(written)
    }

    fn warm(&self, k: u32) -> f64 {
        if k == 0 {
            self.cache.first
        } else {
            self.cache.later
        }
    }

    /// The prompt size a hard ceiling compacts at: `min(θ·W, θ_q)`.
    fn cap(&self) -> Option<u32> {
        let window = (self.window > 0).then(|| self.window_cap());
        match (window, self.quality) {
            (Some(w), Some(q)) => Some(w.min(q)),
            (w, q) => w.or(q),
        }
    }

    /// θ·W, and never past what leaves the reply its room in the window.
    fn window_cap(&self) -> u32 {
        let by_ceiling = (f64::from(self.window) * f64::from(self.ceiling)) as u32;
        by_ceiling.min(self.window.saturating_sub(self.reply_reserve))
    }

    /// Per-request costs of a branch over `n` requests: the first carries `start` tokens,
    /// `first_reusable` of them readable; growth Δ is between requests. A request that
    /// would carry the hard ceiling first pays the compaction the ceiling forces (λ
    /// mid-work: it lands wherever the ceiling is hit) and goes on from the compacted
    /// size. Summing past the ceiling, instead of cutting the horizon short there,
    /// charges every branch the compaction it cannot avoid.
    fn branch(&self, start: u32, first_reusable: u32, n: u32) -> impl Iterator<Item = f64> {
        let cap = self.cap();
        let (mut prompt, mut reusable) = (start, first_reusable);
        (0..n).map(move |k| {
            let mut cost = 0.0;
            if k > 0
                && cap.is_some_and(|cap| prompt >= cap)
                && self.compacted < prompt
                && let Some(summary) = self.comparable_summary()
            {
                cost += self.compact_once_at(summary, prompt, LAMBDA_MID_WORK, self.warm(k));
                prompt = self.compacted;
                reusable = self.overhead;
            }
            cost += self.request(prompt, reusable, self.warm(k));
            reusable = prompt;
            prompt = prompt.saturating_add(self.growth);
            cost
        })
    }

    fn keep_branch(&self, n: u32) -> impl Iterator<Item = f64> {
        self.branch(self.context, self.reusable, n)
    }

    /// The cut branch, the one-off loss excluded.
    fn cut_branch(&self, cut: &Cut, n: u32) -> impl Iterator<Item = f64> {
        let base = self.context.saturating_sub(cut.removed);
        self.branch(base, base.saturating_sub(cut.rewrite).min(self.reusable), n)
    }

    /// The compact branch after the summary: the first request rewrites all but the
    /// overhead.
    fn compact_branch(&self, n: u32) -> impl Iterator<Item = f64> {
        self.branch(self.compacted, self.overhead.min(self.reusable), n)
    }

    fn cut_once(&self, cut: &Cut) -> f64 {
        let lost = f64::from(cut.lost_reasoning);
        self.loss_cost(lost, self.context)
    }

    fn comparable_summary(&self) -> Option<Summary> {
        self.summary
            .filter(|s| s.rates.tariff.billing() == self.tariff.billing())
    }

    fn loss_cost(&self, lost: f64, context: u32) -> f64 {
        self.tariff
            .cost(self.weights, context, lost, 0.0, |p| lost * p.input)
            + self.weights.time_per_s * self.seconds(lost)
    }

    fn compact_once(&self) -> Option<f64> {
        let summary = self.comparable_summary()?;
        (self.compacted < self.context)
            .then(|| self.compact_once_at(summary, self.context, self.lambda, self.cache.now))
    }

    fn compact_once_at(&self, mut summary: Summary, context: u32, lambda: f64, now: f64) -> f64 {
        // Future forced folds have no transcript yet. Project the branch's change
        // in size onto today's request, retaining its route, tariff steps and mode.
        let delta = i64::from(context) - i64::from(self.context);
        let project = |size| (i64::from(size) + delta).clamp(0, i64::from(u32::MAX)) as u32;
        summary.input = project(summary.input);
        if summary.reusable > 0 {
            summary.reusable = project(summary.reusable);
        }
        summary.cost(self.weights, now) + self.loss_cost(lambda * f64::from(context), context)
    }

    /// The hard override, if one applies.
    pub fn forced(&self) -> Option<Ceiling> {
        if self.window > 0 && self.context >= self.window_cap() {
            return Some(Ceiling::Window);
        }
        self.quality
            .filter(|q| self.context >= *q)
            .map(|_| Ceiling::Quality)
    }
}

/// The cut branch over `inputs.horizon` requests.
pub fn cut_cost(inputs: &Inputs, cut: &Cut) -> f64 {
    let n = inputs.horizon.min(MAX_HORIZON);
    inputs.cut_once(cut) + inputs.cut_branch(cut, n).sum::<f64>()
}

/// Soft context-pressure credit for removing `removed` tokens under `pressure` in
/// `[0.0, 1.0]`, expressed in the tariff's own cost unit so warm-cache tool pruning
/// triggers well before the hard compaction cliff on large windows.
pub fn cut_pressure_bonus(inputs: &Inputs, removed: u32, pressure: f64) -> f64 {
    let pressure = pressure.clamp(0.0, 1.0);
    if pressure <= 0.0 || removed == 0 {
        return 0.0;
    }
    let removed = f64::from(removed);
    inputs
        .tariff
        .cost(inputs.weights, inputs.context, removed, 0.0, |p| {
            let spread = (p.cache_write - p.cache_read).max(0.0);
            removed * spread * pressure
        })
        * match inputs.tariff {
            Tariff::Api(_) | Tariff::Proxy(_) => 1.0,
            Tariff::Tokens => pressure,
            Tariff::Requests => 0.0,
        }
}

/// Compare keep, the cheapest cut already priced by the caller, and compaction.
pub fn decide(inputs: &Inputs, cut_cost: Option<f64>) -> Decision {
    let n = inputs.horizon.min(MAX_HORIZON);
    let keep: f64 = inputs.keep_branch(n).sum();
    let compact = inputs
        .compact_once()
        .map(|once| once + inputs.compact_branch(n).sum::<f64>());
    let verdict = if let Some(ceiling) = inputs.forced() {
        Verdict::Forced(ceiling)
    } else {
        let mut best = (Verdict::Keep, keep);
        if let Some(c) = cut_cost.filter(|c| *c < best.1) {
            best = (Verdict::Cut, c);
        }
        if let Some(c) = compact.filter(|c| *c < best.1) {
            best = (Verdict::Compact, c);
        }
        best.0
    };
    Decision {
        verdict,
        keep,
        cut: cut_cost,
        compact,
    }
}

/// The first number of requests after which the cut is no dearer than keeping; `None`
/// past [`MAX_HORIZON`].
pub fn cut_break_even(inputs: &Inputs, cut: &Cut) -> Option<u32> {
    break_even(
        inputs.cut_once(cut),
        inputs.cut_branch(cut, MAX_HORIZON),
        inputs.keep_branch(MAX_HORIZON),
    )
}

/// [`cut_break_even`] for compaction.
pub fn compact_break_even(inputs: &Inputs) -> Option<u32> {
    break_even(
        inputs.compact_once()?,
        inputs.compact_branch(MAX_HORIZON),
        inputs.keep_branch(MAX_HORIZON),
    )
}

/// The first request count after which `once` plus `branch` is no dearer than `keep`.
fn break_even(
    once: f64,
    branch: impl Iterator<Item = f64>,
    keep: impl Iterator<Item = f64>,
) -> Option<u32> {
    let mut diff = once;
    branch.zip(keep).zip(1..).find_map(|((b, k), n)| {
        diff += b - k;
        (diff <= 0.0).then_some(n)
    })
}

#[cfg(test)]
#[path = "cost_tests.rs"]
pub(super) mod cost_tests;
