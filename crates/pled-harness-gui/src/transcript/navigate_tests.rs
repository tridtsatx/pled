use super::super::model::TimelineKey;
use super::*;

fn user(cell: u64, turn: usize, text: &str) -> TimelineEntry {
    TimelineEntry::new(
        TimelineKey::User(cell),
        1,
        TimelineEntryKind::User {
            cell_id: cell,
            turn_number: turn,
            text: text.to_owned(),
            ts_ms: 0,
            images: Vec::new(),
            files: Vec::new(),
        },
    )
}

fn reply(cell: u64, text: &str) -> TimelineEntry {
    TimelineEntry::new(
        TimelineKey::Assistant(cell),
        1,
        TimelineEntryKind::Assistant {
            cell_id: cell,
            text: text.to_owned(),
            complete: true,
            ts_ms: 0,
        },
    )
}

fn timeline() -> Vec<TimelineEntry> {
    vec![
        user(1, 1, "fix the Parser"),
        reply(2, "the parser is fixed"),
        user(3, 2, "now the lexer"),
        reply(4, "done: lexer"),
        user(5, 3, "thanks"),
        reply(6, "   "),
    ]
}

#[test]
fn find_matches_case_insensitively_and_only_in_prose() {
    let entries = timeline();
    assert_eq!(find_hits(&entries, "parser"), vec![0, 1]);
    assert_eq!(find_hits(&entries, "lexer"), vec![2, 3]);
    assert!(find_hits(&entries, "").is_empty());
    assert!(find_hits(&entries, "absent").is_empty());
}

#[test]
fn stepping_wraps_and_starts_from_the_top_of_the_view() {
    let hits = [0, 2, 5];
    assert_eq!(
        step_hit(&hits, None, 1, 1),
        Some(2),
        "first at or after the top"
    );
    assert_eq!(step_hit(&hits, None, 3, -1), Some(2), "last before the top");
    assert_eq!(step_hit(&hits, Some(5), 0, 1), Some(0), "wraps forward");
    assert_eq!(step_hit(&hits, Some(0), 0, -1), Some(5), "wraps back");
    assert_eq!(
        step_hit(&hits, None, 9, 1),
        Some(0),
        "nothing after: wrap to the first"
    );
    assert_eq!(step_hit(&[], None, 0, 1), None);
}

#[test]
fn own_messages_skip_replies_and_neighbours_exclude_the_current_one() {
    let entries = timeline();
    let own = own_messages(&entries);
    assert_eq!(
        own.iter().map(|(ix, ..)| *ix).collect::<Vec<_>>(),
        [0, 2, 4]
    );
    assert_eq!(own[1], (2, 2, "now the lexer"));
    let ixs = [0, 2, 4];
    assert_eq!(neighbour_message(&ixs, 2, true), Some(4));
    assert_eq!(neighbour_message(&ixs, 2, false), Some(0));
    assert_eq!(neighbour_message(&ixs, 4, true), None);
    assert_eq!(neighbour_message(&ixs, 0, false), None);
    assert_eq!(
        neighbour_message(&ixs, 3, false),
        Some(2),
        "from between messages"
    );
}

#[test]
fn the_last_reply_is_the_newest_non_blank_one() {
    assert_eq!(last_reply(&timeline()), Some("done: lexer"));
    assert_eq!(last_reply(&[user(1, 1, "hi")]), None);
}
