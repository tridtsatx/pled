//! Model routes, effort levels, pricing and catalog entries.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::pricing::Pricing;

/// Reasoning effort. Shown as the tail of the model in the footer (`Gemini 3.8 Flash | max`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
    #[serde(rename = "xhigh")]
    XHigh,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 5] = [
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];

    /// Position on the low..max scale (0..=4).
    pub fn rank(self) -> u8 {
        match self {
            Effort::Low => 0,
            Effort::Medium => 1,
            Effort::High => 2,
            Effort::XHigh => 3,
            Effort::Max => 4,
        }
    }

    /// The level of `supported` closest to `self`, preferring the next lower one.
    /// `None` when `supported` is empty (the model has no reasoning control).
    pub fn clamp_to(self, supported: &[Effort]) -> Option<Effort> {
        if supported.is_empty() {
            return None;
        }
        if supported.contains(&self) {
            return Some(self);
        }
        let lower = supported
            .iter()
            .copied()
            .filter(|e| e.rank() < self.rank())
            .max_by_key(|e| e.rank());
        lower.or_else(|| {
            supported
                .iter()
                .copied()
                .filter(|e| e.rank() > self.rank())
                .min_by_key(|e| e.rank())
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
            Effort::Max => "max",
        }
    }

    pub fn parse(s: &str) -> Option<Effort> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Effort::Low),
            "medium" | "med" => Some(Effort::Medium),
            "high" => Some(Effort::High),
            "xhigh" | "x-high" | "extra-high" => Some(Effort::XHigh),
            "max" => Some(Effort::Max),
            _ => None,
        }
    }

    /// Multiplier for stream idle timeouts: silent reasoning takes longer at high efforts.
    pub fn idle_timeout_factor(self) -> u64 {
        match self {
            Effort::Low | Effort::Medium => 1,
            Effort::High => 2,
            Effort::XHigh => 3,
            Effort::Max => 4,
        }
    }
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `provider/model`. The provider is a key in `[providers.<key>]` of the config.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelRoute {
    pub provider: String,
    pub model: String,
}

impl ModelRoute {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
        }
    }

    /// Parse `provider/model`. The split is at the FIRST `/` only when the prefix is a
    /// known provider; otherwise the whole string is the model on `default_provider`.
    pub fn parse<'a>(
        s: &str,
        known_providers: impl IntoIterator<Item = &'a str>,
        default_provider: Option<&str>,
    ) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        if let Some((prefix, rest)) = s.split_once('/')
            && !rest.is_empty()
            && known_providers.into_iter().any(|p| p == prefix)
        {
            return Some(Self::new(prefix, rest));
        }
        default_provider.map(|p| Self::new(p, s))
    }

    /// Lossy parse used by config/CLI before the registry is known: always splits at
    /// the first `/`.
    pub fn parse_lossy(s: &str) -> Option<Self> {
        let (provider, model) = s.trim().split_once('/')?;
        if provider.is_empty() || model.is_empty() {
            return None;
        }
        Some(Self::new(provider, model))
    }

    /// Human label for the footer: `gemini-3.8-flash` → `Gemini 3.8 Flash`.
    pub fn display_name(&self) -> String {
        prettify_model_name(&self.model)
    }
}

impl fmt::Display for ModelRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.provider, self.model)
    }
}

/// Per-model user flags persisted in `prefs.toml` under `[model_flags."provider/model"]`.
///
/// `zdr_capable` is session trust for an otherwise unknown route, not a
/// provider guarantee. `favorite` sorts the model picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFlags {
    #[serde(default)]
    pub zdr_capable: bool,
    #[serde(default)]
    pub favorite: bool,
}

impl ModelFlags {
    /// A known policy is decisive. Only session ZDR accepts the user's word
    /// for an unknown route; global `privacy.zdr_only` never does.
    pub fn allows_zdr(self, policy: Option<bool>, strict: bool) -> bool {
        policy.unwrap_or(self.zdr_capable && !strict)
    }
}

