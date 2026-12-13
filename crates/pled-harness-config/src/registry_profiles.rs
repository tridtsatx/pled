//! `[profiles.<tier>]` rows of the settings registry: every field of a tier's harness
//! profile (spec `2026-12-11-context-economy-design.md` §5). A row reads the value in
//! effect for the tier — the config's override, else the built-in one — and a reset
//! drops the override, so the tier falls back to its built-in value.

use pled_harness_types::model::{Effort, ModelTier};
use pled_harness_types::{
    Config, EditKind, ModelProfile, ProfileOverride, PromptVariant, PruningKind,
};

use super::{ApplyMode, Clients, EFFORT_OPTIONS, SettingEntry, SettingKind};

/// The fields of one tier, in row order; the last segment of each dotted key.
pub(super) const FIELDS: [&str; 8] = [
    "prompt",
    "edit",
    "whole_file_lines",
    "pruning",
    "keep_turns",
    "compact_ceiling",
    "default_effort",
    "counter_line",
];

/// The rows of one tier. The defaults repeat [`ModelProfile::builtin`];
/// `registry_profiles_tests` holds them to it.
macro_rules! tier_rows {
    ($tier:literal, $Tier:literal, $prompt:literal, $edit:literal, $lines:literal,
     $pruning:literal, $keep:literal, $ceiling:literal, $effort:literal, $counter:literal) => {
        [
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".prompt"),
                label: concat!($Tier, ": System Prompt"),
                description: concat!(
                    "System prompt of ", $tier, "-tier models",
                    "\nfull; standard: no long examples; compact: a short list of rules; minimal: core rules only."
                ),
                section: concat!("profiles.", $tier),
                default_value: $prompt,
                kind: SettingKind::Enum { options: PromptVariant::OPTIONS },
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".edit"),
                label: concat!($Tier, ": Edit Format"),
                description: concat!(
                    "How ", $tier, "-tier models change files",
                    "\nstr_replace: exact blocks; str_replace_then_whole_file: rewrite the file after a failed match; whole_file_under: rewrite files shorter than the line limit; whole_file: no partial edits."
                ),
                section: concat!("profiles.", $tier),
                default_value: $edit,
                kind: SettingKind::Enum { options: EditKind::OPTIONS },
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".whole_file_lines"),
                label: concat!($Tier, ": Whole-File Line Limit"),
                description: "Files shorter than this are rewritten whole (whole_file_under)",
                section: concat!("profiles.", $tier),
                default_value: $lines,
                kind: SettingKind::Integer { min: 10, max: 5_000 },
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".pruning"),
                label: concat!($Tier, ": History Pruning"),
                description: concat!(
                    "Who prunes the history of ", $tier, "-tier models",
                    "\nmodel_marks: the model marks stale context; rules_with_hints: harness rules with the model's hints; rules: harness rules; aggressive_rules: keeps only the last turns."
                ),
                section: concat!("profiles.", $tier),
                default_value: $pruning,
                kind: SettingKind::Enum { options: PruningKind::OPTIONS },
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".keep_turns"),
                label: concat!($Tier, ": Turns Kept"),
                description: "Turns kept verbatim by aggressive_rules pruning",
                section: concat!("profiles.", $tier),
                default_value: $keep,
                kind: SettingKind::Integer { min: 1, max: 50 },
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".compact_ceiling"),
                label: concat!($Tier, ": Compact At"),
                description: concat!(
                    "Window fraction at which ", $tier, "-tier models compact at the latest",
                    "\ncontext.compaction_threshold, when set, overrides this for every tier."
                ),
                section: concat!("profiles.", $tier),
                default_value: $ceiling,
                kind: SettingKind::Float { min: 0.1, max: 0.95 },
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".default_effort"),
                label: concat!($Tier, ": Default Effort"),
                description: concat!(
                    "Effort of ", $tier, "-tier models when nobody chose one",
                    "\nUsed when neither provider.effort nor a spawn sets one."
                ),
                section: concat!("profiles.", $tier),
                default_value: $effort,
                kind: SettingKind::Enum { options: EFFORT_OPTIONS },
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
            SettingEntry {
                dotted_key: concat!("profiles.", $tier, ".counter_line"),
                label: concat!($Tier, ": Context Counter Line"),
                description: "Append the one-line context counter to tool results",
                section: concat!("profiles.", $tier),
                default_value: $counter,
                kind: SettingKind::Bool,
                apply: ApplyMode::NextTurn,
                clients: Clients::Both,
            },
        ]
    };
}

