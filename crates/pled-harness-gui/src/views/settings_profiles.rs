//! The harness profile cards of the `Model` tab: one per model tier, rendered from the
//! effective profile (`Config::model_profile`: built-in ⊕ `[profiles.<tier>]` ⊕ an explicit
//! `context.compaction_threshold`), and the labels the profile editor's selects show.
//!
//! A profile is not matched by model-name globs: the daemon rates every model
//! into a tier (`pled_harness_provider::tier`: intelligence index, price, family
//! words, window, or the user's `tier = "…"` pin on a model) and the profile of
//! that tier applies.

use gpui::SharedString;
use pled_harness_app::settings_catalog::profile_value_label;
use pled_harness_i18n::t;
use pled_harness_types::{
    Config, EditFormat, EditKind, Effort, ModelInfo, ModelProfile, ModelRoute, ModelTier,
    PromptVariant, PruningKind, PruningMode,
};

use super::settings_logic::SelectOptionItem;

/// One key-value row inside a model profile card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSectionRow {
    pub label: SharedString,
    pub value: SharedString,
    pub note: Option<SharedString>,
}

impl ProfileSectionRow {
    pub fn new(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            note: None,
        }
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// Model harness profile card rendered in the `Model` tab's Profiles section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSectionItem {
    pub id: String,
    pub name: SharedString,
    /// The model tier this profile applies to.
    pub tier: ModelTier,
    pub blurb: SharedString,
    /// Which models it applies to ("models in the flash tier").
    pub match_pattern: SharedString,
    /// `[profiles.<tier>]` changes something, or the global threshold overrides the ceiling.
    pub customized: bool,
    pub rows: Vec<ProfileSectionRow>,
}

impl ProfileSectionItem {
    /// The card of `tier` as `config` makes it.
    pub fn from_config(config: &Config, tier: ModelTier) -> Self {
        let profile = config.model_profile(tier);
        let customized = profile != ModelProfile::builtin(tier);
        let blurb = match tier {
            ModelTier::Frontier => t!("settings-profiles-frontier-blurb"),
            ModelTier::Standard => t!("settings-profiles-standard-blurb"),
            ModelTier::Flash => t!("settings-profiles-flash-blurb"),
            ModelTier::Nano => t!("settings-profiles-nano-blurb"),
        };
        let ceiling = ProfileSectionRow::new(
            t!("settings-profiles-label-compact-at"),
            t!(
                "settings-profiles-compact-value",
                percent = (profile.compact_ceiling * 100.0).round() as u32
            ),
        );
        let ceiling = if config.context.compaction_threshold.is_some() {
            ceiling.note(t!("settings-profiles-compact-global-note"))
        } else {
            ceiling
        };
        let rows = vec![
            ProfileSectionRow::new(
                t!("settings-profiles-label-edit-format"),
                edit_value(profile.edit),
            )
            .note(edit_note(profile.edit)),
            ProfileSectionRow::new(
                t!("settings-profiles-label-system-prompt"),
                prompt_label(profile.prompt),
            )
            .note(prompt_note(profile.prompt)),
            ProfileSectionRow::new(
                t!("settings-profiles-label-history-pruning"),
                pruning_value(profile.pruning),
            )
            .note(pruning_note(profile.pruning)),
            ceiling,
            ProfileSectionRow::new(
                t!("settings-profiles-label-default-effort"),
                effort_label(profile.default_effort),
            ),
            ProfileSectionRow::new(
                t!("settings-profiles-label-counter-line"),
                if profile.counter_line {
                    t!("common-on")
                } else {
                    t!("common-off")
                },
            ),
        ];
        let name = tier.as_str();
        Self {
            id: name.to_owned(),
            name: capitalize(name).into(),
            tier,
            blurb: blurb.into(),
            match_pattern: t!("settings-profiles-match-tier", tier = name).into(),
            customized,
            rows,
        }
    }

    /// One card per tier, strongest first.
    pub fn for_config(config: &Config) -> Vec<Self> {
        ModelTier::ALL
            .into_iter()
            .map(|tier| Self::from_config(config, tier))
            .collect()
    }
}

/// The settings rows of `tier`'s profile editor, in display order.
pub fn profile_keys(tier: ModelTier) -> &'static [&'static str] {
    match tier {
        ModelTier::Frontier => &[
            "profiles.frontier.prompt",
            "profiles.frontier.edit",
            "profiles.frontier.whole_file_lines",
            "profiles.frontier.pruning",
            "profiles.frontier.keep_turns",
            "profiles.frontier.compact_ceiling",
            "profiles.frontier.default_effort",
            "profiles.frontier.counter_line",
        ],
        ModelTier::Standard => &[
            "profiles.standard.prompt",
            "profiles.standard.edit",
            "profiles.standard.whole_file_lines",
            "profiles.standard.pruning",
            "profiles.standard.keep_turns",
            "profiles.standard.compact_ceiling",
            "profiles.standard.default_effort",
            "profiles.standard.counter_line",
        ],
        ModelTier::Flash => &[
            "profiles.flash.prompt",
            "profiles.flash.edit",
            "profiles.flash.whole_file_lines",
            "profiles.flash.pruning",
            "profiles.flash.keep_turns",
            "profiles.flash.compact_ceiling",
            "profiles.flash.default_effort",
            "profiles.flash.counter_line",
        ],
        ModelTier::Nano => &[
            "profiles.nano.prompt",
            "profiles.nano.edit",
            "profiles.nano.whole_file_lines",
            "profiles.nano.pruning",
            "profiles.nano.keep_turns",
            "profiles.nano.compact_ceiling",
            "profiles.nano.default_effort",
            "profiles.nano.counter_line",
        ],
    }
}

