//! What a model costs per token, including prices that depend on the prompt's
//! length.
//!
//! A vendor that prices by prompt length bills the whole request at the higher
//! price once the prompt (cache reads and writes included) is over a threshold;
//! the tokens below the threshold are not billed at the lower price. Each
//! request is priced on its own. [`Pricing::steps`] carries those thresholds,
//! [`Pricing::prices_at`] and [`Pricing::next_step_above`] answer the questions
//! a cost estimate asks, and [`Pricing::cost_usd`] bills a finished request.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::stream::Usage;

/// Steps kept per price. Vendors publish one to three (models.dev: at most
/// three); more are dropped, the highest thresholds first.
pub const MAX_PRICE_STEPS: usize = 3;

/// USD per million tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pricing {
    pub input_per_m: f64,
    pub output_per_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_per_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_per_m: Option<f64>,
    /// Prices for prompts over a size; empty for a flat price.
    #[serde(skip_serializing_if = "PriceSteps::is_empty")]
    pub steps: PriceSteps,
}

/// How a request's cost is known. An unknown price is never zero: it is `Unpriced`
/// and stays out of any sum of costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostLabel {
    /// The vendor stated the cost of the request (no adapter receives one yet).
    Reported,
    /// Tokens at a known tariff: the user's `[pricing]` or the catalog's pay-per-token
    /// price, at the step the request's own prompt selects.
    Estimated,
    /// No tariff, or a plan's reference price (the plan covers the usage: no money).
    Unpriced,
}

/// The prices a request is billed at, every rate resolved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepPrices {
    pub input_per_m: f64,
    pub output_per_m: f64,
    pub cache_read_per_m: f64,
    pub cache_write_per_m: f64,
}

impl StepPrices {
    /// A cache rate the catalog does not know is charged as plain input, not
    /// as free.
    fn new(
        input_per_m: f64,
        output_per_m: f64,
        cache_read_per_m: Option<f64>,
        cache_write_per_m: Option<f64>,
    ) -> Self {
        Self {
            input_per_m,
            output_per_m,
            cache_read_per_m: cache_read_per_m.unwrap_or(input_per_m),
            cache_write_per_m: cache_write_per_m.unwrap_or(input_per_m),
        }
    }

    /// `usage.input_tokens` is the whole prompt (see [`Usage`]): the cache reads
    /// and writes are priced at their own rates, the rest at the input rate. The
    /// output is billed once: `reasoning_tokens` is a part of `output_tokens`.
    pub fn cost_usd(&self, usage: &Usage) -> f64 {
        let m = 1_000_000.0;
        let uncached_input = usage
            .input_tokens
            .saturating_sub(usage.cache_read_tokens)
            .saturating_sub(usage.cache_write_tokens);
        uncached_input as f64 / m * self.input_per_m
            + usage.output_tokens as f64 / m * self.output_per_m
            + usage.cache_read_tokens as f64 / m * self.cache_read_per_m
            + usage.cache_write_tokens as f64 / m * self.cache_write_per_m
    }
}

impl Pricing {
    /// The prices a request whose prompt is `prompt_tokens` long is billed at:
    /// the highest step the prompt is over, else the base price.
    pub fn prices_at(&self, prompt_tokens: u64) -> StepPrices {
        self.tier_at(prompt_tokens).1
    }

    /// The exclusive threshold (zero for base) and rates selected for one request.
    pub fn tier_at(&self, prompt_tokens: u64) -> (u32, StepPrices) {
        match self
            .steps
            .as_slice()
            .iter()
            .rev()
            .find(|step| prompt_tokens > u64::from(step.above_input_tokens))
        {
            Some(step) => (step.above_input_tokens, step.prices()),
            None => (0, self.base_prices()),
        }
    }

    /// The nearest step a prompt of `prompt_tokens` has not crossed yet, as its
    /// threshold and the prices every request over it pays. A prompt exactly at
    /// the threshold has not crossed it.
    pub fn next_step_above(&self, prompt_tokens: u64) -> Option<(u32, StepPrices)> {
        self.steps
            .as_slice()
            .iter()
            .find(|step| prompt_tokens <= u64::from(step.above_input_tokens))
            .map(|step| (step.above_input_tokens, step.prices()))
    }

    /// Cost of a finished request, at the prices its prompt size selects.
    pub fn cost_usd(&self, usage: &Usage) -> f64 {
        self.prices_at(usage.input_tokens).cost_usd(usage)
    }

    fn base_prices(&self) -> StepPrices {
        StepPrices::new(
            self.input_per_m,
            self.output_per_m,
            self.cache_read_per_m,
            self.cache_write_per_m,
        )
    }
}

/// The prices of requests whose prompt is over `above_input_tokens`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PriceStep {
    pub above_input_tokens: u32,
    pub input_per_m: f64,
    pub output_per_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_per_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_per_m: Option<f64>,
}

impl PriceStep {
    pub fn prices(&self) -> StepPrices {
        StepPrices::new(
            self.input_per_m,
            self.output_per_m,
            self.cache_read_per_m,
            self.cache_write_per_m,
        )
    }

    fn is_valid(&self) -> bool {
        let rate = |v: f64| v.is_finite() && v >= 0.0;
        self.above_input_tokens > 0
            && rate(self.input_per_m)
            && rate(self.output_per_m)
            && self.cache_read_per_m.is_none_or(rate)
            && self.cache_write_per_m.is_none_or(rate)
    }
}

/// At most [`MAX_PRICE_STEPS`] steps in ascending threshold order, stored
/// inline so [`Pricing`] stays `Copy`. On the wire it is a plain list; a list
/// read from a file is cleaned up the same way [`Self::from_steps`] does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PriceSteps {
    len: u8,
    items: [PriceStep; MAX_PRICE_STEPS],
}

impl PriceSteps {
    /// Drops steps that are unusable (no threshold, a negative or non-finite
    /// rate) and a second step at a threshold already taken, sorts by
    /// threshold and keeps the first [`MAX_PRICE_STEPS`].
    pub fn from_steps(steps: impl IntoIterator<Item = PriceStep>) -> Self {
        let mut valid: Vec<PriceStep> = steps.into_iter().filter(PriceStep::is_valid).collect();
        valid.sort_by_key(|step| step.above_input_tokens);
        valid.dedup_by_key(|step| step.above_input_tokens);
        let mut out = Self::default();
        for step in valid.into_iter().take(MAX_PRICE_STEPS) {
            out.items[usize::from(out.len)] = step;
            out.len += 1;
        }
        out
    }

    pub fn as_slice(&self) -> &[PriceStep] {
        &self.items[..usize::from(self.len)]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Serialize for PriceSteps {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PriceSteps {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_steps(Vec::<PriceStep>::deserialize(
            deserializer,
        )?))
    }
}

#[cfg(test)]
#[path = "pricing_tests.rs"]
mod pricing_tests;
