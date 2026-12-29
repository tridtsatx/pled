//! Rollback after an unacknowledged attach.

use std::path::PathBuf;

use super::*;

#[test]
fn committed_attach_timeout_preserves_retry_state() {
    let lifecycle = LifecycleState::new(1);
    let session = SessionId::new("ses_test");
    let attempt = lifecycle.begin_attach(
        Attach::New {
            cwd: PathBuf::from("/tmp"),
            model: None,
            effort: None,
            mode: None,
            profile: None,
            max_turns: None,
            max_budget_usd: None,
        },
        2,
        "key".into(),
    );
    *lock(&lifecycle.desired_attach) = Some(AttachAttempt {
        request_id: attempt.request_id,
        idempotency_key: attempt.idempotency_key.clone(),
        target: Attach::Resume {
            session: session.clone(),
        },
        session_epoch: attempt.session_epoch,
        connection_epoch: attempt.connection_epoch,
        history_limit: None,
        after_item_seq: None,
    });
    *lock(&lifecycle.attached_session) = Some(session.clone());

    clear_unacknowledged_attach_state(&lifecycle, &attempt);

    assert_eq!(lifecycle.desired_attach().unwrap().target, attempt.target);
    assert!(lifecycle.session().is_none());
    let retry = lifecycle.retry_attach(&attempt.target, 3).unwrap();
    assert_eq!(retry.idempotency_key, attempt.idempotency_key);
}
