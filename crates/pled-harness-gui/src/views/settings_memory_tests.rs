use std::path::Path;

use super::*;

#[test]
fn one_initial_request_per_project_and_a_fresh_request_after_reopening() {
    let a = Path::new("/project/a");
    let b = Path::new("/project/b");
    let mut state = MemoryPageState::default();
    assert!(state.should_request(a, None));
    assert!(!state.should_request(a, None));
    assert!(state.should_request(b, None));
    assert!(!state.should_request(b, None));
    assert!(state.should_request(a, None));
    let mut reopened = MemoryPageState::default();
    assert!(reopened.should_request(a, Some(a)));
    assert!(!reopened.should_request(a, Some(a)));
}

#[test]
fn a_mismatched_response_requests_again_without_repeating_on_unrelated_updates() {
    let a = Path::new("/project/a");
    let b = Path::new("/project/b");
    let mut state = MemoryPageState::default();
    assert!(state.should_request(a, None));
    assert!(state.should_request(a, Some(b)));
    assert!(!state.should_request(a, Some(b)));
    assert!(!state.should_request(a, Some(a)));
    assert!(state.should_request(a, Some(b)));
    assert!(!state.should_request(a, Some(b)));
}

#[test]
fn changing_project_with_old_status_does_not_duplicate_the_initial_request() {
    let a = Path::new("/project/a");
    let b = Path::new("/project/b");
    let mut state = MemoryPageState::default();
    assert!(state.should_request(a, Some(a)));
    assert!(state.should_request(b, Some(a)));
    assert!(!state.should_request(b, Some(a)));
    assert!(!state.should_request(b, Some(b)));
}
