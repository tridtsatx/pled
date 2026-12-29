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

/// Automatic reasoning effort mode, active only on models that support cache-safe
/// mid-conversation effort updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoEffortMode {
    #[default]
    Off,
    /// A fast/cheap decision model chooses effort before each user turn.
    Decider,
    /// The active model itself adjusts effort via the `set_effort` tool.
    SelfTool,
}

impl AutoEffortMode {
    pub fn is_off(self) -> bool {
        matches!(self, Self::Off)
    }

    pub fn is_enabled(self) -> bool {
        !self.is_off()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Decider => "decider",
            Self::SelfTool => "self_tool",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "manual" => Some(Self::Off),
            "decider" | "auto" => Some(Self::Decider),
            "self_tool" | "self" | "tool" => Some(Self::SelfTool),
            _ => None,
        }
    }
}

impl fmt::Display for AutoEffortMode {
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
/// and snapshot dates are dropped; dashed version digits are joined by a dot.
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
    /// Accepts audio input (dedicated STT or multimodal chat audio input).
    #[serde(default)]
    pub supports_audio: bool,
    /// Supports real-time WebSocket streaming speech-to-text.
    #[serde(default)]
    pub supports_realtime_stt: bool,
    /// Effort levels the model supports, weakest first; `None` means every
    /// [`Effort`] is selectable (spec §6). Only meaningful when
    /// `supports_reasoning` is set. `efforts` is the name a pre-merge branch
    /// build cached the list under.
    #[serde(default, alias = "efforts", skip_serializing_if = "Option::is_none")]
    pub supported_efforts: Option<Vec<Effort>>,
    /// Whether this route supports mid-conversation effort updates without busting the prompt cache.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub supports_effort_updates: bool,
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

    /// Whether this model can transcribe speech (dedicated STT or audio-capable chat model).
    pub fn is_stt_capable(&self) -> bool {
        self.kind == ModelKind::Stt || (self.kind == ModelKind::Chat && self.supports_audio)
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;
