use super::*;

#[test]
fn the_hint_wins_then_stats_then_defaults() {
    assert_eq!(horizon(Some(3), Some(50), 0, true), (3, Source::Hint));
    // Main: the rest of this turn plus the next one.
    assert_eq!(horizon(None, Some(8), 2, true), (14, Source::Stats));
    // A subagent ends with its task.
    assert_eq!(horizon(None, Some(8), 2, false), (6, Source::Stats));
    assert_eq!(horizon(None, Some(8), 30, false), (1, Source::Stats));
    assert_eq!(
        horizon(None, None, 0, false),
        (DEFAULT_SUBAGENT_REQUESTS, Source::Default)
    );
    assert_eq!(horizon(Some(0), Some(8), 2, true), (14, Source::Stats));
    assert_eq!(horizon(Some(0), None, 0, true), (20, Source::Default));
}

#[test]
fn lambda_is_small_at_boundaries() {
    assert!(lambda(Phase::Boundary) < lambda(Phase::MidWork));
    assert_eq!(lambda(Phase::Requested), 0.0);
}

#[test]
fn turn_boundaries_cool_later_requests() {
    assert!((later_warm(1.0, 0.5, 10) - 0.95).abs() < 1e-12);
    assert!((later_warm(0.8, 0.0, 10) - 0.8).abs() < 1e-12);
}

#[test]
fn wait_odds_come_from_past_runs() {
    let past = [60, 120, 600, 900];
    // Running 100 s: of the runs longer than that (120, 600, 900), two outlive +300 s.
    let one = Live {
        elapsed: 100,
        past: &past,
        fallback: 300,
    };
    assert!((p_wait_longer(&[one], 300) - 2.0 / 3.0).abs() < 1e-9);
    // The first of two reports ends the wait: both must outlive the TTL.
    let a = Live {
        elapsed: 100,
        past: &past,
        fallback: 300,
    };
    let b = Live {
        elapsed: 0,
        past: &[],
        fallback: 120,
    };
    assert_eq!(p_wait_longer(&[a, b], 300), 0.0);
    let c = Live {
        elapsed: 0,
        past: &[],
        fallback: 600,
    };
    assert_eq!(p_wait_longer(&[c], 300), 1.0);
}

#[test]
fn tool_loop_horizon_scales_up_only_for_high_tool_step_loops() {
    // Too few tool steps or low ratio stays at base.
    assert_eq!(tool_loop_horizon(11, 3, 0), 11);
    assert_eq!(tool_loop_horizon(11, 4, 2), 11);
    // High tool-to-prose ratios scale upward up to 32.
    assert_eq!(tool_loop_horizon(11, 6, 2), 16);
    assert_eq!(tool_loop_horizon(11, 8, 2), 20);
    assert_eq!(tool_loop_horizon(11, 6, 0), 24);
    assert_eq!(tool_loop_horizon(11, 8, 0), 28);
    assert_eq!(tool_loop_horizon(11, 12, 0), TOOL_LOOP_MAX_HORIZON);
    // Never lowers a larger base horizon.
    assert_eq!(tool_loop_horizon(40, 6, 0), 40);
}

#[test]
fn context_pressure_applies_only_above_160k_on_large_windows() {
    assert_eq!(context_pressure(250_000, 200_000), 0.0);
    assert_eq!(context_pressure(160_000, 1_000_000), 0.0);
    assert!((context_pressure(280_000, 1_000_000) - 0.5).abs() < 1e-12);
    assert_eq!(context_pressure(400_000, 1_000_000), 1.0);
    assert_eq!(context_pressure(700_000, 1_000_000), 1.0);
}
