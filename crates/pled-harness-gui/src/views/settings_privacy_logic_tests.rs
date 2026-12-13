use pled_harness_types::TelemetryStatus;

use super::*;

fn status(enabled: bool, id: Option<&str>, last_sent: Option<u64>) -> TelemetryStatus {
    TelemetryStatus {
        enabled,
        id: id.map(str::to_string),
        page_url: None,
        last_sent,
    }
}

#[test]
fn the_id_line_shows_the_id_or_why_there_is_none() {
    assert_eq!(id_line(&status(true, Some("abc"), None)), "abc");
    assert_eq!(id_line(&status(false, Some("abc"), None)), "abc");
    assert!(id_line(&status(false, None, None)).starts_with("None yet"));
    assert!(id_line(&status(true, None, None)).starts_with("Making"));
}

#[test]
fn the_last_report_line_follows_the_switch_and_the_clock() {
    assert_eq!(
        last_sent_line(&status(true, Some("a"), Some(1_000)), 1_000 + 3 * 3600),
        "Last report 3 h ago"
    );
    assert!(last_sent_line(&status(true, Some("a"), None), 0).starts_with("No report sent yet"));
    assert_eq!(
        last_sent_line(&status(false, None, None), 0),
        "Nothing is counted or sent"
    );
}

#[test]
fn actions_need_an_id() {
    assert!(has_id(&status(false, Some("a"), None)));
    assert!(!has_id(&status(true, None, None)));
}
