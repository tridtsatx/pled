use pled_harness_types::ProviderWait;

use super::wait_line;

#[test]
fn test_retry_line_counts_down_from_now_and_names_attempt_and_reason() {
    let wait = ProviderWait::Retrying {
        attempt: 2,
        max: 5,
        until_ms: 1_300_001,
        reason: "429".into(),
    };
    let line = wait_line(&wait, 1_000_000);
    assert!(line.contains("301"), "{line}");
    assert!(line.contains("2/5"), "{line}");
    assert!(line.contains("429"), "{line}");
}

#[test]
fn test_retry_line_for_a_past_deadline_is_zero_seconds() {
    let wait = ProviderWait::Retrying {
        attempt: 1,
        max: 3,
        until_ms: 10,
        reason: "timeout".into(),
    };
    assert!(wait_line(&wait, 5_000).contains('0'));
}

#[test]
fn test_queued_line_is_not_empty() {
    assert!(!wait_line(&ProviderWait::Queued, 0).is_empty());
}
