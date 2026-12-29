use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::EvictNotice;

struct FakeSession {
    evictions: AtomicUsize,
}

impl EvictableSession for FakeSession {
    fn begin_evict(
        &self,
    ) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> {
        self.evictions.fetch_add(1, Ordering::SeqCst);
        Some(Box::pin(async {}))
    }
}

#[tokio::test]
async fn evicts_oldest_idle_session_and_notifies_observer() {
    let notices: Arc<StdMutex<Vec<EvictNotice>>> = Arc::new(StdMutex::new(Vec::new()));
    let captured = Arc::clone(&notices);
    let pool = SessionPool::new(Some(Arc::new(move |notice| {
        captured.lock().unwrap().push(notice);
    })));

    let s1 = Arc::new(FakeSession {
        evictions: AtomicUsize::new(0),
    });
    let s2 = Arc::new(FakeSession {
        evictions: AtomicUsize::new(0),
    });
    let s3 = Arc::new(FakeSession {
        evictions: AtomicUsize::new(0),
    });

    let id1 = pool.alloc_id();
    pool.register_live(
        id1,
        PoolMode::PerSession,
        "ext-1".to_string(),
        false,
        Arc::downgrade(&(Arc::clone(&s1) as Arc<dyn EvictableSession>)),
    );
    let id2 = pool.alloc_id();
    pool.register_live(
        id2,
        PoolMode::PerSession,
        "ext-2".to_string(),
        false,
        Arc::downgrade(&(Arc::clone(&s2) as Arc<dyn EvictableSession>)),
    );

    // Opening a 3rd session with max_live = 2 evicts ext-1 (oldest idle).
    let id3 = pool.alloc_id();
    let victims = pool.before_open(id3, PoolMode::PerSession, 2);
    assert_eq!(victims.len(), 1);
    assert_eq!(victims[0].local_id, id1);
    pool.run_evictions(victims).await;
    pool.register_live(
        id3,
        PoolMode::PerSession,
        "ext-3".to_string(),
        false,
        Arc::downgrade(&(Arc::clone(&s3) as Arc<dyn EvictableSession>)),
    );

    assert_eq!(s1.evictions.load(Ordering::SeqCst), 1);
    assert_eq!(s2.evictions.load(Ordering::SeqCst), 0);
    let seen = notices.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].transport, ANTIGRAVITY_ID);
    assert_eq!(seen[0].external_id.as_deref(), Some("ext-1"));
    assert_eq!(seen[0].cap, 2);
}

#[tokio::test]
async fn soft_cap_never_evicts_busy_sessions_and_drains_on_finish() {
    let pool = SessionPool::new(None);
    let s1 = Arc::new(FakeSession {
        evictions: AtomicUsize::new(0),
    });
    let s2 = Arc::new(FakeSession {
        evictions: AtomicUsize::new(0),
    });
    let s3 = Arc::new(FakeSession {
        evictions: AtomicUsize::new(0),
    });

    let id1 = pool.alloc_id();
    pool.register_live(
        id1,
        PoolMode::PerSession,
        "ext-1".to_string(),
        true,
        Arc::downgrade(&(Arc::clone(&s1) as Arc<dyn EvictableSession>)),
    );
    let id2 = pool.alloc_id();
    pool.register_live(
        id2,
        PoolMode::PerSession,
        "ext-2".to_string(),
        true,
        Arc::downgrade(&(Arc::clone(&s2) as Arc<dyn EvictableSession>)),
    );

    let id3 = pool.alloc_id();
    let victims = pool.before_open(id3, PoolMode::PerSession, 2);
    assert!(victims.is_empty(), "busy sessions must never be evicted");
    pool.register_live(
        id3,
        PoolMode::PerSession,
        "ext-3".to_string(),
        true,
        Arc::downgrade(&(Arc::clone(&s3) as Arc<dyn EvictableSession>)),
    );

    // Once id1 finishes its turn while 3 are live, id1 becomes idle and is evicted.
    let overflow = pool.on_turn_finished(id1, 2);
    assert_eq!(overflow.len(), 1);
    assert_eq!(overflow[0].local_id, id1);
    pool.run_evictions(overflow).await;
    assert_eq!(s1.evictions.load(Ordering::SeqCst), 1);
    assert_eq!(s2.evictions.load(Ordering::SeqCst), 0);
    assert_eq!(s3.evictions.load(Ordering::SeqCst), 0);
}

#[test]
fn single_process_mode_uses_16_session_cap() {
    assert_eq!(PoolMode::PerSession.cap(2), 2);
    assert_eq!(PoolMode::PerSession.cap(0), 1);
    assert_eq!(PoolMode::SingleProcess.cap(2), MAX_SINGLE_PROCESS_SESSIONS);
}
