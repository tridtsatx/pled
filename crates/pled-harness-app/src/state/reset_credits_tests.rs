use std::time::{Duration, Instant};

use pled_harness_types::{Request, ResetCredits};

use super::*;
use crate::state::rate_limit_clock::RATE_LIMIT_STALE_AFTER;

fn list(provider: &str, available: u32) -> ResetCredits {
    ResetCredits {
        provider: provider.into(),
        supported: true,
        available,
        credits: Vec::new(),
    }
}

#[test]
fn a_list_is_kept_by_provider() {
    let mut state = ResetCreditsState::default();
    assert_eq!(state.get("openai"), None);
    state.note(list("openai", 2), Instant::now());
    state.note(list("openai", 1), Instant::now());
    assert_eq!(state.get("openai").map(|l| l.available), Some(1));
    assert_eq!(state.get("other"), None);
}

#[test]
fn the_table_is_capped_and_a_known_provider_never_evicts() {
    let mut state = ResetCreditsState::default();
    for i in 0..(MAX_RESET_CREDIT_PROVIDERS * 2) {
        state.note(list(&format!("p{i:02}"), 1), Instant::now());
    }
    assert_eq!(state.by_provider.len(), MAX_RESET_CREDIT_PROVIDERS);
    let kept = state.by_provider.keys().next().cloned().unwrap();
    state.note(list(&kept, 5), Instant::now());
    assert_eq!(state.by_provider.len(), MAX_RESET_CREDIT_PROVIDERS);
    assert_eq!(state.get(&kept).map(|l| l.available), Some(5));
}

#[test]
fn the_list_is_asked_for_once_and_again_only_when_stale() {
    let mut state = ResetCreditsState::default();
    let t0 = Instant::now();
    assert_eq!(
        state.refresh_request("openai", t0),
        Some(Request::ResetCredits {
            provider: "openai".into()
        })
    );
    assert_eq!(state.refresh_request("openai", t0), None, "already asked");

    state.note(list("openai", 1), t0);
    let later = t0 + RATE_LIMIT_STALE_AFTER - Duration::from_secs(1);
    assert_eq!(state.refresh_request("openai", later), None, "still fresh");
    let stale = t0 + RATE_LIMIT_STALE_AFTER;
    assert!(state.refresh_request("openai", stale).is_some());
}
