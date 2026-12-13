use super::*;

fn status(installed: bool) -> TransportStatus {
    TransportStatus {
        installed,
        version: None,
        signed_in: Some(installed),
        detail: String::new(),
        login_hint: String::new(),
    }
}

#[test]
fn empty_cache_is_stale_and_fresh_cache_is_not() {
    let now = Instant::now();
    let mut cache = TransportStatusCache::default();
    assert!(cache.is_stale(now));
    cache.store(
        BTreeMap::from([("claude-sub".to_owned(), status(true))]),
        now,
    );
    assert!(!cache.is_stale(now + Duration::from_secs(10)));
    assert!(cache.is_stale(now + TRANSPORT_STATUS_TTL));
}

#[test]
fn invalidate_keeps_last_statuses_until_the_next_probe() {
    let now = Instant::now();
    let mut cache = TransportStatusCache::default();
    cache.store(
        BTreeMap::from([("antigravity".to_owned(), status(false))]),
        now,
    );
    cache.invalidate();
    assert!(cache.is_stale(now));
    assert_eq!(cache.statuses().len(), 1);
}