/// `gemini-3.8-flash` → `Gemini 3.8 Flash`, `gpt-oss-120b` → `Gpt Oss 120b`,
/// `qwen3.5:397b` → `Qwen3.5 397b`, `anthropic/claude-opus-5-5` → `Claude Opus 5.5`,
/// `claude-sonnet-4-5-20250929` → `Claude Sonnet 4.5`. Vendor prefixes (`z-ai/`)
/// and snapshot dates are dropped; dashed version digits are joined by a dot, as
/// the TUI's `model_tag` joins them.
pub fn prettify_model_name(model: &str) -> String {
    let base = model.rsplit('/').next().unwrap_or(model);
    let mut parts: Vec<&str> = base
        .split(['-', '_', ':'])
        .filter(|part| !part.is_empty())
        .collect();
    strip_snapshot_date(&mut parts);
    let mut words: Vec<String> = Vec::with_capacity(parts.len());
    let mut after_version = false;
    for part in parts {
        let is_version = is_version_part(part);
        match words.last_mut() {
            Some(last) if is_version && after_version => {
                last.push('.');
                last.push_str(part);
            }
            Some(_) | None => words.push(capitalize(part)),
        }
        after_version = is_version;
    }
    words.join(" ")
}

/// The identity of a model across providers, for comparing catalog entries that
/// name the same model differently: `anthropic/claude-opus-5.5`,
/// `claude-opus-5-5` and `claude-opus-5-5-20260101:batch` are all
/// `claude-opus-5-5`. Drops the vendor prefix, a `:tag` (`:batch`, `:free`,
/// `:397b`) and a snapshot date; lower-cases; spells `.` and `_` as `-`.
pub fn canonical_model_id(model: &str) -> String {
    let base = model.rsplit('/').next().unwrap_or(model);
    let base = base.split(':').next().unwrap_or(base).to_ascii_lowercase();
    let mut parts: Vec<&str> = base
        .split(['-', '_', '.'])
        .filter(|part| !part.is_empty())
        .collect();
    strip_snapshot_date(&mut parts);
    parts.join("-")
}

/// A version component: one or two digits (`5` in `opus-5-5`; not `120b`, not `0905`).
fn is_version_part(part: &str) -> bool {
    (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
}

/// Remove a trailing snapshot date, dashed (`-2024-08-06`) or packed (`-20250929`).
fn strip_snapshot_date(parts: &mut Vec<&str>) {
    let digits = |p: &str, len: std::ops::RangeInclusive<usize>| {
        len.contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())
    };
    let n = parts.len();
    if n > 3
        && digits(parts[n - 3], 4..=4)
        && digits(parts[n - 2], 2..=2)
        && digits(parts[n - 1], 2..=2)
    {
        parts.truncate(n - 3);
    } else if n > 1 && parts.last().is_some_and(|p| digits(p, 6..=usize::MAX)) {
        parts.pop();
    }
}

fn capitalize(part: &str) -> String {
    let mut chars = part.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {
            first.to_ascii_uppercase().to_string() + chars.as_str()
        }
        Some(first) => first.to_string() + chars.as_str(),
        None => String::new(),
    }
}

/// Whose price [`ModelInfo::pricing`] is. A subscription plan (Qwen Token Plan,
/// Z.AI Coding Plan, Kimi Code, ...) bills a flat fee, and the reference catalog
/// lists its models at cost 0; that zero is "included in the plan", never
/// "free". For those providers the pay-per-token API price of the same model is
/// carried as a reference and marked so, so a client never presents it as what
/// the user pays. A model with no price at all has `pricing: None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceKind {
    /// What the provider charges per token.
    #[default]
    Api,
    /// The API price of the same model elsewhere, shown for orientation;
    /// the provider's plan covers the usage.
    PlanReference,
}

impl PriceKind {
    pub fn is_api(&self) -> bool {
        matches!(self, PriceKind::Api)
    }
}

/// What a catalog entry is for. The model picker filters on it.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ModelKind {
    #[default]
    Chat,
    Image,
    /// Text to speech.
    Tts,
    /// Speech to text.
    Stt,
    Embedding,
    Rerank,
    Video,
    Other,
}

