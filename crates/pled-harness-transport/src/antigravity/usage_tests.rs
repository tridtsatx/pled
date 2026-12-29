use super::{parse_usage_json, usage_args};

#[test]
fn usage_args_strips_acp_and_keeps_wrapper_prefix() {
    assert_eq!(usage_args(&["acp".to_string()]), vec!["usage", "--json"]);
    assert_eq!(
        usage_args(&["-u".to_string(), "fake_agy.py".to_string()]),
        vec!["-u", "fake_agy.py", "usage", "--json"]
    );
    assert_eq!(
        usage_args(&[
            "wrapper".to_string(),
            "acp".to_string(),
            "--flag".to_string()
        ]),
        vec!["wrapper", "usage", "--json"]
    );
}

#[test]
fn parses_grouped_agy_usage_json_and_orders_windows() {
    let raw = br#"{
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.22,
                                "reset_time": "2026-12-27T19:38:44Z"
                            },
                            {
                                "id": "gemini-5h",
                                "window": "5h",
                                "remaining_fraction": 0.69,
                                "reset_time": "2026-12-27T21:37:39Z"
                            }
                        ]
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            {
                                "id": "3p-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.08,
                                "reset_time": "2026-12-28T03:43:09Z"
                            },
                            {
                                "id": "3p-5h",
                                "window": "5h",
                                "remaining_fraction": 1.0,
                                "reset_time": "1970-01-01T00:00:00Z"
                            }
                        ]
                    }
                ]
            }
        }
    }"#;

    let windows = parse_usage_json(raw).unwrap();
    assert_eq!(windows.len(), 4);
    assert_eq!(windows[0].id, "five_hour_gemini");
    assert!((windows[0].utilization - 0.31).abs() < 1e-6);
    assert!(windows[0].resets_at.is_some());

    assert_eq!(windows[1].id, "seven_day_gemini");
    assert!((windows[1].utilization - 0.78).abs() < 1e-6);
    assert!(windows[1].resets_at.is_some());

    assert_eq!(windows[2].id, "five_hour_claude/gpt");
    assert_eq!(windows[2].utilization, 0.0);
    assert_eq!(windows[2].resets_at, None);

    assert_eq!(windows[3].id, "seven_day_claude/gpt");
    assert!((windows[3].utilization - 0.92).abs() < 1e-6);
    assert!(windows[3].resets_at.is_some());
}

#[test]
fn checks_status_field_and_skips_missing_remaining_fraction() {
    let auth_err = parse_usage_json(br#"{"status":"unauthenticated"}"#).unwrap_err();
    assert!(matches!(auth_err, crate::TransportError::NotSignedIn(_)));

    let other_err =
        parse_usage_json(br#"{"status":"error","error":"quota backend down"}"#).unwrap_err();
    assert!(
        matches!(other_err, crate::TransportError::Remote(msg) if msg.contains("quota backend down"))
    );

    let partial = br#"{
        "status": "ok",
        "groups": [{
            "name": "Gemini",
            "buckets": [
                { "id": "gemini-5h", "window": "5h" },
                { "id": "gemini-weekly", "window": "weekly", "remaining_fraction": null },
                { "id": "gemini-daily", "window": "daily", "remaining_fraction": 0.4 }
            ]
        }]
    }"#;
    let windows = parse_usage_json(partial).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "daily");
    assert!((windows[0].utilization - 0.6).abs() < 1e-6);
}
