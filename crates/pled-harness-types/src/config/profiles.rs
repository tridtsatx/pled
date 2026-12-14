//! `[profiles.<tier>]`: partial overrides of the built-in harness profile of a model tier,
//! and the effective profile a tier runs with (spec `2026-12-11-context-economy-design.md` §5).
//!
//! The file is flat so every field is one settings row:
//!
//! ```toml
//! [profiles.flash]
//! prompt = "compact"
//! edit = "whole_file_under"
//! whole_file_lines = 200
//! pruning = "rules"
//! keep_turns = 3
//! compact_ceiling = 0.7
//! default_effort = "low"
//! counter_line = false
//! ```

use serde::{Deserialize, Serialize};

use crate::economy::{EditFormat, ModelProfile, PromptVariant, PruningMode};
use crate::model::{Effort, ModelTier};

/// `whole_file_lines` when neither the config nor the built-in profile names one.
pub const DEFAULT_WHOLE_FILE_LINES: u32 = 200;
/// `keep_turns` when neither the config nor the built-in profile names one.
pub const DEFAULT_KEEP_TURNS: u32 = 3;

/// [`EditFormat`] without its parameter: the `edit` key of a profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditKind {
    StrReplace,
    StrReplaceThenWholeFile,
    WholeFileUnder,
    WholeFile,
}

impl EditKind {
    pub const OPTIONS: &'static [&'static str] = &[
        "str_replace",
        "str_replace_then_whole_file",
        "whole_file_under",
        "whole_file",
    ];

    pub fn of(format: EditFormat) -> Self {
        match format {
            EditFormat::StrReplace => Self::StrReplace,
            EditFormat::StrReplaceThenWholeFile => Self::StrReplaceThenWholeFile,
            EditFormat::WholeFileUnder { .. } => Self::WholeFileUnder,
            EditFormat::WholeFile => Self::WholeFile,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::StrReplace => "str_replace",
            Self::StrReplaceThenWholeFile => "str_replace_then_whole_file",
            Self::WholeFileUnder => "whole_file_under",
            Self::WholeFile => "whole_file",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "str_replace" => Some(Self::StrReplace),
            "str_replace_then_whole_file" => Some(Self::StrReplaceThenWholeFile),
            "whole_file_under" => Some(Self::WholeFileUnder),
            "whole_file" => Some(Self::WholeFile),
            _ => None,
        }
    }
}

/// [`PruningMode`] without its parameter: the `pruning` key of a profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PruningKind {
    ModelMarks,
    RulesWithHints,
    Rules,
    AggressiveRules,
}

impl PruningKind {
    pub const OPTIONS: &'static [&'static str] = &[
        "model_marks",
        "rules_with_hints",
        "rules",
        "aggressive_rules",
    ];

    pub fn of(mode: PruningMode) -> Self {
        match mode {
            PruningMode::ModelMarks => Self::ModelMarks,
            PruningMode::RulesWithHints => Self::RulesWithHints,
            PruningMode::Rules => Self::Rules,
            PruningMode::AggressiveRules { .. } => Self::AggressiveRules,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ModelMarks => "model_marks",
            Self::RulesWithHints => "rules_with_hints",
            Self::Rules => "rules",
            Self::AggressiveRules => "aggressive_rules",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "model_marks" => Some(Self::ModelMarks),
            "rules_with_hints" => Some(Self::RulesWithHints),
            "rules" => Some(Self::Rules),
            "aggressive_rules" => Some(Self::AggressiveRules),
            _ => None,
        }
    }
}

/// One `[profiles.<tier>]` table: every field left out keeps the built-in value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<PromptVariant>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditKind>,
    /// The line limit of `edit = "whole_file_under"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whole_file_lines: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pruning: Option<PruningKind>,
    /// The turns `pruning = "aggressive_rules"` keeps verbatim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_turns: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_ceiling: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<Effort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counter_line: Option<bool>,
}

