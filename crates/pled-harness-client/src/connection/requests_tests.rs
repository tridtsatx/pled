//! Pending request cancellation and attach rollback.

use std::path::PathBuf;

use super::*;

#[test]
fn dropping_pending_request_removes_waiter_and_rolls_back_attach() {
    let lifecycle = Arc::new(LifecycleState::new(1));
    let attempt = lifecycle.begin_attach(
        Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: None,
        },
        2,
        "key".into(),
    );
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let pending_attaches = Arc::new(Mutex::new(HashMap::new()));
    let (tx, _rx) = oneshot::channel();
    lock(&pending).insert(attempt.request_id, tx);
    lock(&pending_attaches).insert(attempt.request_id, attempt.clone());
    let guard = PendingRequestGuard::new(
        attempt.request_id,
        pending.clone(),
        pending_attaches.clone(),
        lifecycle.clone(),
        Some(attempt.clone()),
    );

    drop(guard);

    assert!(lock(&pending).is_empty());
    assert!(lock(&pending_attaches).is_empty());
    assert_eq!(lifecycle.desired_attach().unwrap().target, attempt.target);
    assert!(lifecycle.session().is_none());
}
