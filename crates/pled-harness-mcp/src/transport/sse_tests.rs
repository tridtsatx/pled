use super::*;

#[test]
fn parse_single_event() {
    let raw = "event: message\ndata: {\"test\": 123}\n\n";
    let events = parse_sse_events(raw);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event.as_deref(), Some("message"));
    assert_eq!(events[0].data, "{\"test\": 123}");
}

#[test]
fn parse_multi_line_data() {
    let raw = "data: line 1\r\ndata: line 2\r\n\r\n";
    let events = parse_sse_events(raw);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "line 1\nline 2");
}

#[test]
fn parse_without_trailing_newline() {
    let raw = "data: {\"result\": 42}";
    let events = parse_sse_events(raw);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "{\"result\": 42}");
}

#[test]
fn parse_comments_ignored() {
    let raw = ": ping\n\ndata: hello\n\n";
    let events = parse_sse_events(raw);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "hello");
}
