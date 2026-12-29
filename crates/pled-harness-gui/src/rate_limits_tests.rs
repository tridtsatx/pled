use chrono::FixedOffset;
use pled_harness_types::{AuthState, ProviderAuthInfo, RateWindowInfo};

use super::{
    format_compact_window, format_rate_utilization_pct, format_rate_window_id,
    format_rate_window_summary_with_tz, format_rate_window_value_with_tz, is_transport_provider,
    order_windows_for_model, rate_utilization_fraction, tightest_window, tightest_window_for_model,
    window_matches_model,
};

#[test]
fn rate_window_id_maps_known_windows_and_unknown_labels() {
    assert_eq!(format_rate_window_id("five_hour"), "5h");
    assert_eq!(format_rate_window_id("5h"), "5h");
    assert_eq!(format_rate_window_id("daily"), "1d");
    assert_eq!(format_rate_window_id("1d"), "1d");
    assert_eq!(format_rate_window_id("24h"), "1d");
    assert_eq!(format_rate_window_id("seven_day"), "7d");
    assert_eq!(format_rate_window_id("7d"), "7d");
    assert_eq!(format_rate_window_id("monthly"), "monthly");
    assert_eq!(format_rate_window_id("five_hour_gemini"), "5h gemini");
    assert_eq!(
        format_rate_window_id("seven_day_claude/gpt"),
        "7d claude/gpt"
    );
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

fn win(id: &str, utilization: f64) -> RateWindowInfo {
    RateWindowInfo {
        id: id.to_owned(),
        utilization,
        resets_at: None,
    }
}

#[test]
fn quota_family_matching_separates_gemini_claude_gpt_and_global_windows() {
    // Global windows apply to every model, including unknown families like Argon.
    for global in ["five_hour", "seven_day", "daily", "monthly"] {
        assert!(window_matches_model(global, "gemini-4-neon"));
        assert!(window_matches_model(global, "claude-opus-5-5"));
        assert!(window_matches_model(global, "gpt-5"));
        assert!(window_matches_model(global, "argon-1"));
    }

    // Gemini and orchestrator/imagen/veo map to Gemini.
    assert!(window_matches_model("seven_day_gemini", "gemini-4-neon"));
    assert!(window_matches_model(
        "five_hour_gemini",
        "gemini-pro-orchestrator-neon"
    ));
    assert!(window_matches_model("seven_day_gemini", "imagen-4"));
    assert!(window_matches_model("seven_day_gemini", "veo-3"));
    assert!(!window_matches_model(
        "seven_day_claude/gpt",
        "gemini-4-neon"
    ));

    // Claude general and sub-tier windows.
    assert!(window_matches_model(
        "seven_day_claude/gpt",
        "claude-opus-5-5"
    ));
    assert!(window_matches_model("seven_day_opus", "claude-opus-5-5"));
    assert!(!window_matches_model("seven_day_opus", "claude-sonnet-5-5"));
    assert!(window_matches_model(
        "seven_day_sonnet",
        "claude-sonnet-5-5"
    ));
    assert!(window_matches_model("seven_day_haiku", "claude-haiku-4-5"));
    assert!(!window_matches_model("seven_day_gemini", "claude-opus-5-5"));

    // GPT / o1 / o3 / o4 / codex.
    assert!(window_matches_model("seven_day_claude/gpt", "gpt-5"));
    assert!(window_matches_model("seven_day_codex", "o3-pro"));
    assert!(window_matches_model("seven_day_gpt", "o4-mini"));
    assert!(!window_matches_model("seven_day_gemini", "gpt-5"));

    // Unknown family (Argon) does not match family-tagged windows.
    assert!(!window_matches_model("seven_day_gemini", "argon-1"));
    assert!(!window_matches_model("seven_day_claude/gpt", "argon-1"));
}

#[test]
fn tightest_window_for_model_prefers_active_family_and_falls_back() {
    let windows = vec![
        win("five_hour_gemini", 0.10),
        win("seven_day_claude/gpt", 0.92),
    ];
    assert_eq!(
        tightest_window_for_model(&windows, Some("gemini-4-neon")).map(|w| w.id.as_str()),
        Some("five_hour_gemini")
    );
    assert_eq!(
        tightest_window_for_model(&windows, Some("gemini-pro-orchestrator-neon"))
            .map(|w| w.id.as_str()),
        Some("five_hour_gemini")
    );
    assert_eq!(
        tightest_window_for_model(&windows, Some("claude-opus-5-5")).map(|w| w.id.as_str()),
        Some("seven_day_claude/gpt")
    );

    // Unknown model with no matching window falls back to global tightest.
    assert_eq!(
        tightest_window_for_model(&windows, Some("argon-1")).map(|w| w.id.as_str()),
        Some("seven_day_claude/gpt")
    );
    // Unknown model with a global window uses the global window instead of another family.
    let with_global = vec![
        win("five_hour", 0.30),
        win("seven_day_claude/gpt", 0.92),
        win("five_hour_gemini", 0.10),
    ];
    assert_eq!(
        tightest_window_for_model(&with_global, Some("argon-1")).map(|w| w.id.as_str()),
        Some("five_hour")
    );
    // None or blank model id falls back to overall tightest.
    assert_eq!(
        tightest_window_for_model(&windows, None).map(|w| w.id.as_str()),
        Some("seven_day_claude/gpt")
    );
    assert_eq!(
        tightest_window_for_model(&windows, Some("   ")).map(|w| w.id.as_str()),
        Some("seven_day_claude/gpt")
    );
    assert!(tightest_window_for_model(&[], Some("gemini-4-neon")).is_none());

    // Tie-breaking matches `tightest_window` (last equal maximum wins).
    let tied = vec![win("five_hour_gemini", 0.50), win("seven_day_gemini", 0.50)];
    assert_eq!(
        tightest_window_for_model(&tied, Some("gemini-4-neon")).map(|w| w.id.as_str()),
        tightest_window(&tied).map(|w| w.id.as_str())
    );
}

#[test]
fn order_windows_for_model_puts_matching_first_stably() {
    let windows = vec![
        win("seven_day_claude/gpt", 0.92),
        win("five_hour_gemini", 0.10),
        win("seven_day_opus", 0.80),
        win("five_hour", 0.25),
        win("seven_day_gemini", 0.40),
    ];
    let gemini = order_windows_for_model(&windows, Some("gemini-4-neon"));
    let gemini_ids: Vec<&str> = gemini.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(
        gemini_ids,
        [
            "five_hour_gemini",
            "five_hour",
            "seven_day_gemini",
            "seven_day_claude/gpt",
            "seven_day_opus",
        ]
    );

    let sonnet = order_windows_for_model(&windows, Some("claude-sonnet-5-5"));
    let sonnet_ids: Vec<&str> = sonnet.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(
        sonnet_ids,
        [
            "seven_day_claude/gpt",
            "five_hour",
            "five_hour_gemini",
            "seven_day_opus",
            "seven_day_gemini",
        ]
    );

    let unchanged_windows = order_windows_for_model(&windows, None);
    let unchanged: Vec<&str> = unchanged_windows.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(
        unchanged,
        [
            "seven_day_claude/gpt",
            "five_hour_gemini",
            "seven_day_opus",
            "five_hour",
            "seven_day_gemini",
        ]
    );
}
