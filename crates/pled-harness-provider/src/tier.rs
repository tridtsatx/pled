//! Model tiers: how capable the daemon rates a model, from what is known about it.
//!
//! A tier is a fact about the model, not about the name it is sold under:
//!
//! 1. the user's pin (`[[providers.<id>.models]] tier = "…"`) wins;
//! 2. a family rule fixes the lines that are built small (`-nano`, `-lite`) and
//!    caps the ones a vendor sells as its cheaper line (`-flash`, `-mini`, `haiku`)
//!    — a word of the id, never a substring (`gemini` is not `mini`);
//! 3. the reference catalog's intelligence index decides the rest
//!    ([`FRONTIER_INTEL`], [`STANDARD_INTEL`], [`FLASH_INTEL`]); a model it does not
//!    rate is placed by its output price instead;
//! 4. a window too small to work in caps the result;
//! 5. a model nothing rates (no intelligence index, no price) is still placed, and
//!    flagged [`ModelInfo::tier_estimated`]: by name ([`ESTIMATE_WORDS`]: a vendor's
//!    cheaper line, `swe-*`), else standard, under the same window cap.
//!
//! A speed lane of a model (`-fast`, `-priority`: the same weights served faster
//! for more money) is the same model: it takes its base model's tier and
//! intelligence ([`lane_base`]).

use std::collections::HashMap;

use pled_harness_types::{ModelInfo, ModelKind, ModelRoute, ModelTier};

#[cfg(test)]
#[path = "tier_tests.rs"]
mod tier_tests;

/// Intelligence index from which a model is frontier.
pub const FRONTIER_INTEL: f32 = 45.0;
/// ... standard.
pub const STANDARD_INTEL: f32 = 30.0;
/// ... flash; anything below is nano.
pub const FLASH_INTEL: f32 = 15.0;

/// Output price per million tokens (USD) from which an unrated model is placed
/// one tier up: `>= 10` frontier, `>= 3` standard, `>= 0.5` flash, else nano.
const PRICE_STEPS: [(f64, ModelTier); 3] = [
    (10.0, ModelTier::Frontier),
    (3.0, ModelTier::Standard),
    (0.5, ModelTier::Flash),
];

/// Windows below these cap the tier at flash / nano.
const FLASH_MIN_WINDOW: u32 = 64_000;
const NANO_MIN_WINDOW: u32 = 16_000;

/// Trailing words that name a serving lane of the same model.
const LANE_MARKERS: &[&str] = &["fast", "priority", "turbo"];

enum Rule {
    /// Always this tier, whatever the score says.
    Force(ModelTier),
    /// At most this tier.
    Cap(ModelTier),
}

/// Words of a model id → rule. First match wins.
const FAMILY_RULES: &[(&str, Rule)] = &[
    ("nano", Rule::Force(ModelTier::Nano)),
    ("lite", Rule::Force(ModelTier::Nano)),
    ("flash", Rule::Cap(ModelTier::Standard)),
    ("mini", Rule::Cap(ModelTier::Standard)),
    ("haiku", Rule::Cap(ModelTier::Flash)),
];

/// Words of a model id that place a model nothing rates (only the guess for a
/// model with no intelligence index and no price): a vendor's cheaper lines are
/// flash, its own coding models (`swe-*`) standard.
const ESTIMATE_WORDS: &[(&str, ModelTier)] = &[
    ("flash", ModelTier::Flash),
    ("mini", ModelTier::Flash),
    ("haiku", ModelTier::Flash),
    ("swe", ModelTier::Standard),
];

