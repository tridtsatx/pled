use super::*;

#[test]
fn trim_lines_drops_expired_and_keeps_newest() {
    let mut lines = vec![
        StoredLine {
            received: 10,
            text: "old".into(),
        },
        StoredLine {
            received: RETENTION_SECS + 50,
            text: "fresh".into(),
        },
    ];
    trim_lines(&mut lines, RETENTION_SECS + 100);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "fresh");
}

#[test]
fn trim_lines_never_drops_newest_entry() {
    let mut lines = vec![StoredLine {
        received: 100,
        text: "x".repeat(16),
    }];
    trim_lines(&mut lines, 100);
    assert_eq!(lines.len(), 1);
}
