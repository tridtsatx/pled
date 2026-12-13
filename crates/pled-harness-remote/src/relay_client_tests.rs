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
    let request = request("wss://rc.pled.sh/v1/relay?room=ab&role=host").unwrap();
    let agent = request.headers()[header::USER_AGENT].to_str().unwrap();
    assert!(agent.starts_with("Pled-Harness/"), "{agent}");
    assert_eq!(request.uri().host(), Some("rc.pled.sh"));
}
