use std::time::{Duration, Instant};

use pled_harness_types::{Config, ToastLevel};

use super::*;
use crate::state::ClientState;

fn state() -> ClientState {
    ClientState::new(Config::default(), "test".into())
}

fn err(state: &mut ClientState, title: &str, now: Instant) {
    state.push_toast(ToastLevel::Error, title.into(), None, now);
}

#[test]
fn identical_toasts_collapse_into_one_with_a_count() {
    let mut s = state();
    let t0 = Instant::now();
    for _ in 0..3 {
        err(&mut s, "request timed out: list_models", t0);
    }
    assert_eq!(s.toasts.len(), 1);
    assert_eq!(s.toasts[0].count, 3);
    assert_eq!(s.toasts[0].count_label().as_deref(), Some("\u{d7}3"));
}

#[test]
fn a_repeat_refreshes_the_toast_and_moves_it_to_the_newest_slot() {
    let mut s = state();
    let t0 = Instant::now();
    err(&mut s, "a", t0);
    err(&mut s, "b", t0);
    let later = t0 + Duration::from_secs(4);
    err(&mut s, "a", later);
    let titles: Vec<_> = s.toasts.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["b", "a"]);
    assert_eq!(s.toasts[1].shown_at, later, "timer restarts");
    assert_eq!(s.toasts[0].count_label(), None);
}

#[test]
fn different_text_or_level_is_not_coalesced() {
    let mut s = state();
    let t0 = Instant::now();
    err(&mut s, "a", t0);
    s.push_toast(ToastLevel::Warn, "a".into(), None, t0);
    s.push_toast(ToastLevel::Error, "a".into(), Some("detail".into()), t0);
    assert_eq!(s.toasts.len(), 2, "cap of TOAST_MAX, three distinct kept 2");
    assert!(s.toasts.iter().all(|t| t.count == 1));
}

#[test]
fn an_expired_toast_does_not_absorb_a_new_one() {
    let mut s = state();
    let t0 = Instant::now();
    err(&mut s, "a", t0);
    err(&mut s, "a", t0 + Duration::from_secs(TOAST_TTL_SECS + 1));
    assert_eq!(s.toasts.len(), 2);
    assert_eq!(s.toasts[1].count, 1);
}

#[test]
fn info_and_success_expire_before_warn_and_error() {
    let mut s = state();
    let t0 = Instant::now();
    s.push_toast(ToastLevel::Success, "ok".into(), None, t0);
    s.push_toast(ToastLevel::Warn, "low mem".into(), None, t0);
    assert_eq!(
        s.next_toast_expiry(),
        Some(t0 + Duration::from_secs(TOAST_TTL_SECS))
    );
    assert!(!s.prune_expired_toasts(t0 + Duration::from_secs(TOAST_TTL_SECS - 1)));
    assert_eq!(s.toasts.len(), 2);

    assert!(s.prune_expired_toasts(t0 + Duration::from_secs(TOAST_TTL_SECS)));
    assert_eq!(s.toasts.len(), 1);
    assert_eq!(s.toasts[0].level, ToastLevel::Warn);
    assert_eq!(
        s.next_toast_expiry(),
        Some(t0 + Duration::from_secs(TOAST_ERROR_TTL_SECS))
    );
    assert!(!s.prune_expired_toasts(t0 + Duration::from_secs(TOAST_ERROR_TTL_SECS - 1)));
    assert!(s.prune_expired_toasts(t0 + Duration::from_secs(TOAST_ERROR_TTL_SECS)));
    assert!(s.toasts.is_empty());
    assert_eq!(s.next_toast_expiry(), None);
}

#[test]
fn in_flight_login_toast_never_auto_expires() {
    let mut s = state();
    let t0 = Instant::now();
    s.push_toast_inner(
        ToastLevel::Info,
        "signing in".into(),
        Some("waiting".into()),
        Some("openai".into()),
        t0,
    );
    assert_eq!(s.toasts[0].expires_at(), None);
    assert_eq!(s.next_toast_expiry(), None);
    assert!(!s.prune_expired_toasts(t0 + Duration::from_secs(3600)));
    assert_eq!(s.toasts.len(), 1);
}
