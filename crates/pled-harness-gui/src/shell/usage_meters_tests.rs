use pled_harness_types::ModelRoute;

use super::*;

#[test]
fn measured_tps_of_finds_the_route_and_skips_bad_values() {
    let route = ModelRoute::new("openai", "gpt-x");
    let mut models = vec![ModelInfo {
        route: route.clone(),
        measured_tps: Some(72.0),
        ..ModelInfo::default()
    }];
    assert_eq!(measured_tps_of(&models, &route), Some(72.0));
    assert_eq!(
        measured_tps_of(&models, &ModelRoute::new("openai", "other")),
        None
    );
    models[0].measured_tps = Some(f32::NAN);
    assert_eq!(measured_tps_of(&models, &route), None);
}

fn usage(window: Option<u32>, tokens: u32, turns: u32) -> UsageTotals {
    UsageTotals {
        context_window: window,
        context_tokens: tokens,
        turns,
        ..UsageTotals::default()
    }
}

#[test]
fn daemon_window_wins_over_catalog_and_default() {
    let got = with_window_fallback(&usage(Some(128_000), 0, 0), Some(1_000_000), 64_000, true);
    assert_eq!(got.context_window, Some(128_000));
}

#[test]
fn missing_window_falls_back_to_catalog_then_default() {
    let seen = usage(None, 0, 3);
    let got = with_window_fallback(&seen, Some(1_000_000), 128_000, false);
    assert_eq!(got.context_window, Some(1_000_000));
    let got = with_window_fallback(&seen, None, 128_000, false);
    assert_eq!(got.context_window, Some(128_000));
    let got = with_window_fallback(&seen, Some(0), 128_000, false);
    assert_eq!(got.context_window, Some(128_000));
    let got = with_window_fallback(&seen, None, 0, false);
    assert_eq!(got.context_window, None);
}

#[test]
fn untouched_idle_session_keeps_no_meter() {
    let got = with_window_fallback(&usage(None, 0, 0), Some(200_000), 128_000, false);
    assert_eq!(got.context_window, None);
    // A running turn is enough to show the meter.
    let got = with_window_fallback(&usage(None, 0, 0), Some(200_000), 128_000, true);
    assert_eq!(got.context_window, Some(200_000));
}
