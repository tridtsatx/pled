use super::*;

#[test]
fn a_pairing_sized_text_makes_a_square_code_with_finder_patterns() {
    let text = format!("pled://pair/1/{}", "A".repeat(140));
    let qr = QrMatrix::encode(&text).expect("fits");
    assert!(qr.size() >= 21 && qr.size() % 4 == 1, "{}", qr.size());
    // The three finder patterns: dark corners, a dark ring, a dark 3x3 centre.
    for (cx, cy) in [(0, 0), (qr.size() - 7, 0), (0, qr.size() - 7)] {
        assert!(qr.is_dark(cx, cy));
        assert!(qr.is_dark(cx + 3, cy + 3));
        assert!(!qr.is_dark(cx + 1, cy + 1));
    }
    assert!(!qr.is_dark(qr.size(), 0), "outside is light");
}

#[test]
fn text_beyond_a_code_is_refused() {
    assert!(QrMatrix::encode(&"x".repeat(5000)).is_none());
}

#[test]
fn the_terminal_rendering_has_a_quiet_zone_and_two_rows_per_line() {
    let qr = QrMatrix::encode("hello").unwrap();
    let lines = qr.half_block_lines();
    let total = qr.size() + 2 * QUIET_ZONE;
    assert_eq!(lines.len(), total.div_ceil(2));
    assert!(lines.iter().all(|line| line.chars().count() == total));
    // The quiet zone is light: lit cells all along the first line.
    assert!(lines[0].chars().all(|c| c == '\u{2588}'));
}
