use super::state::{CHECK_INTERVAL_SECS, CheckState};

const NOW: i64 = 1_800_000_000;

#[test]
fn a_fresh_state_is_due() {
    assert!(CheckState::default().due(NOW));
}

#[test]
fn the_gate_holds_for_24_hours_with_an_injected_clock() {
    let mut state = CheckState::default();
    state.record(NOW, Some("1.2.0".into()));
    assert!(!state.due(NOW));
    assert!(!state.due(NOW + CHECK_INTERVAL_SECS - 1));
    assert!(state.due(NOW + CHECK_INTERVAL_SECS));
    assert!(state.due(NOW + 3 * CHECK_INTERVAL_SECS));
}

#[test]
fn a_failed_attempt_survives_restart_without_refreshing_the_last_answer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("update.json");
    std::fs::write(&path, r#"{"checked_at":100,"latest":"1.2.0"}"#).unwrap();
    let mut state = CheckState::load(&path);
    assert!(!state.due(101), "old files use the successful check");
    assert!(state.due(NOW));
    state.attempted_at = Some(NOW);
    state.save(&path).unwrap();

    let saved = CheckState::load(&path);
    assert_eq!(saved.checked_at, Some(100));
    assert_eq!(saved.latest.as_deref(), Some("1.2.0"));
    assert!(!saved.due(NOW + 86_399));
    assert!(saved.due(NOW + 86_400));
    assert!(saved.due(NOW - 1));
}

#[test]
fn a_clock_that_went_back_is_due() {
    let mut state = CheckState::default();
    state.record(NOW, None);
    assert!(state.due(NOW - 10));
}

#[test]
fn state_survives_a_restart_and_damage_is_forgiven() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("update.json");
    assert_eq!(CheckState::load(&path), CheckState::default());
    let mut state = CheckState::default();
    state.record(NOW, Some("1.2.0".into()));
    state.save(&path).expect("save");
    assert_eq!(CheckState::load(&path), state);
    std::fs::write(&path, "{ torn").expect("damage");
    assert_eq!(CheckState::load(&path), CheckState::default());
}
