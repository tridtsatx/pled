//! Filling a provider's catalog row from the reference catalog.
//!
//! What the provider stated wins, and so does what the user pinned in
//! `providers.toml`; the reference only fills what is still unknown. Two
//! things are never borrowed from it: a price for a third-party host (a
//! gateway charges what it charges — the reference's price is a fact about the
//! host that published it; a subscription plan shows the API price of the same
//! model as a marked reference, see [`super::plan`]), and an effort ladder for an id that pins its own
//! effort (`o3-mini-high`).

use pled_harness_types::{ModelInfo, ModelKind, PriceKind, ProviderConfig, prettify_model_name};

use super::index::{RefModel, ReferenceIndex};
use super::plan::{Plan, plan_price};

/// Whose reference price a provider's models may show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PriceSource {
    /// A gateway or an unknown host: nothing is borrowed.
    #[default]
    None,
    /// The reference host that is the provider itself (its index).
    FirstParty(u16),
    /// A subscription plan: the API price of the same model, marked as a
    /// reference ([`super::plan`]).
    Plan(&'static Plan),
}

impl PriceSource {
    /// How `provider` (with its configured `base_url`) is priced in `index`.
    pub fn of(provider: &str, base_url: Option<&str>, index: &ReferenceIndex) -> Self {
        if let Some(plan) = super::plan::plan_of(provider, base_url) {
            return Self::Plan(plan);
        }
        first_party_host(provider)
            .and_then(|host| index.host(host))
            .map_or(Self::None, Self::FirstParty)
    }
}

/// The fields `providers.toml` pins for one model, which the reference must
/// not touch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pins {
    pub name: bool,
    pub reasoning: bool,
    pub efforts: bool,
    pub vision: bool,
    pub kind: bool,
    pub audio: bool,
}

impl Pins {
    pub fn of(cfg: Option<&ProviderConfig>, model: &str) -> Self {
        let Some(cfg) = cfg else {
            return Self::default();
        };
        let entry = cfg.models.iter().find(|m| m.id == model);
        Self {
            name: entry.is_some_and(|m| m.display_name.is_some()),
            reasoning: cfg.reasoning.is_some() || entry.is_some_and(|m| m.reasoning.is_some()),
            efforts: entry.is_some_and(|m| m.efforts.is_some()),
            vision: entry.is_some_and(|m| m.vision.is_some()),
            kind: entry.is_some_and(|m| m.kind.is_some()),
            audio: entry.is_some_and(|m| m.audio.is_some()),
        }
    }
}

/// Fill `info` from its reference entry, if the index has one. `source` says
/// whose published price may be shown for `info`'s provider.
pub fn enrich(info: &mut ModelInfo, index: &ReferenceIndex, source: PriceSource, pins: Pins) {
    let Some(found) = index.resolve(&info.route.model) else {
        return;
    };
    let reference: &RefModel = found.entry;
    if !pins.name
        && info.display_name == prettify_model_name(&info.route.model)
        && let Some(name) = &reference.name
    {
        info.display_name = name.to_string();
    }
    if info.max_output.is_none() {
        info.max_output = reference.max_output;
    }
    if !pins.vision && reference.vision {
        info.supports_vision = true;
    }
    if !pins.audio && reference.audio {
        info.supports_audio = true;
    }
    if !pins.kind
        && let Some(kind) = reference.kind
        && matches!(info.kind, ModelKind::Chat | ModelKind::Other)
    {
        info.kind = kind;
    }
    if info.kind == ModelKind::Chat {
        if !pins.reasoning && reference.reasoning {
            info.supports_reasoning = true;
        }
        if !pins.efforts
            && info.supports_reasoning
            && info.supported_efforts.is_none()
            && !found.effort_variant
        {
            info.supported_efforts = reference.efforts.as_ref().map(|levels| levels.to_vec());
        }
    }
    crate::model_meta::finish(info);
    if info.intelligence.is_none() {
        info.intelligence = reference.intelligence.or_else(|| {
            index
                .resolve_where(&info.route.model, |r| r.intelligence.is_some())
                .and_then(|r| r.entry.intelligence)
        });
    }
    if info.tokens_per_sec.is_none() {
        info.tokens_per_sec = reference.tokens_per_sec.or_else(|| {
            index
                .resolve_where(&info.route.model, |r| r.tokens_per_sec.is_some())
                .and_then(|r| r.entry.tokens_per_sec)
        });
    }
    if info.pricing.is_none() {
        match source {
            // The index folds billing tags (e.g. `:free`) into the base row.
            // Only a provider's own exact listing can price such a variant.
            PriceSource::FirstParty(host) if found.exact => {
                let tag = info.route.model.split_once(':').map(|(_, tag)| tag);
                if !tag.is_some_and(super::identity::is_neutral_tag) {
                    info.pricing = reference.price_at(host);
                }
            }
            PriceSource::Plan(plan) => {
                info.pricing = plan_price(index, plan, &info.route.model);
                if info.pricing.is_some() {
                    info.price_kind = PriceKind::PlanReference;
                }
            }
            PriceSource::FirstParty(_) | PriceSource::None => {}
        }
    }
}

