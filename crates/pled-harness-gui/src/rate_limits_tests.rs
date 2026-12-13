use chrono::FixedOffset;
use pled_harness_types::{AuthState, ProviderAuthInfo, RateWindowInfo};

use super::{
    format_compact_window, format_rate_utilization_pct, format_rate_window_id,
    format_rate_window_summary_with_tz, format_rate_window_value_with_tz, is_transport_provider,
    rate_utilization_fraction, tightest_window,
};

#[test]
fn rate_window_id_maps_known_windows_and_unknown_labels() {
    assert_eq!(format_rate_window_id("five_hour"), "5h");
    assert_eq!(format_rate_window_id("5h"), "5h");
    assert_eq!(format_rate_window_id("seven_day"), "7d");
    assert_eq!(format_rate_window_id("7d"), "7d");
    assert_eq!(format_rate_window_id("seven_day_opus"), "7d opus");
    assert_eq!(format_rate_window_id("custom_window"), "custom window");
}

#[test]
fn rate_window_summary_formats_percent_and_reset_time_deterministically() {
    let utc = FixedOffset::east_opt(0).expect("utc offset");
    // 2025-10-15T21:00:00Z = 1760562000
    let w_5h = RateWindowInfo {
        id: "five_hour".to_owned(),
        utilization: 0.184,
        resets_at: Some(1_760_562_000),
    };
    assert_eq!(
        format_rate_window_summary_with_tz(&w_5h, &utc),
        "5h 18% · resets 21:00"
    );
    assert_eq!(
        format_rate_window_value_with_tz(&w_5h, &utc),
        "18% · resets 21:00"
    );

    let w_7d = RateWindowInfo {
        id: "seven_day".to_owned(),
        utilization: 0.19,
        resets_at: None,
    };
    assert_eq!(format_rate_window_summary_with_tz(&w_7d, &utc), "7d 19%");
    assert_eq!(format_rate_window_value_with_tz(&w_7d, &utc), "19%");
}

#[test]
fn utilization_clamps_non_finite_and_out_of_range_values() {
    assert_eq!(format_rate_utilization_pct(f64::NAN), 0);
    assert_eq!(format_rate_utilization_pct(-0.2), 0);
    assert_eq!(format_rate_utilization_pct(1.4), 100);
    assert_eq!(rate_utilization_fraction(f64::INFINITY), 0.0);
    assert_eq!(rate_utilization_fraction(0.5), 0.5);
    assert_eq!(rate_utilization_fraction(1.8), 1.0);
}

#[test]
fn transport_provider_detection_uses_auth_kind_or_known_ids() {
    let ext = ProviderAuthInfo {
        id: "my-custom-cli".to_owned(),
        display_name: "My CLI".to_owned(),
        auth_kind: "external_cli".to_owned(),
        detail: String::new(),
        recommended: false,
        state: AuthState::Configured,
        accounts: Vec::new(),
        active: None,
    };
    assert!(is_transport_provider("my-custom-cli", Some(&ext)));
    assert!(is_transport_provider("claude-sub", None));
    assert!(is_transport_provider("antigravity", None));
    assert!(!is_transport_provider("openai", None));
}

#[test]
fn the_compact_meter_shows_the_tightest_window() {
    let windows = vec![
        RateWindowInfo {
            id: "5h".to_owned(),
            utilization: 0.21,
            resets_at: None,
        },
        RateWindowInfo {
            id: "monthly".to_owned(),
            utilization: 0.72,
            resets_at: None,
        },
        RateWindowInfo {
            id: "seven_day".to_owned(),
            utilization: 0.04,
            resets_at: None,
        },
    ];
    let tight = tightest_window(&windows).unwrap();
    assert_eq!(format_compact_window(tight), "monthly 72%");
    assert_eq!(format_compact_window(&windows[2]), "7d 4%");
    assert!(tightest_window(&[]).is_none());
}
