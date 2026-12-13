use std::cell::Cell;

use super::*;

#[tokio::test]
async fn concurrent_callers_in_window_share_one_refresh() {
    let cache = TokenCache::default();
    let calls = Cell::new(0);
    let gate = tokio::sync::Semaphore::new(0);
    let mut requests = Vec::new();
    for _ in 0..20 {
        let mut request = Box::pin(cache.ensure_fresh("openai", || async {
            calls.set(calls.get() + 1);
            let _permit = gate.acquire().await.expect("refresh released");
            Ok(("tok".to_string(), Some(now_secs() + 3600)))
        }));
        assert!(futures::poll!(&mut request).is_pending());
        requests.push(request);
    }
    assert_eq!(calls.get(), 1);
    gate.add_permits(1);
    for request in requests {
        assert_eq!(request.await, Ok("tok".to_string()));
    }
    assert_eq!(calls.get(), 1);
}

#[tokio::test]
async fn expiry_inside_margin_forces_refresh_and_remove_invalidates() {
    let cache = TokenCache::default();
    cache.put("p", "old", Some(now_secs() + 10));
    assert_eq!(cache.get_fresh("p", now_secs()), None);
    let tok = cache
        .ensure_fresh("p", || async { Ok(("new".to_string(), None)) })
        .await;
    assert_eq!(tok, Ok("new".to_string()));
    assert_eq!(cache.get_fresh("p", now_secs()).as_deref(), Some("new"));
    cache.remove("p");
    assert_eq!(cache.get_fresh("p", now_secs()), None);
}

#[test]
fn millisecond_expiry_is_normalised() {
    let in_an_hour_ms = (now_secs() + 3600) * 1000;
    assert!(is_fresh(Some(in_an_hour_ms), now_secs()));
    assert!(!is_fresh(Some(now_secs() * 1000), now_secs()));
}

#[tokio::test]
async fn refresh_error_is_not_cached() {
    let cache = TokenCache::default();
    let r = cache
        .ensure_fresh("p", || async {
            Err::<(String, Option<i64>), _>("boom".to_string())
        })
        .await;
    assert_eq!(r, Err("boom".to_string()));
    assert_eq!(cache.get_fresh("p", now_secs()), None);
}
