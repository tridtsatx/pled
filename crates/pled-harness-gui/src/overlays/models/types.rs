//! Data contracts, filter/sort enums, benchmark DTOs, and emitted events for [`super::ModelPicker`].

use std::collections::{BTreeMap, HashMap};

use pled_harness_app::cache::ListHealth;
use pled_harness_app::model_catalog::Flags;
use pled_harness_i18n::t;
use pled_harness_types::{
    Effort, FusionChoice, FusionPick, ModelInfo, ModelKind, ModelRoute, ModelTier,
    ProviderAuthInfo, RateWindowInfo,
};

/// Which presentation of the model list the picker shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModelPickerView {
    /// Search and one grouped list of chat models.
    #[default]
    Simple,
    /// Scopes, filters, sorting, benchmarks and the detail pane.
    Advanced,
}

impl ModelPickerView {
    pub const ALL: [ModelPickerView; 2] = [ModelPickerView::Simple, ModelPickerView::Advanced];

    pub fn label(self) -> String {
        match self {
            ModelPickerView::Simple => t!("overlay-models-view-simple"),
            ModelPickerView::Advanced => t!("overlay-models-view-advanced"),
        }
    }

    /// The value stored in `gui_prefs.json`.
    pub fn as_pref(self) -> &'static str {
        match self {
            ModelPickerView::Simple => "simple",
            ModelPickerView::Advanced => "advanced",
        }
    }

    /// Parses a stored value; anything unknown reads as `None` (the default applies).
    pub fn from_pref(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.as_pref() == raw)
    }
}

/// Optional per-index leaderboard ranks (1-based) supplied with [`ModelBenchmarks`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BenchmarkRanks {
    pub coding: Option<u32>,
    pub intelligence: Option<u32>,
    pub agentic: Option<u32>,
}

/// Optional Artificial Analysis (or external) benchmark data keyed by model id.
///
/// The picker never fetches anything itself; the app provides cached metrics and
/// the benchmarks section stays hidden whenever no entry (or no metric) is present.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelBenchmarks {
    pub coding_index: Option<f32>,
    pub intelligence_index: Option<f32>,
    pub agentic_index: Option<f32>,
    pub ranks: Option<BenchmarkRanks>,
    pub output_tps: Option<f32>,
    pub ttft_s: Option<f32>,
    pub blended_price: Option<f64>,
    pub source_date: Option<String>,
}

impl ModelBenchmarks {
    /// Returns `true` when every quantitative benchmark metric is absent.
    pub fn is_empty(&self) -> bool {
        self.coding_index.is_none()
            && self.intelligence_index.is_none()
            && self.agentic_index.is_none()
            && self.output_tps.is_none()
            && self.ttft_s.is_none()
            && self.blended_price.is_none()
    }
}

/// Left-column scope selection in the model picker.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModelScope {
    Recent,
    Favourites,
    #[default]
    All,
    Provider(String),
}

/// Toggleable filter pills in the model picker header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelFilter {
    Frontier,
    Standard,
    Flash,
    Nano,
    Zdr,
    Vision,
    FitsContext,
}

impl ModelFilter {
    /// Display order of filter pills in the header.
    pub const ALL: [ModelFilter; 7] = [
        ModelFilter::Frontier,
        ModelFilter::Standard,
        ModelFilter::Flash,
        ModelFilter::Nano,
        ModelFilter::Zdr,
        ModelFilter::Vision,
        ModelFilter::FitsContext,
    ];

    /// The tier a tier pill selects.
    pub fn tier(self) -> Option<ModelTier> {
        match self {
            ModelFilter::Frontier => Some(ModelTier::Frontier),
            ModelFilter::Standard => Some(ModelTier::Standard),
            ModelFilter::Flash => Some(ModelTier::Flash),
            ModelFilter::Nano => Some(ModelTier::Nano),
            ModelFilter::Zdr | ModelFilter::Vision | ModelFilter::FitsContext => None,
        }
    }

