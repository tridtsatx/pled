use serde_json::json;

use super::*;

#[test]
fn usage_url_matches_only_opencode_go_bases() {
    assert_eq!(usage_url("https://opencode.ai/zen/go/v1"), Some(USAGE_URL));
    assert_eq!(usage_url("https://opencode.ai/zen/go/v1/"), Some(USAGE_URL));
    assert_eq!(usage_url("https://opencode.ai/zen/go"), Some(USAGE_URL));
    assert_eq!(
        usage_url("https://opencode.ai/inference/go/v1"),
        Some(USAGE_URL)
    );
    assert_eq!(usage_url("https://opencode.ai/zen/v1"), None);
    assert_eq!(usage_url("https://api.openai.com/v1"), None);
}

/// The shape the endpoint answers with (as decoded by oh-my-pi on 2026-12-08).
fn fixture() -> serde_json::Value {
    json!({
        "usage": {
            "rolling": {"percent": 21, "status": "ok", "resetsAt": "2026-12-08T05:24:21.000Z"},
            "weekly": {"percent": 4, "status": "ok", "resetsAt": "2026-12-14T00:00:00Z"},
            "monthly": {"percent": 72, "status": "ok", "resetsAt": "2026-12-08T10:39:27Z"}
        }
    })
}

#[test]
fn parses_the_three_windows() {
    let windows = parse_usage(&fixture()).unwrap();
    assert_eq!(
        windows,
        vec![
            RateWindowInfo {
                id: "5h".into(),
                utilization: 0.21,
                resets_at: Some(1_796_707_461),
            },
            RateWindowInfo {
                id: "7d".into(),
                utilization: 0.04,
                resets_at: Some(1_797_206_400),
            },
            RateWindowInfo {
                id: "monthly".into(),
                utilization: 0.72,
                resets_at: Some(1_796_726_367),
            },
        ]
    );
}

#[test]
fn a_rate_limited_window_is_full_and_numeric_resets_are_read() {
    let body = json!({"usage": {
        "rolling": {"percent": 40, "status": "rate-limited", "resetsAt": 1_796_707_461_000_i64},
        "weekly": {"percent": 150, "status": "ok", "resetsAt": 1_797_206_400}
    }});
    let windows = parse_usage(&body).unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].utilization, 1.0);
    assert_eq!(windows[0].resets_at, Some(1_796_707_461));
    assert_eq!(windows[1].utilization, 1.0);
    assert_eq!(windows[1].resets_at, Some(1_797_206_400));
}

#[test]
fn malformed_replies_are_errors() {
    assert!(parse_usage(&json!({})).is_err());
    assert!(parse_usage(&json!({"usage": {}})).is_err());
    assert!(parse_usage(&json!({"usage": {"rolling": {"percent": "x"}}})).is_err());
    // A window without a reset time still counts.
    let windows = parse_usage(&json!({"usage": {"weekly": {"percent": 10}}})).unwrap();
    assert_eq!(windows[0].resets_at, None);
}

/// Live check against the real endpoint: `OPENCODE_GO_API_KEY=… cargo test -p
/// pled-harness-provider -- --ignored opencode_go_live`.
#[tokio::test]
#[ignore = "network"]
async fn opencode_go_live() {
    let Ok(key) = std::env::var("OPENCODE_GO_API_KEY") else {
        return;
    };
    let windows = fetch(&reqwest::Client::new(), USAGE_URL, &key)
        .await
        .unwrap();
    assert!(!windows.is_empty());
}
