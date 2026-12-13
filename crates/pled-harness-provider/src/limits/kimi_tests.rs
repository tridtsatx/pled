use serde_json::json;

use super::*;

#[test]
fn usage_url_appends_usages_to_the_base() {
    assert_eq!(
        usage_url("https://api.kimi.com/coding/v1"),
        "https://api.kimi.com/coding/v1/usages"
    );
    assert_eq!(
        usage_url("https://api.kimi.ai/coding/v1/"),
        "https://api.kimi.ai/coding/v1/usages"
    );
}

#[test]
fn parses_the_weekly_quota_and_the_rolling_window() {
    let body = json!({
        "usage": {"limit": "100", "used": "27", "resetTime": "2026-12-14T00:00:00Z"},
        "limits": [{
            "window": {"duration": 300, "timeUnit": "TIME_UNIT_MINUTE"},
            "detail": {"limit": "100", "remaining": "80", "resetTime": "2026-12-08T05:24:21Z"}
        }]
    });
    assert_eq!(
        parse_usage(&body).unwrap(),
        vec![
            RateWindowInfo {
                id: "7d".into(),
                utilization: 0.27,
                resets_at: Some(1_797_206_400),
            },
            RateWindowInfo {
                id: "5h".into(),
                utilization: 0.2,
                resets_at: Some(1_796_707_461),
            },
        ]
    );
}

#[test]
fn an_entry_without_a_span_or_a_limit_is_skipped() {
    let body = json!({
        "usage": {"limit": 0, "used": 0},
        "limits": [
            {"detail": {"limit": 10, "used": 1}},
            {"window": {"duration": 1, "timeUnit": "TIME_UNIT_DAY"}, "detail": {"limit": 10, "used": 5}}
        ]
    });
    let windows = parse_usage(&body).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "1d");
    assert_eq!(windows[0].utilization, 0.5);
    assert!(parse_usage(&json!({"usage": {}})).is_err());
}