    /// Human-readable pill label; `FitsContext` incorporates `context_tokens` when known.
    pub fn label(self, context_tokens: u32) -> String {
        match self {
            ModelFilter::Frontier => t!("overlay-models-tier-frontier"),
            ModelFilter::Standard => t!("overlay-models-tier-standard"),
            ModelFilter::Flash => t!("overlay-models-tier-flash"),
            ModelFilter::Nano => t!("overlay-models-tier-nano"),
            ModelFilter::Zdr => "ZDR".to_string(),
            ModelFilter::Vision => t!("overlay-models-filter-vision"),
            ModelFilter::FitsContext => {
                if context_tokens == 0 {
                    t!("overlay-models-filter-fits-context")
                } else {
                    let used = crate::format::format_tokens_compact(u64::from(context_tokens));
                    t!("overlay-models-filter-fits-tokens", used = used)
                }
            }
        }
    }
}

/// Ordering applied to the model list when no search query is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModelSort {
    Provider,
    #[default]
    Coding,
    Intelligence,
    Speed,
    Price,
}

impl ModelSort {
    /// Ordered sort segments rendered above the model list.
    pub const ALL: [ModelSort; 5] = [
        ModelSort::Provider,
        ModelSort::Coding,
        ModelSort::Intelligence,
        ModelSort::Speed,
        ModelSort::Price,
    ];

    /// Short segmented-control label.
    pub fn label(self) -> String {
        match self {
            ModelSort::Provider => t!("overlay-models-sort-provider"),
            ModelSort::Coding => t!("overlay-models-sort-coding"),
            ModelSort::Intelligence => t!("overlay-models-sort-intelligence"),
            ModelSort::Speed => t!("overlay-models-sort-speed"),
            ModelSort::Price => t!("overlay-models-sort-price"),
        }
    }
}

/// Concise tier metadata displayed in the detail pane. The tier is the daemon's
/// rating (`ModelInfo::tier`); `None` is a model nothing rates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelProfileSummary {
    pub tier: Option<ModelTier>,
}

impl ModelProfileSummary {
    /// Localized display name for this tier.
    pub fn localized_name(self) -> String {
        match self.tier {
            Some(ModelTier::Frontier) => t!("overlay-models-tier-frontier"),
            Some(ModelTier::Standard) => t!("overlay-models-tier-standard"),
            Some(ModelTier::Flash) => t!("overlay-models-tier-flash"),
            Some(ModelTier::Nano) => t!("overlay-models-tier-nano"),
            None => t!("overlay-models-tier-unrated"),
        }
    }

    /// Localized explanatory summary for this tier.
    pub fn localized_summary(self) -> String {
        match self.tier {
            Some(ModelTier::Frontier) => t!("overlay-models-tier-frontier-summary"),
            Some(ModelTier::Standard) => t!("overlay-models-tier-standard-summary"),
            Some(ModelTier::Flash) => t!("overlay-models-tier-flash-summary"),
            Some(ModelTier::Nano) => t!("overlay-models-tier-nano-summary"),
            None => t!("overlay-models-tier-unrated-summary"),
        }
    }
}

/// Target slot chosen in the detail pane's "Use for" segmented control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModelUseFor {
    #[default]
    Session,
    Subagents,
    Compaction,
    Voice,
    Image,
    Video,
}

impl ModelUseFor {
    /// All target roles in display order.
    pub const ALL: [ModelUseFor; 6] = [
        ModelUseFor::Session,
        ModelUseFor::Subagents,
        ModelUseFor::Compaction,
        ModelUseFor::Voice,
        ModelUseFor::Image,
        ModelUseFor::Video,
    ];