/// The context window a model runs with — the one precedence the picker's
/// list, compaction and the context gauge all read (through
/// `ProviderRegistry::context_window` and `enrich_models`):
///
/// 1. `stated`: a per-model `providers.toml` pin, else the provider's own
///    `/models` (or built-in catalog) value for this model;
/// 2. the reference catalog's per-model value;
/// 3. `provider_wide`: the provider's `context_window`, a fallback for models
///    nobody knows.
///
/// `None` leaves it to `[context].default_context_window`. A zero is unknown.
pub fn context_window(
    stated: Option<u32>,
    index: Option<&ReferenceIndex>,
    provider_wide: Option<u32>,
    model: &str,
) -> Option<u32> {
    let known = |w: &u32| *w > 0;
    stated
        .filter(known)
        .or_else(|| index?.resolve(model)?.entry.context_window.filter(known))
        .or(provider_wide.filter(known))
}

/// Pled Harness's built-in provider ids that are a reference host under another
/// name. The ChatGPT login (`openai`), Kimi Code and the Z.AI coding plan are
/// subscriptions: no per-token price is theirs to show.
const FIRST_PARTY: &[(&str, &str)] = &[
    ("anthropic", "anthropic"),
    ("openai-api", "openai"),
    ("moonshot", "moonshotai"),
    ("zai", "zai"),
    ("gemini", "google"),
    ("openrouter", "openrouter"),
    ("opencode-zen", "opencode"),
    ("opencode-go", "opencode-go"),
    // Pay-per-token builtins, named as models.dev names them. The plans and
    // `synthetic` (a subscription) have no per-token price of their own.
    ("deepseek", "deepseek"),
    ("xai", "xai"),
    ("groq", "groq"),
    ("cerebras", "cerebras"),
    ("mistral", "mistral"),
    ("togetherai", "togetherai"),
    ("fireworks-ai", "fireworks-ai"),
    ("deepinfra", "deepinfra"),
    ("nebius", "nebius"),
    ("chutes", "chutes"),
    ("nvidia", "nvidia"),
    ("huggingface", "huggingface"),
    ("siliconflow", "siliconflow"),
    ("siliconflow-cn", "siliconflow-cn"),
    ("ollama-cloud", "ollama-cloud"),
    ("minimax", "minimax"),
    ("minimax-cn", "minimax-cn"),
    ("alibaba", "alibaba"),
    ("alibaba-cn", "alibaba-cn"),
    ("zhipuai", "zhipuai"),
];

/// The reference host that is the provider `id` itself: a built-in through
/// [`FIRST_PARTY`], a provider of the user's own by its id (a `deepseek` or
/// `xai` entry is that vendor's API). A built-in without a host has none.
pub fn first_party_host(id: &str) -> Option<&str> {
    match FIRST_PARTY.iter().find(|(ours, _)| *ours == id) {
        Some((_, host)) => Some(host),
        None => crate::builtin::find_builtin(id).is_none().then_some(id),
    }
}

#[cfg(test)]
#[path = "enrich_tests.rs"]
mod enrich_tests;
