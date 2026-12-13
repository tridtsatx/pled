//! Pure data contracts for [`super::ContextView`].

use gpui::{Hsla, SharedString, rgb};
use pled_harness_i18n::t;
use pled_harness_types::{ContextConfig, UsageTotals};

use crate::theme::{Theme, ThemeMode, mix};

/// Identifier for one context chunk in [`ContextSnapshot`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContextChunkId(pub SharedString);

impl ContextChunkId {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self(id.into())
    }
}

impl From<&str> for ContextChunkId {
    fn from(value: &str) -> Self {
        Self(SharedString::from(value.to_owned()))
    }
}

/// Semantic bucket for a composition bar segment or context chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ContextSegmentKind {
    System,
    Tools,
    Files,
    Summary,
    History,
    User,
    Assistant,
    ToolOutputs,
    Agent,
}

impl ContextSegmentKind {
    pub const ALL: [Self; 9] = [
        Self::System,
        Self::Tools,
        Self::Files,
        Self::Summary,
        Self::History,
        Self::User,
        Self::Assistant,
        Self::ToolOutputs,
        Self::Agent,
    ];

    pub fn label(self) -> String {
        match self {
            Self::System => t!("settings-context-kind-system"),
            Self::Tools => t!("settings-context-kind-tools"),
            Self::Files => t!("settings-context-kind-files"),
            Self::Summary => t!("settings-context-kind-summary"),
            Self::History => t!("settings-context-kind-history"),
            Self::User => t!("settings-context-kind-user"),
            Self::Assistant => t!("settings-context-kind-assistant"),
            Self::ToolOutputs => t!("settings-context-kind-tool-outputs"),
            Self::Agent => t!("settings-context-kind-agent"),
        }
    }

    /// Theme-aware segment color aligned with `views.css` composition tokens.
    pub fn color(self, theme: &Theme) -> Hsla {
        match self {
            Self::System => match theme.mode {
                ThemeMode::Dark => rgb(0x3d3d3d).into(),
                ThemeMode::Light => rgb(0xc6c6c6).into(),
            },
            Self::Tools => mix(theme.bg, theme.fg_dim, 0.45),
            Self::Files => mix(theme.bg, theme.violet, 0.70),
            Self::Summary => mix(theme.bg, theme.violet, 0.55),
            Self::History => mix(theme.bg, theme.cyan, 0.65),
            Self::User => mix(theme.bg, theme.accent, 0.85),
            Self::Assistant => mix(theme.bg, theme.fg, 0.62),
            Self::ToolOutputs => mix(theme.bg, theme.green, 0.65),
            Self::Agent => mix(theme.bg, theme.yellow, 0.70),
        }
    }
}

/// One segment in the stacked context composition bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextSegment {
    pub id: SharedString,
    pub kind: ContextSegmentKind,
    pub label: SharedString,
    pub tokens: u64,
    pub cached_tokens: u64,
    pub marked_prune_tokens: u64,
}

impl ContextSegment {
    pub fn new(
        id: impl Into<SharedString>,
        kind: ContextSegmentKind,
        label: impl Into<SharedString>,
        tokens: u64,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            tokens,
            cached_tokens: 0,
            marked_prune_tokens: 0,
        }
    }

    pub fn cached_tokens(mut self, cached: u64) -> Self {
        self.cached_tokens = cached.min(self.tokens);
        self
    }

    pub fn marked_prune_tokens(mut self, marked: u64) -> Self {
        self.marked_prune_tokens = marked.min(self.tokens);
        self
    }
}

/// Prompt-cache breakpoint marker along the composition timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextBreakpoint {
    pub id: SharedString,
    pub label: SharedString,
    pub note: Option<SharedString>,
    pub at_tokens: u64,
}

/// Model pruning mark attached to a chunk, with optional user override (`kept_by_user`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PruneMark {
    pub reason: SharedString,
    pub kept_by_user: bool,
}

/// One addressable chunk in the context table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextChunk {
    pub id: ContextChunkId,
    pub order: usize,
    pub kind: ContextSegmentKind,
    pub label: SharedString,
    pub note: Option<SharedString>,
    pub tokens: u64,
    pub cached: bool,
    pub prune_mark: Option<PruneMark>,
}

impl ContextChunk {
    /// Returns `true` when the model marked this chunk stale and the user has not kept it.
    pub fn is_pending_prune(&self) -> bool {
        self.prune_mark
            .as_ref()
            .is_some_and(|mark| !mark.kept_by_user)
    }

    /// Returns `true` when the chunk has a pruning mark regardless of keep state.
    pub fn has_prune_mark(&self) -> bool {
        self.prune_mark.is_some()
    }
}

/// Sort mode for the chunk list in [`super::ContextView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChunkSortOrder {
    #[default]
    Conversation,
    SizeDesc,
    MarkedFirst,
}

impl ChunkSortOrder {
    pub const ALL: [Self; 3] = [Self::Conversation, Self::SizeDesc, Self::MarkedFirst];

    pub fn label(self) -> String {
        match self {
            Self::Conversation => t!("settings-context-sort-conversation"),
            Self::SizeDesc => t!("settings-context-sort-largest"),
            Self::MarkedFirst => t!("settings-context-sort-marked"),
        }
    }
}

/// Complete context inspection snapshot supplied to [`super::ContextView`].
#[derive(Clone, Debug, PartialEq)]
pub struct ContextSnapshot {
    pub agent_label: SharedString,
    pub model_label: SharedString,
    pub usage: UsageTotals,
    pub window_tokens: Option<u32>,
    pub context_config: ContextConfig,
    /// The model's profile ceiling: the gauge's compaction mark.
    pub compact_ceiling: f32,
    pub segments: Vec<ContextSegment>,
    pub breakpoints: Vec<ContextBreakpoint>,
    pub chunks: Vec<ContextChunk>,
    pub pruned_earlier_note: Option<SharedString>,
    pub cache_rewrite_estimate_tokens: Option<u64>,
}

impl Default for ContextSnapshot {
    fn default() -> Self {
        Self {
            agent_label: t!("settings-context-default-agent").into(),
            model_label: t!("settings-context-default-model").into(),
            usage: UsageTotals::default(),
            window_tokens: None,
            context_config: ContextConfig::default(),
            compact_ceiling: pled_harness_types::ModelProfile::builtin(
                pled_harness_types::ModelTier::Standard,
            )
            .compact_ceiling,
            segments: Vec::new(),
            breakpoints: Vec::new(),
            chunks: Vec::new(),
            pruned_earlier_note: None,
            cache_rewrite_estimate_tokens: None,
        }
    }
}

impl ContextSnapshot {
    /// Constructs a snapshot when only `UsageTotals`, window size, and `ContextConfig` are known.
    pub fn from_usage(
        agent_label: impl Into<SharedString>,
        model_label: impl Into<SharedString>,
        usage: UsageTotals,
        window_tokens: Option<u32>,
        context_config: ContextConfig,
        compact_ceiling: f32,
    ) -> Self {
        Self {
            agent_label: agent_label.into(),
            model_label: model_label.into(),
            usage,
            window_tokens,
            context_config,
            compact_ceiling,
            segments: Vec::new(),
            breakpoints: Vec::new(),
            chunks: Vec::new(),
            pruned_earlier_note: None,
            cache_rewrite_estimate_tokens: None,
        }
    }
}

/// Events emitted by [`super::ContextView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextViewEvent {
    Close,
    CompactNow,
    PruneNow { chunk_ids: Vec<ContextChunkId> },
    SetChunkKeep { id: ContextChunkId, keep: bool },
    KeepAll,
    AllowAllPruning,
}
