use std::collections::BTreeMap;

use lopdf::{Document, ObjectId};

use super::*;
use crate::test_fixtures::images_with_dedupe_and_caption_pdf;
use crate::test_fixtures::scan::{PageKind, nested_forms_pdf, pages_pdf};

fn load(bytes: &[u8]) -> (Document, BTreeMap<u32, ObjectId>) {
    let doc = Document::load_mem(bytes).expect("load fixture");
    let pages = doc.get_pages();
    (doc, pages)
}

fn ids_on(indexed: &DocumentImages, page: u32) -> Vec<String> {
    indexed.page_ids(page, 100)
}

#[test]
fn indexes_images_counts_cross_page_repeats_and_decodes_both_raw_and_jpeg() {
    let pdf_bytes = images_with_dedupe_and_caption_pdf();
    let (doc, pages) = load(&pdf_bytes);
    let indexed = index_document_images(&doc, &pages, &[1, 2, 3]).expect("index");

    assert_eq!(indexed.by_page.len(), 3);
    assert_eq!(indexed.by_page[&1].len(), 1);
    assert_eq!(indexed.by_page[&2].len(), 2);
    assert_eq!(indexed.by_page[&3].len(), 1);

    let logo = indexed.find(1, 1).expect("p1#1 logo");
    assert_eq!((logo.width, logo.height), (32, 16));
    assert_eq!(indexed.repeat_count(&logo.content_hash), 3);

    let diag = indexed.find(2, 2).expect("p2#2 diagram");
    assert_eq!((diag.width, diag.height), (64, 48));
    assert_eq!(indexed.repeat_count(&diag.content_hash), 1);

    let prepared_logo = extract_and_prepare(&doc, &pdf_bytes, logo).expect("decode logo");
    assert_eq!((prepared_logo.width, prepared_logo.height), (32, 16));
    assert!(!prepared_logo.decode_bytes().expect("b64").is_empty());

    let prepared_diag = extract_and_prepare(&doc, &pdf_bytes, diag).expect("decode diagram");
    assert_eq!((prepared_diag.width, prepared_diag.height), (64, 48));
    assert_eq!(prepared_diag.mime, "image/jpeg");
}

#[test]
fn only_selected_pages_are_indexed_and_ids_do_not_depend_on_the_selection() {
    let pdf_bytes = images_with_dedupe_and_caption_pdf();
    let (doc, pages) = load(&pdf_bytes);

    let only_two = index_document_images(&doc, &pages, &[2]).expect("page 2");
    assert_eq!(only_two.by_page.keys().copied().collect::<Vec<_>>(), [2]);
    assert_eq!(ids_on(&only_two, 2), ["p2#1", "p2#2"]);

    let two_and_three = index_document_images(&doc, &pages, &[3, 2, 2]).expect("pages 2-3");
    let all = index_document_images(&doc, &pages, &[1, 2, 3]).expect("all");
    for page in [2, 3] {
        assert_eq!(
            ids_on(&two_and_three, page),
            ids_on(&all, page),
            "page {page}"
        );
        assert_eq!(ids_on(&only_two, 2), ids_on(&all, 2));
    }
    // Same image, same hash, whichever pages are selected.
    assert_eq!(
        only_two.find(2, 2).map(|occ| occ.content_hash),
        all.find(2, 2).map(|occ| occ.content_hash)
    );
    // Pages outside the document are skipped, not an error.
    let none = index_document_images(&doc, &pages, &[9]).expect("missing page");
    assert!(none.by_page.is_empty());
}

#[test]
fn repeat_counts_are_defined_over_the_selected_pages() {
    let pdf_bytes = images_with_dedupe_and_caption_pdf();
    let (doc, pages) = load(&pdf_bytes);
    let logo_repeats = |selected: &[u32]| {
        let indexed = index_document_images(&doc, &pages, selected).expect("index");
        let page = selected[0];
        let logo = indexed.find(page, 1).expect("logo is the first image");
        indexed.repeat_count(&logo.content_hash)
    };
    assert_eq!(logo_repeats(&[1, 2, 3]), 3);
    assert_eq!(logo_repeats(&[2, 3]), 2);
    assert_eq!(logo_repeats(&[3]), 1);
}

#[test]
fn nested_forms_are_decompressed_once_and_their_images_found() {
    // 3 levels, fan-out 3: the leaf form draws its image 27 times, but every form
    // is parsed exactly once.
    let pdf_bytes = nested_forms_pdf(3, 3, true);
    let (doc, pages) = load(&pdf_bytes);
    let mut scanner = scan::Scanner::new(&doc, scan::MAX_SCAN_OPERATIONS);
    let images = scanner.scan_page(2, pages[&2]).expect("scan");
    assert_eq!(images.len(), 27);
    assert_eq!(images[0].id, "p2#1");
    assert_eq!(images[26].id, "p2#27");
    assert_eq!(scanner.decoded_form_count(), 4);
    // Scanning the page again reuses the cached forms.
    scanner.scan_page(2, pages[&2]).expect("rescan");
    assert_eq!(scanner.decoded_form_count(), 4);
}

#[test]
fn operation_budget_stops_a_form_explosion_with_a_clear_error() {
    let pdf_bytes = nested_forms_pdf(4, 3, false);
    let (doc, pages) = load(&pdf_bytes);

    let err = index_with_budget(&doc, &pages, &[2], 100).expect_err("over budget");
    let message = err.to_string();
    assert!(message.contains("page 2"), "{message}");
    assert!(message.contains("100-operation budget"), "{message}");

    index_with_budget(&doc, &pages, &[2], 100_000).expect("within budget");
    // The expensive page costs nothing when it is not selected.
    index_with_budget(&doc, &pages, &[1], 100).expect("page 1 only");
}

#[test]
fn full_page_background_fill_is_not_visual_content() {
    let pdf_bytes = pages_pdf(&[
        PageKind::BackgroundOnly,
        PageKind::BackgroundText("Text over a background"),
        PageKind::Scan,
        PageKind::Text("Plain text"),
    ]);
    let (doc, pages) = load(&pdf_bytes);
    let visual = |page: u32| page_has_visual_content(&doc, pages[&page]);
    assert!(!visual(1), "a background fill alone is a blank page");
    assert!(visual(2), "text over a background is content");
    assert!(visual(3));
    assert!(visual(4));
}
