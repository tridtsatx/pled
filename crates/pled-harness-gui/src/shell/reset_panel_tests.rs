use pled_harness_types::{ResetCredit, ResetCredits};

use super::*;

fn credits(available: u32, expiries: &[Option<i64>]) -> ResetCredits {
    ResetCredits {
        provider: "codex".into(),
        supported: true,
        available,
        credits: expiries
            .iter()
            .enumerate()
            .map(|(i, e)| ResetCredit {
                id: format!("c{i}"),
                expires_at: *e,
            })
            .collect(),
    }
}

#[test]
fn hidden_without_credits() {
    assert_eq!(ResetPanelView::new(None, 0, false), None);
}

#[test]
fn count_only_when_no_expiry() {
    let c = credits(2, &[None, None]);
    let v = ResetPanelView::new(Some(&c), 1_000, false).expect("view");
    assert_eq!(v.value_text(), "2");
    assert!(v.can_spend());
}

#[test]
fn count_with_expiry() {
    let c = credits(1, &[Some(1_000 + 5 * 3600 + 20 * 60)]);
    let v = ResetPanelView::new(Some(&c), 1_000, false).expect("view");
    assert!(v.value_text().starts_with("1 · "), "{}", v.value_text());
    assert!(v.expiry.is_some());
}

#[test]
fn zero_available_cannot_spend_or_stay_armed() {
    let c = credits(0, &[]);
    let v = ResetPanelView::new(Some(&c), 0, true).expect("view");
    assert!(!v.can_spend());
    assert!(!v.armed);
}

#[test]
fn arm_confirm_cancel_transitions() {
    assert!(arm(false, 1));
    assert!(!arm(false, 0));
    assert_eq!(confirm(true, 1), (true, false));
    assert_eq!(confirm(false, 1), (false, false));
    assert_eq!(confirm(true, 0), (false, false));
    assert!(!cancel());
}
