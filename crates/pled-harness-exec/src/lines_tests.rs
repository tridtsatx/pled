use super::*;

#[test]
fn carriage_returns_end_lines_like_newlines() {
    let mut lines = ParseLines::default();
    assert_eq!(lines.push(b"10%\r20%\r30"), vec!["10%", "20%"]);
    assert_eq!(lines.push(b"%\r\nnext\n"), vec!["30%", "next"]);
    assert_eq!(lines.finish(), None);
}

#[test]
fn a_line_split_across_chunks_is_whole() {
    let mut lines = ParseLines::default();
    assert!(lines.push(b"  1.2G  4").is_empty());
    assert_eq!(lines.push(b"5%  12MB/s\r"), vec!["1.2G  45%  12MB/s"]);
}

#[test]
fn the_unterminated_tail_comes_out_at_the_end() {
    let mut lines = ParseLines::default();
    assert!(lines.push(b"last words").is_empty());
    assert_eq!(lines.finish().as_deref(), Some("last words"));
    assert_eq!(lines.finish(), None);
}

#[test]
fn an_endless_line_is_cut_not_held() {
    let mut lines = ParseLines::default();
    let out = lines.push(&vec![b'x'; MAX_LINE * 3 + 5]);
    assert_eq!(out.len(), 3);
    assert_eq!(lines.finish().map(|l| l.len()), Some(5));
}
