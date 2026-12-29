use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

use super::*;

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.insert(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    map
}

#[test]
fn parses_both_windows_with_absolute_resets() {
    let map = headers(&[
        ("x-codex-primary-used-percent", "12.5"),
        ("x-codex-primary-window-minutes", "300"),
        ("x-codex-primary-reset-at", "1704069000"),
        ("x-codex-secondary-used-percent", "40"),
        ("x-codex-secondary-window-minutes", "10080"),
        ("x-codex-secondary-reset-at", "1704074400"),
    ]);
    let windows = parse_headers(&map, 0);
    assert_eq!(
        windows,
        vec![
            RateWindowInfo {
                id: "5h".into(),
                utilization: 0.125,
                resets_at: Some(1_704_069_000),
            },
            RateWindowInfo {
                id: "7d".into(),
                utilization: 0.4,
                resets_at: Some(1_704_074_400),
            },
        ]
    );
}

#[test]
fn a_relative_reset_is_anchored_at_now() {
    let map = headers(&[
        ("x-codex-primary-used-percent", "98"),
        ("x-codex-primary-window-minutes", "10080"),
        ("x-codex-primary-reset-after-seconds", "3600"),
    ]);
    let windows = parse_headers(&map, 1_000);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "7d");
    assert_eq!(windows[0].resets_at, Some(4_600));
    assert!((windows[0].utilization - 0.98).abs() < 1e-9);
}

#[test]
fn no_headers_or_all_zero_windows_report_nothing() {
    assert!(parse_headers(&HeaderMap::new(), 0).is_empty());
    let zeros = headers(&[
        ("x-codex-secondary-used-percent", "0"),
        ("x-codex-secondary-window-minutes", "0"),
    ]);
    assert!(parse_headers(&zeros, 0).is_empty());
}

#[test]
fn garbage_values_are_ignored_and_percent_is_clamped() {
    let map = headers(&[
        ("x-codex-primary-used-percent", "abc"),
        ("x-codex-secondary-used-percent", "150"),
        ("x-codex-secondary-window-minutes", "90"),
    ]);
    let windows = parse_headers(&map, 0);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "90m");
    assert_eq!(windows[0].utilization, 1.0);
    assert_eq!(windows[0].resets_at, None);
}

#[test]
fn a_window_without_minutes_keeps_its_slot_name() {
    let map = headers(&[("x-codex-primary-used-percent", "5")]);
    assert_eq!(parse_headers(&map, 0)[0].id, "primary");
}

#[test]
fn window_labels() {
    use crate::limits::window_label;
    assert_eq!(window_label(300).as_deref(), Some("5h"));
    assert_eq!(window_label(10_080).as_deref(), Some("7d"));
    assert_eq!(window_label(43_200).as_deref(), Some("30d"));
    assert_eq!(window_label(45).as_deref(), Some("45m"));
    assert_eq!(window_label(0), None);
}

#[test]
fn parses_wham_usage_body() {
    let body = serde_json::json!({
        "rate_limit": {
            "primary_window": {
                "used_percent": 14.5,
                "limit_window_seconds": 18000,
                "reset_after_seconds": 3600,
                "reset_at": 1784542800
            },
            "secondary_window": {
                "used_percent": 42.0,
                "limit_window_seconds": 604800,
                "reset_after_seconds": 7200
            }
        }
    });
    let windows = parse_usage(&body, 1_000);
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].id, "5h");
    assert!((windows[0].utilization - 0.145).abs() < 1e-9);
    assert_eq!(windows[0].resets_at, Some(1_784_542_800));
    assert_eq!(windows[1].id, "7d");
    assert!((windows[1].utilization - 0.42).abs() < 1e-9);
    assert_eq!(windows[1].resets_at, Some(8_200));

    let empty = serde_json::json!({"rate_limit": {"primary_window": null, "secondary_window": {"used_percent": 0}}});
    assert!(parse_usage(&empty, 1_000).is_empty());
}
