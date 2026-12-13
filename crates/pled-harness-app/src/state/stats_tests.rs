use chrono::NaiveTime;

use super::*;

#[test]
fn session_cost_preserves_popover_precision_and_distinguishes_no_usage() {
    assert_eq!(session_cost_label(None, 0, 4), None);
    assert_eq!(session_cost_label(None, 3, 4).as_deref(), Some("unpriced"));
    assert_eq!(
        session_cost_label(Some(0.0123), 3, 4).as_deref(),
        Some("? + $0.0123")
    );
    assert_eq!(
        session_cost_label(Some(0.0123), 0, 4).as_deref(),
        Some("$0.0123")
    );
}

#[test]
fn test_pacman_verbs_list() {
    // Each key has English text; no English copy of the words lives in Rust.
    let en = pled_harness_i18n::Localizer::builtin();
    assert_eq!(PACMAN_VERB_KEYS.len(), 12);
    for key in PACMAN_VERB_KEYS {
        assert!(en.get(key, &[]).is_some(), "{key} missing from en");
    }
}

#[test]
fn completed_turn_keeps_its_verb_and_time() {
    let stats = CellStats::Completed {
        verb: Verb(0),
        duration_ms: 3200,
        done: NaiveTime::from_hms_opt(14, 5, 0).unwrap(),
        tps: None,
    };
    assert_eq!(stats.render(), "Munched for 3.2s · done 2:05 PM");
    let morning = CellStats::Completed {
        verb: Verb(4),
        duration_ms: 65_000,
        done: NaiveTime::from_hms_opt(9, 30, 0).unwrap(),
        tps: Some(85.2),
    };
    assert_eq!(
        morning.render(),
        "Gobbled for 1m05s · done 9:30 AM · 85 tok/s"
    );
}

#[test]
fn random_verb_is_chosen_only_once() {
    let stats = CellStats::completed(1500, None);
    let line = stats.render();
    assert!(
        PACMAN_VERB_KEYS
            .iter()
            .any(|key| line.starts_with(&pled_harness_i18n::tr(key)))
    );
    assert_eq!(stats.render(), line);
}
