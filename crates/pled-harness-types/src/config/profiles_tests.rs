use serde_json::json;

use super::*;
use crate::Config;

fn config(value: serde_json::Value) -> Config {
    serde_json::from_value(value).expect("config")
}

#[test]
fn an_empty_config_runs_every_tier_on_its_builtin_profile() {
    let cfg = Config::default();
    assert_eq!(cfg.context.compaction_threshold, None);
    assert_eq!(cfg.provider.effort, None);
    for tier in ModelTier::ALL {
        assert_eq!(cfg.model_profile(tier), ModelProfile::builtin(tier));
        assert!(cfg.profiles.tier(tier).is_empty());
    }
}

#[test]
fn a_partial_table_overrides_only_what_it_names() {
    let cfg = config(json!({
        "profiles": { "flash": { "prompt": "minimal", "compact_ceiling": 0.5 } }
    }));
    let flash = cfg.model_profile(ModelTier::Flash);
    let builtin = ModelProfile::builtin(ModelTier::Flash);
    assert_eq!(flash.prompt, PromptVariant::Minimal);
    assert_eq!(flash.compact_ceiling, 0.5);
    assert_eq!(flash.edit, builtin.edit);
    assert_eq!(flash.pruning, builtin.pruning);
    assert_eq!(flash.default_effort, builtin.default_effort);
    assert_eq!(flash.counter_line, builtin.counter_line);
    assert_eq!(
        cfg.model_profile(ModelTier::Nano),
        ModelProfile::builtin(ModelTier::Nano)
    );
}

#[test]
fn parameters_follow_the_kind_and_fall_back_to_the_builtin_or_the_default() {
    // Flash's built-in is whole_file_under 200: lines alone change the limit.
    let cfg = config(json!({ "profiles": { "flash": { "whole_file_lines": 80 } } }));
    assert_eq!(
        cfg.model_profile(ModelTier::Flash).edit,
        EditFormat::WholeFileUnder { lines: 80 }
    );
    // Frontier has no line limit of its own: the kind takes the default.
    let cfg = config(json!({ "profiles": { "frontier": { "edit": "whole_file_under" } } }));
    assert_eq!(
        cfg.model_profile(ModelTier::Frontier).edit,
        EditFormat::WholeFileUnder {
            lines: DEFAULT_WHOLE_FILE_LINES
        }
    );
    // A limit without the kind that reads it changes nothing.
    let cfg = config(json!({ "profiles": { "standard": { "whole_file_lines": 10 } } }));
    assert_eq!(
        cfg.model_profile(ModelTier::Standard).edit,
        EditFormat::StrReplaceThenWholeFile
    );
    let cfg = config(json!({ "profiles": { "nano": { "keep_turns": 1 } } }));
    assert_eq!(
        cfg.model_profile(ModelTier::Nano).pruning,
        PruningMode::AggressiveRules { keep_turns: 1 }
    );
    let cfg = config(json!({ "profiles": { "flash": { "pruning": "aggressive_rules" } } }));
    assert_eq!(
        cfg.model_profile(ModelTier::Flash).pruning,
        PruningMode::AggressiveRules {
            keep_turns: DEFAULT_KEEP_TURNS
        }
    );
}

#[test]
fn an_explicit_global_threshold_overrides_every_ceiling() {
    let cfg = config(json!({
        "context": { "compaction_threshold": 0.9 },
        "profiles": { "nano": { "compact_ceiling": 0.3 } }
    }));
    for tier in ModelTier::ALL {
        assert_eq!(cfg.model_profile(tier).compact_ceiling, 0.9, "{tier:?}");
    }
}

#[test]
fn every_spelling_round_trips() {
    for raw in EditKind::OPTIONS {
        assert_eq!(EditKind::parse(raw).map(EditKind::as_str), Some(*raw));
    }
    for raw in PruningKind::OPTIONS {
        assert_eq!(PruningKind::parse(raw).map(PruningKind::as_str), Some(*raw));
    }
    for raw in PromptVariant::OPTIONS {
        assert_eq!(
            PromptVariant::parse(raw).map(PromptVariant::as_str),
            Some(*raw)
        );
    }
    let table = ProfileOverride {
        edit: Some(EditKind::StrReplaceThenWholeFile),
        pruning: Some(PruningKind::RulesWithHints),
        prompt: Some(PromptVariant::Compact),
        ..ProfileOverride::default()
    };
    let value = serde_json::to_value(&table).unwrap();
    assert_eq!(
        value,
        json!({ "edit": "str_replace_then_whole_file", "pruning": "rules_with_hints", "prompt": "compact" })
    );
    assert_eq!(
        serde_json::from_value::<ProfileOverride>(value).unwrap(),
        table
    );
}

#[test]
fn freehand_defaults_on_frontier_and_round_trips_through_the_config() {
    // Only Frontier defaults to freehand; the other built-in tiers do not.
    assert!(
        ModelProfile::builtin(ModelTier::Frontier)
            .prompt
            .is_freehand()
    );
    for tier in [ModelTier::Standard, ModelTier::Flash, ModelTier::Nano] {
        assert!(
            !ModelProfile::builtin(tier).prompt.is_freehand(),
            "{tier:?}"
        );
    }
    let cfg = config(json!({ "profiles": { "standard": { "prompt": "freehand" } } }));
    assert_eq!(
        cfg.model_profile(ModelTier::Standard).prompt,
        PromptVariant::Freehand
    );
    // Only the tier that named it changes.
    for tier in [ModelTier::Frontier, ModelTier::Flash, ModelTier::Nano] {
        assert_eq!(cfg.model_profile(tier), ModelProfile::builtin(tier));
    }
    let written = serde_json::to_value(&cfg.profiles).unwrap();
    assert_eq!(written["standard"], json!({ "prompt": "freehand" }));
    let back: ProfilesConfig = serde_json::from_value(written).unwrap();
    assert_eq!(back, cfg.profiles);
}

#[test]
fn freehand_fills_what_the_table_leaves_out_with_its_own_defaults() {
    // A flash tier has no hints, no counter and rewrites whole files: freehand takes
    // exact edits, model marks and the counter line instead, and keeps the rest.
    let cfg = config(json!({ "profiles": { "flash": { "prompt": "freehand" } } }));
    let flash = cfg.model_profile(ModelTier::Flash);
    let builtin = ModelProfile::builtin(ModelTier::Flash);
    assert_eq!(flash.edit, EditFormat::StrReplace);
    assert_eq!(flash.pruning, PruningMode::ModelMarks);
    assert!(flash.counter_line);
    assert_eq!(flash.compact_ceiling, builtin.compact_ceiling);
    assert_eq!(flash.default_effort, builtin.default_effort);
    // What the table does name still wins.
    let cfg = config(json!({
        "profiles": { "flash": { "prompt": "freehand", "counter_line": false, "default_effort": "high" } }
    }));
    let flash = cfg.model_profile(ModelTier::Flash);
    assert!(!flash.counter_line);
    assert_eq!(flash.default_effort, Effort::High);
}
