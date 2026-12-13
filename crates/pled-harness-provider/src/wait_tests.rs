use std::sync::{Arc, Mutex};
use std::time::Duration;

use pled_harness_types::ProviderWait;

use super::*;
use crate::budget::RetryBudget;

fn recorder() -> (WaitObserver, Arc<Mutex<Vec<Option<ProviderWait>>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let observer = WaitObserver::new(move |wait| sink.lock().unwrap().push(wait));
    (observer, seen)
}

#[test]
fn a_request_that_never_waited_reports_nothing() {
    let (observer, seen) = recorder();
    observer.resumed();
    observer.resumed();
    assert!(seen.lock().unwrap().is_empty());
}

#[test]
fn a_reported_wait_is_cleared_exactly_once() {
    let (observer, seen) = recorder();
    observer.waiting(ProviderWait::Queued);
    observer.resumed();
    observer.resumed();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![Some(ProviderWait::Queued), None]
    );
}

#[test]
fn a_retry_carries_attempt_reason_and_a_deadline() {
    let (observer, seen) = recorder();
    let before = pled_harness_types::now_ms();
    observer.retrying(
        &ProviderError::Http {
            status: 503,
            message: "busy".into(),
        },
        2,
        5,
        Duration::from_secs(12),
    );
    let seen = seen.lock().unwrap();
    let Some(Some(ProviderWait::Retrying {
        attempt,
        max,
        until_ms,
        reason,
    })) = seen.first()
    else {
        panic!("expected a retry, got {seen:?}");
    };
    assert_eq!((*attempt, *max, reason.as_str()), (2, 5, "503"));
    assert!(*until_ms >= before + 12_000 && *until_ms <= pled_harness_types::now_ms() + 12_000);
}

#[test]
fn reasons_are_short_labels() {
    assert_eq!(
        wait_reason(&ProviderError::RateLimited("x".into())),
        "rate limited"
    );
    assert_eq!(
        wait_reason(&ProviderError::Transport("x".into())),
        "connection"
    );
    assert_eq!(wait_reason(&ProviderError::IdleTimeout(30)), "timeout");
}

#[test]
fn the_observer_never_makes_two_requests_unequal() {
    let (observer, _) = recorder();
    assert_eq!(observer, WaitObserver::default());
}

#[tokio::test]
async fn a_backoff_announces_the_retry_it_sleeps_before() {
    let (observer, seen) = recorder();
    let mut budget = RetryBudget::new(3).observed(observer);
    assert!(budget.reserve());
    budget
        .back_off(
            &ProviderError::RateLimited("slow down".into()),
            Duration::from_millis(1),
        )
        .await;
    let seen = seen.lock().unwrap();
    assert!(
        matches!(
            seen.as_slice(),
            [Some(ProviderWait::Retrying { attempt: 1, max: 3, reason, .. })] if reason == "rate limited"
        ),
        "{seen:?}"
    );
}

#[tokio::test]
async fn admission_says_it_queued_and_clears_once_the_slot_is_held() {
    let governor = crate::governor::ProviderGovernor::new(crate::ProviderLimits {
        max_concurrency: 1,
        ..crate::ProviderLimits::default()
    });
    let (observer, seen) = recorder();
    let budget = RetryBudget::new(0).observed(observer);

    let first = budget.admit(&governor, 0).await.expect("free slot");
    assert!(
        seen.lock().unwrap().is_empty(),
        "an immediate slot is no wait"
    );

    let second = tokio::spawn({
        let governor = Arc::clone(&governor);
        async move { budget.admit(&governor, 0).await.map(drop) }
    });
    while seen.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }
    assert_eq!(*seen.lock().unwrap(), vec![Some(ProviderWait::Queued)]);
    drop(first);
    second.await.expect("joined").expect("slot handed over");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![Some(ProviderWait::Queued), None]
    );
}
