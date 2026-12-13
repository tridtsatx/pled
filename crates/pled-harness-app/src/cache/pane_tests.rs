use super::*;
use crate::cache::{ListKind, Lists};

fn health(freshness: Freshness, in_flight: bool, failure: Option<&str>) -> ListHealth {
    ListHealth {
        freshness,
        in_flight,
        failure: failure.map(str::to_string),
    }
}

#[test]
fn rows_win_over_everything() {
    let failing = health(Freshness::Empty, true, Some("boom"));
    assert_eq!(list_pane(5, 2, &failing), ListPane::Rows);
}

#[test]
fn items_hidden_by_the_filter_are_no_match() {
    let h = health(Freshness::Fresh, false, None);
    assert_eq!(list_pane(5, 0, &h), ListPane::NoMatch);
}

#[test]
fn a_list_that_did_not_arrive_is_never_no_match() {
    // Nothing requested yet, request out, or only a stale disk copy missing.
    assert_eq!(
        list_pane(0, 0, &health(Freshness::Empty, false, None)),
        ListPane::Loading
    );
    assert_eq!(
        list_pane(0, 0, &health(Freshness::Empty, true, None)),
        ListPane::Loading
    );
    // A retry in flight shows loading, not the previous failure.
    assert_eq!(
        list_pane(0, 0, &health(Freshness::Empty, true, Some("timed out"))),
        ListPane::Loading
    );
}

#[test]
fn a_failed_request_with_nothing_known_is_failed_with_the_reason() {
    assert_eq!(
        list_pane(0, 0, &health(Freshness::Empty, false, Some("timed out"))),
        ListPane::Failed {
            reason: "timed out".into()
        }
    );
}

#[test]
fn only_an_answered_empty_list_is_empty() {
    assert_eq!(
        list_pane(0, 0, &health(Freshness::Fresh, false, None)),
        ListPane::Empty
    );
}

#[test]
fn on_failed_records_the_reason_and_a_good_reply_clears_it() {
    let mut lists = Lists::default();
    lists.mark_sent(ListKind::Models);
    lists.on_reply(ListKind::Models, false);
    lists.on_failed(ListKind::Models, "no reply".into());
    assert!(!lists.models.in_flight);
    assert_eq!(lists.models.failure.as_deref(), Some("no reply"));
    assert_eq!(
        list_pane(0, 0, &lists.models),
        ListPane::Failed {
            reason: "no reply".into()
        }
    );
    lists.on_reply(ListKind::Models, true);
    assert_eq!(lists.models.failure, None);
    assert_eq!(list_pane(0, 0, &lists.models), ListPane::Empty);
}