impl ModelKind {
    /// Every kind, in the order the model picker's kind tabs list them.
    pub const ALL: [ModelKind; 8] = [
        ModelKind::Chat,
        ModelKind::Image,
        ModelKind::Tts,
        ModelKind::Stt,
        ModelKind::Embedding,
        ModelKind::Rerank,
        ModelKind::Video,
        ModelKind::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ModelKind::Chat => "chat",
            ModelKind::Image => "image",
            ModelKind::Tts => "tts",
            ModelKind::Stt => "stt",
            ModelKind::Embedding => "embedding",
            ModelKind::Rerank => "rerank",
            ModelKind::Video => "video",
            ModelKind::Other => "other",
        }
    }

    /// The kind a catalog names, in [`ModelKind::as_str`]'s spelling.
    pub fn parse(name: &str) -> Option<ModelKind> {
        ModelKind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == name)
    }
}

/// How capable a model is, as the daemon rates it (intelligence index, price,
/// window, family rules; see `pled-harness-provider`'s `tier`). Ordered weakest first.
/// Roles pick models by tier (`[roles]`), and every client renders this value
/// rather than guessing from the model's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelTier {
    Nano,
    Flash,
    Standard,
    Frontier,
}

impl ModelTier {
    /// Strongest first: the order of the picker's filter pills.
    pub const ALL: [ModelTier; 4] = [
        ModelTier::Frontier,
        ModelTier::Standard,
        ModelTier::Flash,
        ModelTier::Nano,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ModelTier::Nano => "nano",
            ModelTier::Flash => "flash",
            ModelTier::Standard => "standard",
            ModelTier::Frontier => "frontier",
        }
    }

    pub fn parse(name: &str) -> Option<ModelTier> {
        let name = name.trim();
        ModelTier::ALL
            .into_iter()
            .find(|tier| tier.as_str().eq_ignore_ascii_case(name))
    }

    /// The tier one step stronger / weaker, `None` at the end of the scale.
    pub fn up(self) -> Option<ModelTier> {
        match self {
            ModelTier::Nano => Some(ModelTier::Flash),
            ModelTier::Flash => Some(ModelTier::Standard),
            ModelTier::Standard => Some(ModelTier::Frontier),
            ModelTier::Frontier => None,
        }
    }
}

/// What is known about how a provider handles the data of requests to a model.
/// `None` / `false` / empty are "not stated": nothing is guessed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelPrivacy {
    /// Zero data retention: `Some(true)` it is, `Some(false)` the provider
    /// retains or logs requests, `None` unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zdr: Option<bool>,
    /// The provider trains on requests to this model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trains_on_data: bool,
    /// Served from a limited set of regions only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limited_regions: bool,
    /// Monthly usage the plans include, `plan id -> amount` (opencode Go:
    /// `go` 100, `go-plus` 200, `go-teams` 105).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub plan_usage: std::collections::BTreeMap<String, u32>,
}

