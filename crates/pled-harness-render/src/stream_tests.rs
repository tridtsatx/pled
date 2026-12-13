use super::*;

#[test]
fn pacer_budget_is_bounded_by_backlog_and_ceiling() {
    let start = Instant::now();
    let mut pacer = RevealPacer::new(start);
    // One 50 ms step on a huge backlog: the ceiling (960 cps) wins over the controller.
    let got = pacer.budget(start + Duration::from_millis(50), 100_000);
    assert!((47..=48).contains(&got), "got {got}");
    // A tiny backlog is never overshot.
    let mut pacer = RevealPacer::new(start);
    assert_eq!(pacer.budget(start + Duration::from_millis(50), 3), 3);
}

#[test]
fn pacer_banks_nothing_across_an_idle_gap() {
    let start = Instant::now();
    let mut pacer = RevealPacer::new(start);
    assert_eq!(pacer.budget(start + Duration::from_secs(5), 0), 0);
    // The 5 s gap is gone: the next burst starts from one clamped step.
    let got = pacer.budget(
        start + Duration::from_secs(5) + Duration::from_millis(33),
        10_000,
    );
    assert!(got <= 32, "got {got}");
}
