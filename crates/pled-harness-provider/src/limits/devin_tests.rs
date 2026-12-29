use std::collections::BTreeMap;

use pled_harness_types::{ProviderConfig, ProviderDefaults};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::Provider;
use crate::devin::Devin;

#[test]
fn parses_daily_and_weekly_quotas_and_respects_hide_flags() {
    let body = json!({
        "userStatus": {
            "planStatus": {
                "dailyQuotaRemainingPercent": 80,
                "weeklyQuotaRemainingPercent": 25.5,
                "dailyQuotaResetAtUnix": "1789372800",
                "weeklyQuotaResetAtUnix": 1789891200,
                "hideDailyQuota": false,
                "hideWeeklyQuota": false
            }
        }
    });
    let windows = parse_user_status(&body).expect("windows parsed");
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].id, "daily");
    assert!((windows[0].utilization - 0.2).abs() < 1e-9);
    assert_eq!(windows[0].resets_at, Some(1_789_372_800));
    assert_eq!(windows[1].id, "7d");
    assert!((windows[1].utilization - 0.745).abs() < 1e-9);
    assert_eq!(windows[1].resets_at, Some(1_789_891_200));

    let hidden = json!({
        "userStatus": {
            "planStatus": {
                "dailyQuotaRemainingPercent": 50,
                "weeklyQuotaRemainingPercent": 60,
                "hideDailyQuota": true
            }
        }
    });
    let only_weekly = parse_user_status(&hidden).expect("weekly only");
    assert_eq!(only_weekly.len(), 1);
    assert_eq!(only_weekly[0].id, "7d");
}

#[test]
fn handles_proto3_omitted_zero_remaining_legacy_credits_and_empty_plan() {
    let depleted = json!({
        "user_status": {
            "plan_status": {
                "daily_quota_reset_at_unix": 1789372800
            }
        }
    });
    let w = parse_user_status(&depleted).expect("depleted daily");
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].id, "daily");
    assert_eq!(w[0].utilization, 1.0);
    assert_eq!(w[0].resets_at, Some(1_789_372_800));

    let legacy = json!({
        "userStatus": {
            "planStatus": {
                "availablePromptCredits": 500,
                "usedPromptCredits": 125,
                "planEnd": "2026-12-31T00:00:00Z"
            }
        }
    });
    let credits = parse_user_status(&legacy).expect("legacy credits");
    assert_eq!(credits.len(), 1);
    assert_eq!(credits[0].id, "monthly");
    assert!((credits[0].utilization - 0.25).abs() < 1e-9);
    assert!(credits[0].resets_at.is_some());

    assert_eq!(
        parse_user_status(&json!({"userStatus": {"planStatus": {}}})),
        None
    );
}

#[tokio::test]
async fn devin_provider_fetch_rate_limits_posts_connect_json() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 4096];
        let n = socket.read(&mut buf).await.unwrap();
        let req = String::from_utf8_lossy(&buf[..n]);
        assert!(
            req.starts_with("POST /exa.seat_management_pb.SeatManagementService/GetUserStatus ")
        );
        assert!(
            req.to_ascii_lowercase()
                .contains("content-type: application/json")
        );
        let body = serde_json::json!({
            "userStatus": {
                "planStatus": {
                    "dailyQuotaRemainingPercent": 40,
                    "dailyQuotaResetAtUnix": 1789372800,
                    "weeklyQuotaRemainingPercent": 70,
                    "weeklyQuotaResetAtUnix": 1789891200
                }
            }
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(resp.as_bytes()).await.unwrap();
    });

    let base_url = format!("http://{addr}");
    let cfg = ProviderConfig {
        base_url: base_url.clone(),
        ..Default::default()
    };
    let provider = Devin::new(
        "devin",
        cfg,
        ProviderDefaults::default(),
        "devin-session-token$abc",
        "devin-session-token$abc",
        base_url,
        BTreeMap::new(),
    )
    .expect("valid devin provider");

    let windows = provider
        .fetch_rate_limits()
        .await
        .expect("fetch ok")
        .expect("windows present");
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].id, "daily");
    assert!((windows[0].utilization - 0.6).abs() < 1e-9);
    assert_eq!(windows[1].id, "7d");
    assert!((windows[1].utilization - 0.3).abs() < 1e-9);

    server.await.unwrap();
}
