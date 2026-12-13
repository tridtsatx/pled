use serde_json::json;

use super::*;

#[test]
fn usage_url_is_the_origin_plus_the_remains_path() {
    assert_eq!(
        usage_url("https://api.minimax.io/v1").as_deref(),
        Some("https://api.minimax.io/v1/token_plan/remains")
    );
    assert_eq!(
        usage_url("https://api.minimaxi.com/anthropic/").as_deref(),
        Some("https://api.minimaxi.com/v1/token_plan/remains")
    );
}

fn bucket(name: &str, interval_left: u32, weekly_left: u32) -> serde_json::Value {
    json!({
        "model_name": name,
        "start_time": 1_796_689_200_000_i64, "end_time": 1_796_707_200_000_i64,
        "current_interval_remaining_percent": interval_left, "current_interval_status": 1,
        "current_interval_total_count": 1500,
        "weekly_start_time": 1_796_601_600_000_i64, "weekly_end_time": 1_797_206_400_000_i64,
        "current_weekly_remaining_percent": weekly_left, "current_weekly_status": 1,
        "current_weekly_total_count": 15000
    })
}

#[test]
fn parses_the_interval_and_the_weekly_window() {
    let body =
        json!({"base_resp": {"status_code": 0}, "model_remains": [bucket("general", 79, 96)]});
    assert_eq!(
        parse_usage(&body).unwrap(),
        vec![
            RateWindowInfo {
                id: "5h".into(),
                utilization: 0.21,
                resets_at: Some(1_796_707_200),
            },
            RateWindowInfo {
                id: "7d".into(),
                utilization: 0.04,
                resets_at: Some(1_797_206_400),
            },
        ]
    );
}

#[test]
fn keeps_the_most_spent_bucket_and_honours_exhausted_and_not_in_plan() {
    let mut exhausted = bucket("text", 100, 50);
    exhausted["current_interval_status"] = json!(2);
    let mut absent = bucket("video", 100, 100);
    absent["current_interval_total_count"] = json!(0);
    absent["current_weekly_total_count"] = json!(0);
    absent["current_interval_status"] = json!(3);
    absent["current_weekly_status"] = json!(3);
    let body = json!({
        "base_resp": {"status_code": 0},
        "model_remains": [bucket("general", 79, 96), exhausted, absent]
    });
    let windows = parse_usage(&body).unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].utilization, 1.0);
    assert_eq!(windows[1].utilization, 0.5);
}

#[test]
fn a_rejected_key_is_an_auth_error_even_on_http_200() {
    let body = json!({"base_resp": {"status_code": 1004, "status_msg": "login fail"}});
    assert!(matches!(parse_usage(&body), Err(ProviderError::Auth(_))));
    assert!(parse_usage(&json!({"base_resp": {"status_code": 0}, "model_remains": []})).is_err());
}
