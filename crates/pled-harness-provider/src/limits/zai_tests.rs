use serde_json::json;

use super::*;

#[test]
fn usage_url_is_the_origin_plus_the_quota_path() {
    assert_eq!(
        usage_url("https://api.z.ai/api/coding/paas/v4").as_deref(),
        Some("https://api.z.ai/api/monitor/usage/quota/limit")
    );
    assert_eq!(
        usage_url("https://open.bigmodel.cn/api/coding/paas/v4/").as_deref(),
        Some("https://open.bigmodel.cn/api/monitor/usage/quota/limit")
    );
    assert_eq!(usage_url("not a url"), None);
}

fn fixture() -> serde_json::Value {
    json!({
        "success": true, "code": 200, "msg": "ok",
        "data": {"level": "pro", "limits": [
            {"type": "TOKENS_LIMIT", "unit": 3, "number": 5, "usage": 40_000_000,
             "currentValue": 12_000_000, "percentage": 29, "nextResetTime": 1_796_707_461_000_i64},
            {"type": "TOKENS_LIMIT", "unit": 6, "number": 1, "percentage": 11,
             "nextResetTime": 1_797_206_400_000_i64},
            {"type": "TIME_LIMIT", "unit": 5, "number": 1, "usage": 1000,
             "currentValue": 20, "percentage": 2, "nextResetTime": 1_798_000_000_000_i64,
             "usageDetails": [{"modelCode": "search-prime", "usage": 3}]}
        ]}
    })
}

#[test]
fn parses_the_windows_with_counters_over_rounded_percentages() {
    let windows = parse_usage(&fixture()).unwrap();
    assert_eq!(
        windows,
        vec![
            RateWindowInfo {
                id: "5h".into(),
                utilization: 0.3,
                resets_at: Some(1_796_707_461),
            },
            RateWindowInfo {
                id: "7d".into(),
                utilization: 0.11,
                resets_at: Some(1_797_206_400),
            },
            RateWindowInfo {
                id: "monthly".into(),
                utilization: 0.02,
                resets_at: Some(1_798_000_000),
            },
        ]
    );
}

#[test]
fn keeps_the_most_spent_limit_of_a_repeated_span() {
    let body = json!({"success": true, "data": {"limits": [
        {"type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 10},
        {"type": "CREDIT_LIMIT", "unit": 3, "number": 5, "usage": 100, "currentValue": 60},
        {"type": "SEARCH_LIMIT", "unit": 3, "number": 5, "percentage": 99}
    ]}});
    let windows = parse_usage(&body).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "5h");
    assert_eq!(windows[0].utilization, 0.6);
}

#[test]
fn a_rejection_or_an_empty_reply_is_an_error() {
    let rejected = json!({"success": false, "code": 1001, "msg": "token expired"});
    let err = parse_usage(&rejected).unwrap_err().to_string();
    assert!(err.contains("token expired"), "{err}");
    assert!(parse_usage(&json!({"success": true, "data": {"limits": []}})).is_err());
}
