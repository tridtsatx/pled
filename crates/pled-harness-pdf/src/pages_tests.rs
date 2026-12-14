use super::*;

#[test]
fn default_pages_caps_at_default_and_reports_next_page() {
    let sel = resolve_pages(None, 45, 20, 50).expect("default");
    assert_eq!(sel.pages, (1..=20).collect::<Vec<_>>());
    assert!(sel.truncated);
    assert_eq!(sel.next_page, Some(21));

    let small = resolve_pages(None, 3, 20, 50).expect("small");
    assert_eq!(small.pages, vec![1, 2, 3]);
    assert!(!small.truncated);
    assert_eq!(small.next_page, None);
}

#[test]
fn parses_ranges_singles_open_ended_and_dedupes() {
    let sel = resolve_pages(Some("1-3, 8, 2-4"), 10, 20, 50).expect("range");
    assert_eq!(sel.pages, vec![1, 2, 3, 4, 8]);
    assert!(!sel.truncated);
    assert_eq!(sel.next_page, Some(9));

    let open = resolve_pages(Some("8-"), 10, 20, 50).expect("open");
    assert_eq!(open.pages, vec![8, 9, 10]);
    assert!(!open.truncated);
    assert_eq!(open.next_page, None);

    // Partially past document end clamps cleanly.
    let clamped = resolve_pages(Some("9-20"), 10, 20, 50).expect("clamped");
    assert_eq!(clamped.pages, vec![9, 10]);
    assert_eq!(clamped.next_page, None);
}

#[test]
fn caps_explicit_large_ranges_and_sets_continuation() {
    let sel = resolve_pages(Some("1-100"), 100, 20, 6).expect("capped");
    assert_eq!(sel.pages, vec![1, 2, 3, 4, 5, 6]);
    assert!(sel.truncated);
    assert_eq!(sel.next_page, Some(7));
}

#[test]
fn rejects_invalid_specs() {
    for bad in ["0", "0-3", "5-2", "1,,3", "abc", "1-3-5", "-3", "11-15"] {
        let err = resolve_pages(Some(bad), 10, 20, 50).expect_err(bad);
        assert!(matches!(err, PdfError::InvalidPageSpec(_)), "{bad}: {err}");
    }
}

#[test]
fn formats_page_lists_compactly() {
    assert_eq!(format_page_list(&[1, 2, 3, 5, 7, 8]), "1-3,5,7-8");
    assert_eq!(format_page_list(&[4]), "4");
}

#[test]
fn parses_and_validates_image_ids() {
    assert_eq!(parse_image_id("p3#2").expect("id"), (3, 2));
    assert_eq!(parse_image_id(" P12#1 ").expect("id"), (12, 1));
    for bad in ["", "3#2", "p0#1", "p1#0", "p1", "p1#a", "p#1"] {
        assert!(
            matches!(parse_image_id(bad), Err(PdfError::InvalidImageId(_))),
            "{bad}"
        );
    }
}