fn words(id: &str) -> Vec<String> {
    id.rsplit('/')
        .next()
        .unwrap_or(id)
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The model `id` is a speed lane of: the id without its trailing lane word
/// (`gpt-6-2-sol-priority` → `gpt-6-2-sol`). `None` for an id that is not a lane.
pub fn lane_base(id: &str) -> Option<String> {
    let (rest, last) = id.rsplit_once(['-', ':'])?;
    (!rest.is_empty() && LANE_MARKERS.contains(&last.to_ascii_lowercase().as_str()))
        .then(|| rest.to_string())
}

fn from_intelligence(intel: f32) -> ModelTier {
    if intel >= FRONTIER_INTEL {
        ModelTier::Frontier
    } else if intel >= STANDARD_INTEL {
        ModelTier::Standard
    } else if intel >= FLASH_INTEL {
        ModelTier::Flash
    } else {
        ModelTier::Nano
    }
}

fn from_price(output_per_m: f64) -> ModelTier {
    PRICE_STEPS
        .iter()
        .find(|(from, _)| output_per_m >= *from)
        .map_or(ModelTier::Nano, |(_, tier)| *tier)
}

fn cap_by_window(tier: ModelTier, window: Option<u32>) -> ModelTier {
    match window {
        Some(w) if w < NANO_MIN_WINDOW => tier.min(ModelTier::Nano),
        Some(w) if w < FLASH_MIN_WINDOW => tier.min(ModelTier::Flash),
        _ => tier,
    }
}

/// A tier and whether it is a guess: not from the intelligence index and not
/// forced by a family word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rating {
    pub tier: ModelTier,
    pub estimated: bool,
}

/// The tier `info` earns from its own data (no pin, no lane inheritance).
/// `None` for a model that is not a chat model or that nothing rates; see
/// [`rate_or_estimate`] for the guess that fills that gap.
pub fn rate(info: &ModelInfo) -> Option<ModelTier> {
    rate_evidence(info).map(|r| r.tier)
}

fn rate_evidence(info: &ModelInfo) -> Option<Rating> {
    if info.kind != ModelKind::Chat || pled_harness_types::is_fusion_route(&info.route) {
        return None;
    }
    let id_words = words(&info.route.model);
    let rule = FAMILY_RULES
        .iter()
        .find(|(word, _)| id_words.iter().any(|w| w == word))
        .map(|(_, rule)| rule);
    if let Some(Rule::Force(tier)) = rule {
        return Some(Rating {
            tier: *tier,
            estimated: false,
        });
    }
    let intel = info.intelligence.filter(|v| v.is_finite());
    let scored = intel.map(from_intelligence).or_else(|| {
        info.pricing
            .filter(|p| p.output_per_m > 0.0)
            .map(|p| from_price(p.output_per_m))
    })?;
    let tier = match rule {
        Some(Rule::Cap(cap)) => scored.min(*cap),
        Some(Rule::Force(_)) | None => scored,
    };
    Some(Rating {
        tier: cap_by_window(tier, info.context_window),
        estimated: intel.is_none(),
    })
}

/// [`rate`], else a guess ([`ESTIMATE_WORDS`], then standard, capped by the
/// window) flagged as estimated. `None` only for a model that is not a chat model.
pub fn rate_or_estimate(info: &ModelInfo) -> Option<Rating> {
    if pled_harness_types::is_fusion_route(&info.route) {
        return None;
    }
    if let Some(rating) = rate_evidence(info) {
        return Some(rating);
    }
    if info.kind != ModelKind::Chat {
        return None;
    }
    let id_words = words(&info.route.model);
    let guess = ESTIMATE_WORDS
        .iter()
        .find(|(word, _)| id_words.iter().any(|w| w == word))
        .map_or(ModelTier::Standard, |(_, tier)| *tier);
    Some(Rating {
        tier: cap_by_window(guess, info.context_window),
        estimated: true,
    })
}

/// A base model's (tier, intelligence, estimated) for its speed lanes to inherit.
type BaseRating = (Option<ModelTier>, Option<f32>, bool);

/// Fill every row's `tier` (and a lane's missing intelligence) in place.
/// `pinned` answers the user's per-model pin. Lanes read their base model's row
/// from the same provider, else the bundled metrics for the base id.
pub fn assign(models: &mut [ModelInfo], pinned: impl Fn(&ModelRoute) -> Option<ModelTier>) {
    // Base rows first, so a lane finds them whatever the list order.
    let mut bases: HashMap<(String, String), BaseRating> = HashMap::new();
    for model in models.iter_mut() {
        if pled_harness_types::is_fusion_route(&model.route) {
            continue;
        }
        if lane_base(&model.route.model).is_some() {
            continue;
        }
        set_tier(model, pinned(&model.route));
        bases.insert(
            (model.route.provider.clone(), model.route.model.clone()),
            (model.tier, model.intelligence, model.tier_estimated),
        );
    }
    for model in models.iter_mut() {
        if pled_harness_types::is_fusion_route(&model.route) {
            continue;
        }
        let Some(base) = lane_base(&model.route.model) else {
            continue;
        };
        let inherited = bases.get(&(model.route.provider.clone(), base.clone()));
        if model.intelligence.is_none() {
            model.intelligence = inherited
                .and_then(|(_, intel, _)| *intel)
                .or_else(|| crate::reference::metrics::lookup(&base).and_then(|m| m.intelligence));
        }
        match (pinned(&model.route), inherited) {
            (Some(pin), _) => set_tier(model, Some(pin)),
            (None, Some((Some(tier), _, estimated))) => {
                model.tier = Some(*tier);
                model.tier_estimated = *estimated;
            }
            (None, _) => set_tier(model, None),
        }
    }
}

