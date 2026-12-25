use super::*;

#[test]
fn the_backoff_doubles_and_stops_at_a_minute() {
    let secs: Vec<u64> = (1..=9).map(|n| base_delay(n).as_secs()).collect();
    assert_eq!(secs, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    assert_eq!(base_delay(0).as_secs(), 1);
    assert_eq!(base_delay(u32::MAX).as_secs(), 60);
}

#[test]
fn the_jitter_stays_within_a_fifth() {
    for attempt in 1..8 {
        let base = base_delay(attempt).as_secs_f64();
        for _ in 0..50 {
            let delay = backoff(attempt).as_secs_f64();
            assert!(
                delay >= base * 0.79 && delay <= base * 1.21,
                "{delay} vs {base}"
            );
        }
    }
}

#[test]
fn the_upgrade_request_carries_the_product_user_agent() {
    let request = request(
        "wss://rc.pled.sh/v1/relay?room=ab&role=host",
        Some("tok123"),
    )
    .unwrap();
    let agent = request.headers()[header::USER_AGENT].to_str().unwrap();
    assert!(agent.starts_with("Pled-Harness/"), "{agent}");
    assert_eq!(request.uri().host(), Some("rc.pled.sh"));
    assert_eq!(
        request.headers()[crate::keys::HOST_TOKEN_HEADER]
            .to_str()
            .unwrap(),
        "tok123"
    );
}

#[tokio::test]
async fn connect_revalidates_relay_url() {
    let tls = Err(RemoteError::Relay("unused".into()));
    let err = connect("ws://evil.example/v1/relay?room=ab&role=device", &tls)
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("invalid relay URL"), "{err}");
}

#[tokio::test]
async fn connect_reports_clear_dns_error_for_unresolvable_host() {
    let tls = tls_config();
    let err = connect("wss://nonexistent.invalid/v1/relay?room=ab&role=host", &tls)
        .await
        .err()
        .unwrap();
    let msg = err.to_string();
    assert!(
        msg.contains("dns lookup of nonexistent.invalid failed"),
        "expected clear DNS error, got: {msg}"
    );
    assert!(
        !msg.contains("Device or resource busy"),
        "must not leak raw EBUSY: {msg}"
    );
}
