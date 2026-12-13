//! The message search's one slot never sticks: a refused or lost answer
//! still frees it, and so does a reconnect.

use std::path::PathBuf;

use pled_harness_types::{Config, QUERY_MAX_CHARS, Reply};

use super::{handle_reply, search_answer};
use crate::state::ClientState;

fn state() -> ClientState {
    ClientState::new(Config::default(), "0.1.0".into())
}

#[test]
fn memory_ignores_foreign_events_and_late_replies_after_switching_project() {
    use pled_harness_types::{Event, MemoryStatus};
    let mut state = state();
    let status = |cwd: &str, revision: u64| -> Box<MemoryStatus> {
        serde_json::from_value(serde_json::json!({
            "cwd": cwd, "embedder": "off", "revision": revision, "busy": false, "job_id": 0
        }))
        .unwrap()
    };
    state.cwd = "/a".into();
    handle_reply(
        Ok(Reply::MemoryStatus(status("/a", 1))),
        &mut state,
        None,
        &mut (),
    );
    assert_eq!(
        state.memory_status.as_ref().unwrap().cwd,
        PathBuf::from("/a")
    );
    state.cwd = "/b".into();
    let event = |state: &mut ClientState, cwd, revision| {
        crate::state::events::apply_event(
            state,
            1,
            Event::MemoryStatus(status(cwd, revision)),
            std::time::Instant::now(),
        );
    };
    event(&mut state, "/b", 3);
    event(&mut state, "/a", 4);
    handle_reply(
        Ok(Reply::MemoryStatus(status("/a", 5))),
        &mut state,
        None,
        &mut (),
    );
    // The start reply can arrive after the job's completion event.
    handle_reply(
        Ok(Reply::MemoryStatus(status("/b", 2))),
        &mut state,
        None,
        &mut (),
    );
    assert_eq!(state.memory_status, Some(status("/b", 3)));
}

/// (a) A query the daemon refuses (`Reply::Error`) or a transport failure
/// (`Err`) comes back as a failed `SessionSearch`, which frees the slot.
#[test]
fn a_refused_or_lost_search_answer_frees_the_slot() {
    let mut state = state();
    let search = &mut state.session_list.search;
    assert!(search.want("socket", None).is_some());

    let refused = search_answer(
        Ok(Reply::Error {
            message: "session search too long".into(),
        }),
        "socket".into(),
        None,
    );
    handle_reply(refused, &mut state, None, &mut ());
    let search = &mut state.session_list.search;
    assert_eq!(search.failed.as_deref(), Some("session search too long"));
    assert!(search.want("sockets", None).is_some(), "the slot is free");

    let lost = search_answer(
        Err(pled_harness_client::ClientError::Disconnected),
        "sockets".into(),
        None,
    );
    handle_reply(lost, &mut state, None, &mut ());
    let search = &mut state.session_list.search;
    assert_eq!(search.failed.as_deref(), Some("disconnected"));
    assert!(search.want("socket race", None).is_some());

    // Any other answer passes through untouched.
    let ok = search_answer(Ok(Reply::Ok), "x".into(), None);
    assert!(matches!(ok, Ok(Reply::Ok)));
}

/// (a) A query over the wire cap is never sent — it would only be refused.
#[test]
fn an_over_long_query_is_not_sent_and_says_why() {
    let mut state = state();
    let long = "a".repeat(QUERY_MAX_CHARS + 1);
    let search = &mut state.session_list.search;
    assert_eq!(search.want(&long, None), None);
    assert!(search.failed.is_some());
    assert_eq!(search.query(), long);
    // Shorter again: it searches.
    assert!(search.want("socket", None).is_some());
}

/// (b) A search lost in a reconnect does not hold the slot: the resync's
/// in-flight reset frees it, and the current query is asked again.
#[test]
fn a_reconnect_frees_the_slot_and_the_query_is_asked_again() {
    let mut state = state();
    state.session_list.asked(Some(PathBuf::from("/w")));
    assert!(state.session_list.search.want("socket", None).is_some());
    assert_eq!(state.session_list.search.want("socket", None), None);

    super::super::resync::clear_list_loading(&mut state);
    assert!(state.session_list.requested.is_none());
    assert_eq!(
        state.session_list.search.want("socket", None),
        Some(("socket".into(), None))
    );
}

/// `clear` while an answer is on its way keeps the marker: no second search
/// goes out beside it, and the late answer frees the slot.
#[test]
fn clearing_keeps_the_in_flight_marker_until_the_answer() {
    let mut state = state();
    let search = &mut state.session_list.search;
    assert!(search.want("socket", None).is_some());
    search.clear();
    assert_eq!(search.want("socket", None), None, "the first is still out");
    assert!(!search.apply("socket".into(), None, Vec::new(), None));
    assert!(search.want("socket", None).is_some());
}
