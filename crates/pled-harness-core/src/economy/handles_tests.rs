use std::sync::Arc;

use pled_harness_types::{CallId, Message};

use super::*;

#[test]
fn the_handle_is_read_from_the_last_line_only() {
    assert_eq!(handle_of("out\n[pled #c17] ctx 84K/1M"), Some(17));
    assert_eq!(handle_of("[pled #c3]"), Some(3));
    assert_eq!(
        handle_of("a file quoting [pled #c5] inside\nlast line"),
        None
    );
    assert_eq!(handle_of("out\n[pled #c17x] nope"), None);
}

#[test]
fn specs_accept_single_handles_and_ranges() {
    assert_eq!(parse_spec("c17"), Some(17..=17));
    assert_eq!(parse_spec("#c17"), Some(17..=17));
    assert_eq!(parse_spec("c09-c14"), Some(9..=14));
    assert_eq!(parse_spec("c9..c14"), Some(9..=14));
    assert_eq!(parse_spec("c14-c9"), None);
    assert_eq!(parse_spec("17"), None);
}

#[test]
fn next_handle_follows_the_highest_in_history() {
    let msgs = vec![
        Arc::new(Message::tool_result(
            CallId::new("a"),
            "x\n[pled #c4] ctx",
            false,
        )),
        Arc::new(Message::tool_result(CallId::new("b"), "no tag", false)),
        Arc::new(Message::tool_result(
            CallId::new("c"),
            "y\n[pled #c9]",
            false,
        )),
    ];
    assert_eq!(next_after(&msgs), 10);
    let tags: Vec<u32> = tagged(&msgs).map(|(h, _)| h).collect();
    assert_eq!(tags, vec![4, 9]);
    assert_eq!(next_after(&[]), 1);
}
