use pled_harness_types::CallId;

use super::*;

#[test]
fn marks_are_capped_and_deduplicated() {
    let economy = AgentEconomy::default();
    let mut state = economy.lock(0);
    assert_eq!(state.mark([CallId::new("a"), CallId::new("a")]), 1);
    state.mark((0..MAX_MARKS).map(|i| CallId::new(format!("x{i}"))));
    assert_eq!(state.marks.len(), MAX_MARKS);
    assert!(
        !state.marks.contains(&CallId::new("a")),
        "the oldest went first"
    );
}

#[test]
fn a_compaction_drops_marks_milestones_and_cuts() {
    let economy = AgentEconomy::default();
    {
        let mut state = economy.lock(0);
        state.mark([CallId::new("a")]);
        state.milestone(4);
        state.phase = Phase::Boundary;
        state.record_cut(5);
        state.record_cut(3);
        assert_eq!(state.first_cut, Some(3), "the earliest cut is kept");
        state.requests = 7;
    }
    let state = economy.lock(1);
    assert!(state.marks.is_empty() && state.milestones.is_empty() && state.first_cut.is_none());
    assert_eq!(state.phase, Phase::MidWork);
    assert_eq!(state.requests, 7, "counters survive");
}

#[test]
fn the_remaining_hint_counts_down() {
    let mut state = State {
        remaining: Some((10, 3)),
        requests: 7,
        ..State::default()
    };
    assert_eq!(state.remaining_hint(), Some(6));
    state.requests = 13;
    assert_eq!(state.remaining_hint(), None);
    state.requests = 40;
    assert_eq!(state.remaining_hint(), None);
}

#[test]
fn milestones_are_capped() {
    let mut state = State::default();
    for seq in 0..20 {
        state.milestone(seq);
        state.milestone(seq);
    }
    assert_eq!(state.milestones.len(), MAX_MILESTONES);
    assert_eq!(state.milestones.back(), Some(&19));
}
