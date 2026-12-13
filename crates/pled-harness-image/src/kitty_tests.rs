use super::*;

#[test]
fn placeholder_cells_round_trip_row_and_column() {
    for (row, col) in [(0, 0), (0, 1), (5, 99), (19, 70), (296, 296)] {
        let mut cell = String::new();
        push_placeholder(&mut cell, row, col);
        assert_eq!(cell.chars().count(), 3);
        assert_eq!(cell.chars().next(), Some(PLACEHOLDER));
        assert_eq!(parse_placeholder(&cell), Some((row, col)), "{row},{col}");
    }
}

#[test]
fn the_first_cells_use_the_kitty_table() {
    let mut cell = String::new();
    push_placeholder(&mut cell, 0, 2);
    assert_eq!(cell, "\u{10EEEE}\u{305}\u{30E}");
}

#[test]
fn a_placeholder_is_one_grapheme_one_column_wide() {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    let mut row = String::new();
    for col in 0..4 {
        push_placeholder(&mut row, 3, col);
    }
    let graphemes: Vec<&str> = row.graphemes(true).collect();
    assert_eq!(graphemes.len(), 4);
    assert!(graphemes.iter().all(|g| g.width() == 1), "{graphemes:?}");
}

#[test]
fn other_text_is_not_a_placeholder() {
    assert_eq!(parse_placeholder(" "), None);
    assert_eq!(parse_placeholder("\u{2580}"), None);
    assert_eq!(parse_placeholder("\u{10EEEE}"), None);
    assert_eq!(parse_placeholder("\u{10EEEE}a\u{305}"), None);
}

#[test]
fn the_id_rides_the_foreground_colour() {
    for id in [1, 0x2a, 0x01_0203, MAX_ID] {
        let (r, g, b) = id_rgb(id);
        assert_eq!(rgb_id(r, g, b), id);
    }
    assert_eq!(id_rgb(0x01_0203), (1, 2, 3));
}

#[test]
fn a_transmit_is_chunked_with_continuation_flags() {
    let png = vec![7u8; 9000]; // 12000 base64 bytes -> 3 chunks
    let esc = transmit(42, &png, 30, 8);
    let parts: Vec<&str> = esc.split("\x1b\\").filter(|p| !p.is_empty()).collect();
    assert_eq!(parts.len(), 3);
    assert!(parts[0].starts_with("\x1b_Ga=T,U=1,f=100,t=d,q=2,i=42,c=30,r=8,m=1;"));
    assert!(parts[1].starts_with("\x1b_Gm=1;"));
    assert!(parts[2].starts_with("\x1b_Gm=0;"));
    for part in &parts {
        let payload = part.split_once(';').map(|(_, p)| p).unwrap_or_default();
        assert!(payload.len() <= KITTY_MAX_CHUNK_BYTES);
        assert_eq!(payload.len() % 4, 0);
    }
}

#[test]
fn a_small_transmit_is_one_escape() {
    let esc = transmit(1, b"png", 2, 1);
    assert_eq!(
        esc,
        "\x1b_Ga=T,U=1,f=100,t=d,q=2,i=1,c=2,r=1,m=0;cG5n\x1b\\"
    );
    assert_eq!(delete(1), "\x1b_Ga=d,d=I,i=1,q=2\x1b\\");
}