/// The `[profiles.<tier>]` table: resetting it puts the whole tier back to built-in.
pub fn profile_table_key(tier: ModelTier) -> &'static str {
    match tier {
        ModelTier::Frontier => "profiles.frontier",
        ModelTier::Standard => "profiles.standard",
        ModelTier::Flash => "profiles.flash",
        ModelTier::Nano => "profiles.nano",
    }
}

/// Which editor rows apply to `config`'s profile of `tier`: the line limit only with
/// `whole_file_under`, the kept turns only with `aggressive_rules`.
pub fn row_applies(config: &Config, tier: ModelTier, key: &str) -> bool {
    let profile = config.model_profile(tier);
    if key.ends_with(".whole_file_lines") {
        matches!(profile.edit, EditFormat::WholeFileUnder { .. })
    } else if key.ends_with(".keep_turns") {
        matches!(profile.pruning, PruningMode::AggressiveRules { .. })
    } else {
        true
    }
}

/// Labelled options of the enum rows of every profile, keyed by setting.
pub fn profile_select_options() -> Vec<(&'static str, Vec<SelectOptionItem>)> {
    let prompts: Vec<SelectOptionItem> = PromptVariant::OPTIONS
        .iter()
        .filter_map(|raw| PromptVariant::parse(raw))
        .map(|v| item(v.as_str(), prompt_label(v)))
        .collect();
    let edits: Vec<SelectOptionItem> = EditKind::OPTIONS
        .iter()
        .filter_map(|raw| EditKind::parse(raw))
        .map(|k| item(k.as_str(), edit_kind_label(k)))
        .collect();
    let prunings: Vec<SelectOptionItem> = PruningKind::OPTIONS
        .iter()
        .filter_map(|raw| PruningKind::parse(raw))
        .map(|k| item(k.as_str(), pruning_kind_label(k)))
        .collect();
    let efforts: Vec<SelectOptionItem> = Effort::ALL
        .into_iter()
        .map(|e| item(e.as_str(), effort_label(e)))
        .collect();
    ModelTier::ALL
        .into_iter()
        .flat_map(|tier| {
            let keys = profile_keys(tier);
            [
                (keys[0], prompts.clone()),
                (keys[1], edits.clone()),
                (keys[3], prunings.clone()),
                (keys[6], efforts.clone()),
            ]
        })
        .collect()
}

/// The tier the session's model is rated into, Standard when the catalog does not say.
pub fn route_tier(models: &[ModelInfo], route: &ModelRoute) -> ModelTier {
    models
        .iter()
        .find(|m| m.route == *route)
        .and_then(|m| m.tier)
        .unwrap_or(ModelTier::Standard)
}

fn item(value: &str, label: String) -> SelectOptionItem {
    SelectOptionItem {
        value: SharedString::from(value.to_owned()),
        label: SharedString::from(label),
    }
}

pub fn prompt_label(variant: PromptVariant) -> String {
    profile_value_label("prompt", variant.as_str())
}

fn prompt_note(variant: PromptVariant) -> String {
    match variant {
        PromptVariant::Full => t!("settings-profiles-prompt-full-note"),
        PromptVariant::Standard => t!("settings-profiles-prompt-standard-note"),
        PromptVariant::Compact => t!("settings-profiles-prompt-compact-note"),
        PromptVariant::Minimal => t!("settings-profiles-prompt-minimal-note"),
        PromptVariant::Freehand => t!("settings-profiles-prompt-freehand-note"),
    }
}

pub fn edit_kind_label(kind: EditKind) -> String {
    profile_value_label("edit", kind.as_str())
}

fn edit_value(format: EditFormat) -> String {
    match format {
        EditFormat::WholeFileUnder { lines } => {
            t!(
                "settings-profiles-edit-whole-file-under-value",
                lines = lines
            )
        }
        EditFormat::StrReplace | EditFormat::StrReplaceThenWholeFile | EditFormat::WholeFile => {
            edit_kind_label(EditKind::of(format))
        }
    }
}

fn edit_note(format: EditFormat) -> String {
    match format {
        EditFormat::StrReplace => t!("settings-profiles-edit-str-replace-note"),
        EditFormat::StrReplaceThenWholeFile => {
            t!("settings-profiles-edit-str-replace-then-whole-note")
        }
        EditFormat::WholeFileUnder { .. } => t!("settings-profiles-edit-whole-file-under-note"),
        EditFormat::WholeFile => t!("settings-profiles-edit-whole-file-note"),
    }
}

pub fn pruning_kind_label(kind: PruningKind) -> String {
    profile_value_label("pruning", kind.as_str())
}

fn pruning_value(mode: PruningMode) -> String {
    pruning_kind_label(PruningKind::of(mode))
}

fn pruning_note(mode: PruningMode) -> String {
    match mode {
        PruningMode::ModelMarks => t!("settings-profiles-pruning-model-marks-note"),
        PruningMode::RulesWithHints | PruningMode::Rules => {
            t!("settings-profiles-pruning-note-old-reads")
        }
        PruningMode::AggressiveRules { keep_turns } => t!(
            "settings-profiles-pruning-aggressive-rules-note",
            count = keep_turns
        ),
    }
}

pub fn effort_label(effort: Effort) -> String {
    profile_value_label("default_effort", effort.as_str())
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
