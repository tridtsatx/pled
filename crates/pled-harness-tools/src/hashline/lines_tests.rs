use super::*;

#[test]
fn crlf_line_text_has_no_cr() {
    let content = "one\r\ntwo\r\n";
    let lines = split_lines(content);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].text, "one");
    assert_eq!(lines[1].eol, "\r\n");
}

/// A pasted display row of a CRLF file still names its line: `\r` is the
/// terminator, never part of the text the anchor hashes.
#[test]
fn a_pasted_crlf_row_still_parses() {
    let content = "one\r\ntwo\r\n";
    let row = super::super::annotated_line(2, content.lines().nth(1).unwrap());
    assert_eq!(
        super::super::Anchor::parse(&format!("{row}\r\n")).unwrap(),
        super::super::Anchor::for_line(2, "two")
    );
}