const FRONTIER: [SettingEntry; 8] = tier_rows!(
    "frontier",
    "Frontier",
    "full",
    "str_replace",
    "200",
    "model_marks",
    "3",
    "0.85",
    "high",
    "true"
);
const STANDARD: [SettingEntry; 8] = tier_rows!(
    "standard",
    "Standard",
    "standard",
    "str_replace_then_whole_file",
    "200",
    "rules_with_hints",
    "3",
    "0.80",
    "medium",
    "true"
);
const FLASH: [SettingEntry; 8] = tier_rows!(
    "flash",
    "Flash",
    "compact",
    "whole_file_under",
    "200",
    "rules",
    "3",
    "0.70",
    "low",
    "false"
);
const NANO: [SettingEntry; 8] = tier_rows!(
    "nano",
    "Nano",
    "minimal",
    "whole_file",
    "200",
    "aggressive_rules",
    "3",
    "0.60",
    "low",
    "false"
);

/// Every profile row, strongest tier first.
pub(super) const ENTRIES: [SettingEntry; 32] = {
    let mut out = [FRONTIER[0]; 32];
    let tiers = [FRONTIER, STANDARD, FLASH, NANO];
    let mut t = 0;
    while t < 4 {
        let mut f = 0;
        while f < 8 {
            out[t * 8 + f] = tiers[t][f];
            f += 1;
        }
        t += 1;
    }
    out
};

/// `profiles.<tier>.<field>` → its tier and field; `None` for any other key.
fn split(dotted_key: &str) -> Option<(ModelTier, &str)> {
    let (tier, field) = dotted_key.strip_prefix("profiles.")?.split_once('.')?;
    let tier = ModelTier::parse(tier)?;
    FIELDS.contains(&field).then_some((tier, field))
}

/// The value in effect of a profile row, `None` for any other key.
pub(super) fn read(config: &Config, dotted_key: &str) -> Option<String> {
    let (tier, field) = split(dotted_key)?;
    let table = config.profiles.tier(tier);
    let base = ModelProfile::builtin(tier);
    let profile = table.apply(base);
    Some(match field {
        "prompt" => profile.prompt.as_str().to_string(),
        "edit" => EditKind::of(profile.edit).as_str().to_string(),
        "whole_file_lines" => table.whole_file_lines(&base).to_string(),
        "pruning" => PruningKind::of(profile.pruning).as_str().to_string(),
        "keep_turns" => table.keep_turns(&base).to_string(),
        "compact_ceiling" => super::decimal(profile.compact_ceiling),
        "default_effort" => profile.default_effort.as_str().to_string(),
        "counter_line" => profile.counter_line.to_string(),
        _ => return None,
    })
}

/// Apply `value` when `dotted_key` is a profile row (or `profiles.<tier>`, which only a
/// reset names); `false` for any other key. A value of the wrong type is ignored.
pub(super) fn apply(config: &mut Config, dotted_key: &str, value: &toml::Value) -> bool {
    let Some((tier, field)) = split(dotted_key) else {
        return false;
    };
    let table = config.profiles.tier_mut(tier);
    match (field, value) {
        ("prompt", toml::Value::String(s)) => set(&mut table.prompt, PromptVariant::parse(s)),
        ("edit", toml::Value::String(s)) => set(&mut table.edit, EditKind::parse(s)),
        ("pruning", toml::Value::String(s)) => set(&mut table.pruning, PruningKind::parse(s)),
        ("default_effort", toml::Value::String(s)) => {
            set(&mut table.default_effort, Effort::parse(s));
        }
        ("whole_file_lines", toml::Value::Integer(n)) => {
            set(&mut table.whole_file_lines, u32::try_from(*n).ok());
        }
        ("keep_turns", toml::Value::Integer(n)) => {
            set(&mut table.keep_turns, u32::try_from(*n).ok());
        }
        ("compact_ceiling", toml::Value::Float(f)) => table.compact_ceiling = Some(*f as f32),
        ("counter_line", toml::Value::Boolean(b)) => table.counter_line = Some(*b),
        _ => {}
    }
    true
}

fn set<T>(slot: &mut Option<T>, parsed: Option<T>) {
    if parsed.is_some() {
        *slot = parsed;
    }
}

/// Drop the override of a profile row, or of a whole tier for `profiles.<tier>`; `false`
/// for any other key. The file side is `remove_config_value` of the same key.
pub(super) fn reset(config: &mut Config, dotted_key: &str) -> bool {
    if let Some(tier) = dotted_key
        .strip_prefix("profiles.")
        .and_then(ModelTier::parse)
    {
        *config.profiles.tier_mut(tier) = ProfileOverride::default();
        return true;
    }
    let Some((tier, field)) = split(dotted_key) else {
        return false;
    };
    let table = config.profiles.tier_mut(tier);
    match field {
        "prompt" => table.prompt = None,
        "edit" => table.edit = None,
        "whole_file_lines" => table.whole_file_lines = None,
        "pruning" => table.pruning = None,
        "keep_turns" => table.keep_turns = None,
        "compact_ceiling" => table.compact_ceiling = None,
        "default_effort" => table.default_effort = None,
        "counter_line" => table.counter_line = None,
        _ => return false,
    }
    true
}

#[cfg(test)]
#[path = "registry_profiles_tests.rs"]
mod registry_profiles_tests;
