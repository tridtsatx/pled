use serde_json::json;

use super::*;

#[test]
fn usage_url_is_the_fixed_endpoint_for_the_synthetic_host_only() {
    assert_eq!(
        usage_url("https://api.synthetic.new/openai/v1").as_deref(),
        Some("https://api.synthetic.new/v2/quotas")
    );
    assert_eq!(usage_url("https://example.test/v1"), None);
    assert_eq!(usage_url("https://api.synthetic.new.evil.test/v1"), None);
}

#[test]
fn parses_the_rolling_requests_and_the_weekly_credits() {
    let body = json!({
        "rollingFiveHourLimit": {
            "remaining": 108, "max": 135, "limited": false,
            "nextTickAt": "2026-12-08T05:24:21Z", "tickPercent": 0.05
        },
        "weeklyTokenLimit": {
            "percentRemaining": 75, "maxCredits": "$24.00", "remainingCredits": "$18.00",
            "nextRegenAt": "2026-12-14T00:00:00Z", "nextRegenCredits": "$0.48"
        }
    });
    assert_eq!(
        parse_quotas(&body).unwrap(),
        vec![
            RateWindowInfo {
                id: "5h".into(),
                utilization: 0.2,
                resets_at: Some(1_796_707_461),
            },
            RateWindowInfo {
                id: "7d".into(),
                utilization: 0.25,
                resets_at: Some(1_797_206_400),
            },
        ]
    );
}

#[test]
fn a_limited_rolling_window_is_spent_and_credits_fall_back_to_the_amounts() {
    let body = json!({
        "rollingFiveHourLimit": {"remaining": 9, "max": 135, "limited": true},
        "weeklyTokenLimit": {"maxCredits": "$20.00", "remainingCredits": "$5.00"}
    });
    let windows = parse_quotas(&body).unwrap();
    assert_eq!(windows[0].utilization, 1.0);
    assert_eq!(windows[0].resets_at, None);
    assert_eq!(windows[1].id, "7d");
    assert_eq!(windows[1].utilization, 0.75);
}

#[test]
fn a_block_without_numbers_is_skipped_and_an_empty_reply_is_an_error() {
    let only_weekly = json!({
        "rollingFiveHourLimit": {"limited": false},
        "weeklyTokenLimit": {"percentRemaining": 100}
    });
    let windows = parse_quotas(&only_weekly).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].utilization, 0.0);
    assert!(parse_quotas(&json!({})).is_err());
}