    /// Target roles applicable to `model`.
    pub fn for_model(model: &ModelInfo) -> &'static [ModelUseFor] {
        match model.kind {
            ModelKind::Stt => &[ModelUseFor::Voice],
            ModelKind::Image => &[ModelUseFor::Image],
            ModelKind::Video => &[ModelUseFor::Video],
            _ if model.is_stt_capable() => &[
                ModelUseFor::Session,
                ModelUseFor::Subagents,
                ModelUseFor::Compaction,
                ModelUseFor::Voice,
            ],
            _ => &[
                ModelUseFor::Session,
                ModelUseFor::Subagents,
                ModelUseFor::Compaction,
            ],
        }
    }

    /// Config key written when saving this role via the host's setting-save callback,
    /// or `None` for the live session model.
    pub fn setting_key(self) -> Option<&'static str> {
        match self {
            ModelUseFor::Session => None,
            ModelUseFor::Subagents => Some("agents.default_model"),
            ModelUseFor::Compaction => Some("context.compaction_model"),
            ModelUseFor::Voice => Some("voice.model"),
            ModelUseFor::Image => Some("media.image_model"),
            ModelUseFor::Video => Some("media.video_model"),
        }
    }

    /// Segmented control label.
    pub fn label(self) -> String {
        match self {
            ModelUseFor::Session => t!("overlay-models-use-for-session"),
            ModelUseFor::Subagents => t!("overlay-models-use-for-subagents"),
            ModelUseFor::Compaction => t!("overlay-models-use-for-compaction"),
            ModelUseFor::Voice => t!("overlay-models-use-for-voice"),
            ModelUseFor::Image => t!("overlay-models-use-for-image"),
            ModelUseFor::Video => t!("overlay-models-use-for-video"),
        }
    }

    /// Explanatory caption shown beneath the segmented control.
    pub fn hint(self) -> String {
        match self {
            ModelUseFor::Session => t!("overlay-models-use-for-session-hint"),
            ModelUseFor::Subagents => t!("overlay-models-use-for-subagents-hint"),
            ModelUseFor::Compaction => t!("overlay-models-use-for-compaction-hint"),
            ModelUseFor::Voice => t!("overlay-models-use-for-voice-hint"),
            ModelUseFor::Image => t!("overlay-models-use-for-image-hint"),
            ModelUseFor::Video => t!("overlay-models-use-for-video-hint"),
        }
    }
}

/// Initial state and app-supplied catalog snapshot passed to [`super::ModelPicker`].
#[derive(Clone, Debug, Default)]
pub struct ModelPickerInput {
    pub models: Vec<ModelInfo>,
    pub flags: Flags,
    pub recent_models: Vec<String>,
    pub auth_providers: Vec<ProviderAuthInfo>,
    /// Brand icon key per provider id; ids without one are absent.
    pub provider_icons: HashMap<String, &'static str>,
    pub transport_rate_limits: BTreeMap<String, Vec<RateWindowInfo>>,
    pub benchmarks: HashMap<String, ModelBenchmarks>,
    /// The route marked current: the Fusion entry while the session runs in Fusion
    /// (`ClientState::picker_model`), else the session model.
    pub current_model: Option<ModelRoute>,
    /// The session's Fusion pair, preselected in the Lead and Sidekick selectors.
    pub current_fusion: Option<FusionPick>,
    pub current_effort: Effort,
    pub context_tokens: u32,
    pub initial_query: Option<String>,
    pub initial_scope: Option<ModelScope>,
    /// Advanced view's starting Kind tab; `None` starts on `chat`.
    pub initial_kind: Option<ModelKind>,
    /// Presentation the picker opens in.
    pub view: ModelPickerView,
    /// Only ZDR models are listed: session ZDR is on, or `privacy.zdr_only`.
    pub zdr_only: bool,
    /// `privacy.zdr_only`: a model counts as ZDR by what the catalogs say, not by the
    /// user's own `zdr_capable` flag (the daemon refuses the rest).
    pub strict_zdr: bool,
    /// Whether the catalog request is out, failed (and why) or answered: what
    /// an empty list means.
    pub list_health: ListHealth,
}

/// Events emitted by [`super::ModelPicker`]; the host app translates these into protocol requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelPickerEvent {
    Apply {
        route: ModelRoute,
        effort: Option<Effort>,
        use_for: ModelUseFor,
    },
    /// The Fusion row was confirmed with its Lead and Sidekick selectors.
    ApplyFusion(FusionChoice),
    /// "Turn off Fusion" on the Fusion row; the session stays on the lead.
    TurnOffFusion,
    ToggleFavourite {
        route: ModelRoute,
        favorite: bool,
    },
    Refresh,
    /// Ask for the model list again (after a failed or missing reply).
    Retry,
    /// The "+ Add provider" entry: open Settings → Providers (sign-in lives there).
    OpenProviderSettings,
    EditProfiles,
    /// The Simple / Advanced toggle was used: the host remembers the choice.
    ViewChanged(ModelPickerView),
    Close,
}