impl ModelPrivacy {
    pub fn is_unknown(&self) -> bool {
        *self == ModelPrivacy::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub route: ModelRoute,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub supports_reasoning: bool,
    /// Accepts [`crate::message::ContentBlock::Image`] input (spec §1).
    /// Unknown models default to `false`.
    #[serde(default, alias = "vision")]
    pub supports_vision: bool,
    /// Effort levels the model supports, weakest first; `None` means every
    /// [`Effort`] is selectable (spec §6). Only meaningful when
    /// `supports_reasoning` is set. `efforts` is the name a pre-merge branch
    /// build cached the list under.
    #[serde(default, alias = "efforts", skip_serializing_if = "Option::is_none")]
    pub supported_efforts: Option<Vec<Effort>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<Pricing>,
    /// Whose price `pricing` is; see [`PriceKind`].
    #[serde(default, skip_serializing_if = "PriceKind::is_api")]
    pub price_kind: PriceKind,
    /// Output-token limit when the catalog states one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u32>,
    #[serde(default)]
    pub kind: ModelKind,
    /// The reference catalog's intelligence score (higher is smarter), when it
    /// rates the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intelligence: Option<f32>,
    /// Typical output speed in tokens per second, from the reference catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_sec: Option<f32>,
    /// Output speed Pled Harness measured on this machine (running mean of past
    /// requests, see [`crate::throughput`]); wins over the catalog's figure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_tps: Option<f32>,
    /// The daemon's rating of the model; `None` when nothing allows one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<ModelTier>,
    /// `tier` is a guess (no intelligence index for the model: placed by price,
    /// name or window), not a rating.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tier_estimated: bool,
    /// Data-handling facts: ZDR, training, regions, plan quota.
    #[serde(default, skip_serializing_if = "ModelPrivacy::is_unknown")]
    pub privacy: ModelPrivacy,
    /// A daily discount window the provider runs on this model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promo: Option<crate::promo::Promo>,
}

impl ModelInfo {
    /// `effort` moved onto a level this model supports: `None` when the model has
    /// no reasoning control (no reasoning, or an empty level list), `effort`
    /// itself when every level is selectable, otherwise the nearest listed level
    /// (see [`Effort::clamp_to`]).
    pub fn clamp_effort(&self, effort: Effort) -> Option<Effort> {
        if !self.supports_reasoning {
            return None;
        }
        match &self.supported_efforts {
            None => Some(effort),
            Some(levels) => effort.clamp_to(levels),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_parse_respects_known_providers() {
        let known = ["bubna", "ollama"];
        let r = ModelRoute::parse("bubna/gemini-3.8-flash", known, Some("ollama")).unwrap();
        assert_eq!(r.provider, "bubna");
        assert_eq!(r.model, "gemini-3.8-flash");
        let r = ModelRoute::parse("z-ai/glm-4.6", known, Some("ollama")).unwrap();
        assert_eq!(r.provider, "ollama");
        assert_eq!(r.model, "z-ai/glm-4.6");
        assert!(ModelRoute::parse("glm", known, None).is_none());
    }

    #[test]
    fn pretty_names() {
        assert_eq!(prettify_model_name("gemini-3.8-flash"), "Gemini 3.8 Flash");
        assert_eq!(prettify_model_name("z-ai/glm-4.6"), "Glm 4.6");
        assert_eq!(prettify_model_name("qwen3.5:397b"), "Qwen3.5 397b");
        assert_eq!(prettify_model_name("claude-opus-5-5"), "Claude Opus 5.5");
        assert_eq!(
            prettify_model_name("anthropic/claude-opus-5-5"),
            "Claude Opus 5.5"
        );
        assert_eq!(
            prettify_model_name("claude-sonnet-4-5-20250929"),
            "Claude Sonnet 4.5"
        );
        assert_eq!(prettify_model_name("gpt-4o-2024-08-06"), "Gpt 4o");
        assert_eq!(
            prettify_model_name("claude-3-7-sonnet"),
            "Claude 3.7 Sonnet"
        );
        assert_eq!(prettify_model_name("kimi-k2-0905"), "Kimi K2 0905");
        assert_eq!(prettify_model_name("gpt-oss-120b"), "Gpt Oss 120b");
    }

    #[test]
    fn canonical_ids_match_across_providers() {
        let id = "claude-opus-5-5";
        assert_eq!(canonical_model_id("claude-opus-5-5"), id);
        assert_eq!(canonical_model_id("anthropic/claude-opus-5-5"), id);
        assert_eq!(canonical_model_id("anthropic/claude-opus-5.5"), id);
        assert_eq!(canonical_model_id("Claude-Opus-5.5:batch"), id);
        assert_eq!(canonical_model_id("claude-opus-5-5-20260101"), id);
        assert_eq!(canonical_model_id("gpt-4o-2024-08-06"), "gpt-4o");
        assert_ne!(canonical_model_id("claude-opus-5"), id);
    }

    #[test]
    fn effort_clamp_prefers_lower() {
        use Effort::*;
        let kimi = [Low, High, Max];
        assert_eq!(Medium.clamp_to(&kimi), Some(Low));
        assert_eq!(XHigh.clamp_to(&kimi), Some(High));
        assert_eq!(High.clamp_to(&kimi), Some(High));
        let basic = [Low, Medium, High];
        assert_eq!(Max.clamp_to(&basic), Some(High));
        assert_eq!(Low.clamp_to(&[Medium, High]), Some(Medium));
        assert_eq!(Medium.clamp_to(&[]), None);
    }

    #[test]
    fn old_model_info_loads_with_defaults() {
        let json = r#"{"route":{"provider":"a","model":"b"},"display_name":"B"}"#;
        let info: ModelInfo = serde_json::from_str(json).unwrap();
        assert_eq!(info.supported_efforts, None);
        assert_eq!(info.kind, ModelKind::Chat);
        assert_eq!(info.max_output, None);
    }

    /// A catalog cached by a pre-merge branch build wrote `vision` and
    /// `efforts`; both still land on the merged fields.
    #[test]
    fn pre_merge_cached_model_info_loads() {
        let info: ModelInfo = serde_json::from_value(serde_json::json!({
            "route": {"provider": "kimi", "model": "k2"},
            "display_name": "K2",
            "supports_reasoning": true,
            "vision": true,
            "efforts": ["low", "high", "max"],
            "max_output": 32000,
            "kind": "chat",
        }))
        .unwrap();
        assert!(info.supports_vision);
        assert_eq!(
            info.supported_efforts,
            Some(vec![Effort::Low, Effort::High, Effort::Max])
        );
        assert_eq!(info.max_output, Some(32_000));
        assert_eq!(info.clamp_effort(Effort::Medium), Some(Effort::Low));

        // It re-serializes under the merged names only.
        let json = serde_json::to_value(&info).unwrap();
        assert!(json.get("efforts").is_none(), "{json}");
        assert!(json.get("supported_efforts").is_some(), "{json}");
    }

    #[test]
    fn clamp_effort_follows_reasoning_and_the_level_list() {
        use Effort::*;
        let mut info = ModelInfo {
            supports_reasoning: true,
            ..ModelInfo::default()
        };
        // Every level selectable.
        for effort in Effort::ALL {
            assert_eq!(info.clamp_effort(effort), Some(effort));
        }
        // A list: clamped into it, preferring the next lower level.
        info.supported_efforts = Some(vec![Low, High, Max]);
        assert_eq!(info.clamp_effort(Medium), Some(Low));
        assert_eq!(info.clamp_effort(XHigh), Some(High));
        assert_eq!(info.clamp_effort(Max), Some(Max));
        // An empty list is no reasoning control.
        info.supported_efforts = Some(Vec::new());
        assert_eq!(info.clamp_effort(High), None);
        // No reasoning: nothing to clamp to, whatever the list says.
        info.supports_reasoning = false;
        info.supported_efforts = None;
        assert_eq!(info.clamp_effort(High), None);
        info.supported_efforts = Some(vec![Low]);
        assert_eq!(info.clamp_effort(High), None);
    }

    #[test]
    fn price_kind_rides_the_wire_only_when_it_is_a_plan_reference() {
        let mut info = ModelInfo::default();
        let json = serde_json::to_value(&info).unwrap();
        assert!(json.get("price_kind").is_none(), "{json}");
        info.price_kind = PriceKind::PlanReference;
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["price_kind"], "plan_reference");
        let back: ModelInfo = serde_json::from_value(json).unwrap();
        assert_eq!(back.price_kind, PriceKind::PlanReference);
        // An older daemon sends none: an API price.
        let old: ModelInfo =
            serde_json::from_str(r#"{"route":{"provider":"p","model":"m"},"display_name":"M"}"#)
                .unwrap();
        assert_eq!(old.price_kind, PriceKind::Api);
    }

    #[test]
    fn model_info_defaults_for_new_fields() {
        // Catalog entries written before vision/efforts existed must still load.
        let info: ModelInfo = serde_json::from_value(serde_json::json!({
            "route": {"provider": "bubna", "model": "gemini-3.8-flash"},
            "display_name": "Gemini 3.8 Flash",
        }))
        .unwrap();
        assert!(!info.supports_vision);
        assert_eq!(info.supported_efforts, None);

        let info: ModelInfo = serde_json::from_value(serde_json::json!({
            "route": {"provider": "bubna", "model": "m"},
            "display_name": "M",
            "supports_vision": true,
            "supported_efforts": ["low", "xhigh"],
        }))
        .unwrap();
        assert!(info.supports_vision);
        assert_eq!(
            info.supported_efforts,
            Some(vec![Effort::Low, Effort::XHigh])
        );
    }
}