/// `pin` if given, else [`rate_or_estimate`].
fn set_tier(model: &mut ModelInfo, pin: Option<ModelTier>) {
    if let Some(tier) = pin {
        model.tier = Some(tier);
        model.tier_estimated = false;
    } else {
        let rating = rate_or_estimate(model);
        model.tier = rating.map(|r| r.tier);
        model.tier_estimated = rating.is_some_and(|r| r.estimated);
    }
}

/// The model that fills a role at `tier` among `models` (one provider's list):
/// a chat model of that tier, not a speed lane (the lane costs more for the same
/// model), whose window holds `min_window` when it is known, passing `accept`
/// (allow-lists, restricted ids) and, with `zdr_only`, known to be ZDR. Nano picks
/// the cheapest; the other tiers the most intelligent, the cheaper winning a tie.
pub fn pick<'a>(
    models: &'a [ModelInfo],
    tier: ModelTier,
    min_window: Option<u32>,
    zdr_only: bool,
    accept: &dyn Fn(&ModelInfo) -> bool,
) -> Option<&'a ModelInfo> {
    let price = |m: &ModelInfo| m.pricing.map_or(f64::MAX, |p| p.output_per_m);
    let intel = |m: &ModelInfo| m.intelligence.unwrap_or(0.0);
    models
        .iter()
        .filter(|m| m.kind == ModelKind::Chat && m.tier == Some(tier))
        .filter(|m| lane_base(&m.route.model).is_none())
        .filter(|m| min_window.is_none_or(|need| m.context_window.is_none_or(|w| w >= need)))
        .filter(|m| !zdr_only || m.privacy.zdr == Some(true))
        .filter(|m| accept(m))
        .min_by(|a, b| {
            let by_price = price(a).total_cmp(&price(b));
            if tier == ModelTier::Nano {
                by_price
            } else {
                intel(b).total_cmp(&intel(a)).then(by_price)
            }
        })
}

/// [`pick`] for a role that otherwise stays on `near` (the session's model, a row of
/// `models` when the catalog knows it). A role exists to save: when `near` is at
/// least `tier` and holds `min_window`, only a model strictly cheaper than `near` may
/// take the role — a lower tier that costs more is worse on both counts (bench
/// 2026-12-11: subagents of a DeepSeek V4.1 Flash session went to V4 Pro at 4× the
/// price). Unknown tiers or prices leave the choice to [`pick`].
pub fn pick_instead_of<'a>(
    models: &'a [ModelInfo],
    near: &ModelRoute,
    tier: ModelTier,
    min_window: Option<u32>,
    zdr_only: bool,
    accept: &dyn Fn(&ModelInfo) -> bool,
) -> Option<&'a ModelInfo> {
    let dominant = models
        .iter()
        .find(|m| m.route == *near)
        .filter(|n| n.tier.is_some_and(|t| t >= tier))
        .filter(|n| min_window.is_none_or(|need| n.context_window.is_none_or(|w| w >= need)))
        .and_then(blended_per_m);
    pick(models, tier, min_window, zdr_only, &|m| {
        accept(m) && dominant.is_none_or(|limit| blended_per_m(m).is_some_and(|p| p < limit))
    })
}

/// USD per million tokens at the usual 3:1 input:output blend; `None` when unpriced
/// (a catalog's zero price means unknown, not free).
fn blended_per_m(info: &ModelInfo) -> Option<f64> {
    info.pricing
        .filter(|p| p.input_per_m > 0.0 || p.output_per_m > 0.0)
        .map(|p| (3.0 * p.input_per_m + p.output_per_m) / 4.0)
}
