use pled_harness_types::CallId;

use super::*;

fn last(route: &ModelRoute, overhead: u32) -> LastRequest {
    LastRequest {
        route: route.clone(),
        messages: 3,
        overhead_estimate: overhead,
        estimate: overhead + 100,
        reusable: overhead + 100,
    }
}

#[test]
fn a_route_is_sized_by_its_own_measurements_never_the_last_routes() {
    let (a, b, c) = (
        ModelRoute::new("p", "a"),
        ModelRoute::new("p", "b"),
        ModelRoute::new("p", "c"),
    );
    let mut state = State::default();
    // Nothing known: no overhead, the default density.
    let unknown = state.basis(&a);
    assert_eq!(unknown.overhead, None);
    assert_eq!(unknown.density, DEFAULT_DENSITY);
    // A request went to `a`, measured at 2.0.
    state.last = Some(last(&a, 1_000));
    state.density = Some(2.0);
    state.last_output = 700;
    state.growth = 5_000;
    state.remember_density(&a, 2.0);
    let own = state.basis(&a);
    assert_eq!(
        (own.overhead, own.density, own.growth, own.last_output),
        (Some(1_000), 2.0, 5_000, 700)
    );
    // `b` was never sent to: not a's density, growth or reply; a's prompt only as the
    // stand-in for the overhead until the turn start estimates b's own.
    let other = state.basis(&b);
    assert_eq!(
        (
            other.overhead,
            other.density,
            other.growth,
            other.last_output
        ),
        (Some(1_000), DEFAULT_DENSITY, DEFAULT_GROWTH, 0)
    );
    state.prospect = Some((b.clone(), 3_000));
    state.remember_density(&b, 0.5);
    let other = state.basis(&b);
    assert_eq!((other.overhead, other.density), (Some(3_000), 0.5));
    assert_eq!(state.basis(&c).density, DEFAULT_DENSITY);
    assert_eq!(
        state.basis(&c).overhead,
        Some(1_000),
        "b's prospect is not c's"
    );
}

#[test]
fn remembered_densities_are_bounded_and_replace_by_route() {
    let mut state = State::default();
    for i in 0..MAX_DENSITIES + 3 {
        state.remember_density(&ModelRoute::new("p", format!("m{i}")), 1.0 + i as f64);
    }
    assert_eq!(state.densities.len(), MAX_DENSITIES);
    assert_eq!(state.known_density(&ModelRoute::new("p", "m0")), None);
    let newest = ModelRoute::new("p", format!("m{}", MAX_DENSITIES + 2));
    assert!(state.known_density(&newest).is_some());
    state.remember_density(&newest, 9.0);
    assert_eq!(state.known_density(&newest), Some(9.0));
    assert_eq!(state.densities.len(), MAX_DENSITIES);
}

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
