use super::*;

#[test]
fn whole_stream_in_one_window_is_the_last_page() {
    let cut = cut_page(b"a\nb\n", 0, 4);
    assert_eq!(
        cut,
        PageCut {
            start: 0,
            skip: 0,
            len: 4,
            next: None
        }
    );
}

#[test]
fn a_page_short_of_the_end_stops_after_the_last_line_break() {
    let cut = cut_page(b"one\ntwo\nthr", 0, 100);
    assert_eq!(cut.len, 8);
    assert_eq!(cut.next, Some(8));
}

#[test]
fn a_window_without_a_line_break_ends_on_a_character_boundary() {
    // "é" is two bytes; the window ends between them.
    let window = "aaaé".as_bytes();
    let cut = cut_page(&window[..4], 0, 100);
    assert_eq!(cut.len, 3);
    assert_eq!(cut.next, Some(3));
    assert!(std::str::from_utf8(&window[..cut.len]).is_ok());
}

#[test]
fn a_start_inside_a_character_moves_on_to_the_next_one() {
    let window = "éa".as_bytes();
    let cut = cut_page(&window[1..], 1, 3);
    assert_eq!(cut.skip, 1);
    assert_eq!(cut.start, 2);
    assert_eq!(cut.len, 1);
    assert_eq!(cut.next, None);
}

#[test]
fn an_offset_past_the_end_is_an_empty_last_page() {
    let cut = cut_page(&[], 50, 10);
    assert_eq!((cut.len, cut.next), (0, None));
}

#[test]
fn consecutive_pages_cover_the_stream_exactly_once() {
    let text = "héllo wörld\nsecond line ✓\nthird\n".repeat(40);
    let bytes = text.as_bytes();
    let total = bytes.len() as u64;
    let mut offset = 0u64;
    let mut rebuilt = Vec::new();
    loop {
        let from = offset as usize;
        let window = &bytes[from..bytes.len().min(from + 50)];
        let cut = cut_page(window, offset, total);
        rebuilt.extend_from_slice(&window[cut.skip..cut.skip + cut.len]);
        match cut.next {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(rebuilt, bytes);
}

#[test]
fn page_size_defaults_and_caps() {
    assert_eq!(page_size(0, 64, 256), 64);
    assert_eq!(page_size(10, 64, 256), 10);
    assert_eq!(page_size(9_999, 64, 256), 256);
}

#[test]
fn first_line_end_drops_the_partial_line_a_tail_window_starts_in() {
    assert_eq!(first_line_end(b"rtial\nwhole\n"), 6);
    assert_eq!(first_line_end(b"\nwhole\n"), 1);
    assert_eq!(first_line_end(b"one long line"), 0);
}

#[test]
fn the_first_bytes_of_the_stream_are_never_skipped() {
    // Not valid UTF-8, but it is what the command printed.
    let cut = cut_page(&[0x80, b'a'], 0, 2);
    assert_eq!((cut.skip, cut.len), (0, 2));
}