impl ProfileOverride {
    /// Nothing is overridden.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The `whole_file_lines` in effect over `base`.
    pub fn whole_file_lines(&self, base: &ModelProfile) -> u32 {
        self.whole_file_lines.unwrap_or(match base.edit {
            EditFormat::WholeFileUnder { lines } => lines,
            EditFormat::StrReplace
            | EditFormat::StrReplaceThenWholeFile
            | EditFormat::WholeFile => DEFAULT_WHOLE_FILE_LINES,
        })
    }

    /// The `keep_turns` in effect over `base`.
    pub fn keep_turns(&self, base: &ModelProfile) -> u32 {
        self.keep_turns.unwrap_or(match base.pruning {
            PruningMode::AggressiveRules { keep_turns } => keep_turns,
            PruningMode::ModelMarks | PruningMode::RulesWithHints | PruningMode::Rules => {
                DEFAULT_KEEP_TURNS
            }
        })
    }

    /// `base` with every field this table sets replaced. With `prompt = "freehand"` the
    /// fields the table leaves out take the freehand defaults, not the tier's: exact
    /// edits (no edit tool is offered, so no `## Editing` rules), model-marked pruning
    /// (the `context` tool) and the counter line (the model's only gauge).
    pub fn apply(&self, base: ModelProfile) -> ModelProfile {
        let prompt = self.prompt.unwrap_or(base.prompt);
        let base = if prompt.is_freehand() {
            ModelProfile {
                edit: EditFormat::StrReplace,
                pruning: PruningMode::ModelMarks,
                counter_line: true,
                ..base
            }
        } else {
            base
        };
        let edit = match self.edit.unwrap_or(EditKind::of(base.edit)) {
            EditKind::StrReplace => EditFormat::StrReplace,
            EditKind::StrReplaceThenWholeFile => EditFormat::StrReplaceThenWholeFile,
            EditKind::WholeFileUnder => EditFormat::WholeFileUnder {
                lines: self.whole_file_lines(&base),
            },
            EditKind::WholeFile => EditFormat::WholeFile,
        };
        let pruning = match self.pruning.unwrap_or(PruningKind::of(base.pruning)) {
            PruningKind::ModelMarks => PruningMode::ModelMarks,
            PruningKind::RulesWithHints => PruningMode::RulesWithHints,
            PruningKind::Rules => PruningMode::Rules,
            PruningKind::AggressiveRules => PruningMode::AggressiveRules {
                keep_turns: self.keep_turns(&base),
            },
        };
        ModelProfile {
            prompt,
            edit,
            pruning,
            compact_ceiling: self.compact_ceiling.unwrap_or(base.compact_ceiling),
            default_effort: self.default_effort.unwrap_or(base.default_effort),
            counter_line: self.counter_line.unwrap_or(base.counter_line),
        }
    }
}

/// `[profiles]`: one optional table per tier.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfilesConfig {
    pub frontier: ProfileOverride,
    pub standard: ProfileOverride,
    pub flash: ProfileOverride,
    pub nano: ProfileOverride,
}

impl ProfilesConfig {
    pub fn tier(&self, tier: ModelTier) -> &ProfileOverride {
        match tier {
            ModelTier::Frontier => &self.frontier,
            ModelTier::Standard => &self.standard,
            ModelTier::Flash => &self.flash,
            ModelTier::Nano => &self.nano,
        }
    }

    pub fn tier_mut(&mut self, tier: ModelTier) -> &mut ProfileOverride {
        match tier {
            ModelTier::Frontier => &mut self.frontier,
            ModelTier::Standard => &mut self.standard,
            ModelTier::Flash => &mut self.flash,
            ModelTier::Nano => &mut self.nano,
        }
    }
}

impl super::Config {
    /// The profile `tier` runs with: the built-in one, then `[profiles.<tier>]`, then an
    /// explicitly set `context.compaction_threshold`, which overrides every tier's ceiling
    /// (configs written before profiles keep their behaviour).
    pub fn model_profile(&self, tier: ModelTier) -> ModelProfile {
        let mut profile = self.profiles.tier(tier).apply(ModelProfile::builtin(tier));
        if let Some(threshold) = self.context.compaction_threshold {
            profile.compact_ceiling = threshold;
        }
        profile
    }
}

#[cfg(test)]
#[path = "profiles_tests.rs"]
mod profiles_tests;
