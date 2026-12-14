use lopdf::Document;

use super::*;
use crate::test_fixtures::images_with_dedupe_and_caption_pdf;

#[test]
fn indexes_images_counts_cross_page_repeats_and_decodes_both_raw_and_jpeg() {
    let pdf_bytes = images_with_dedupe_and_caption_pdf();
    let doc = Document::load_mem(&pdf_bytes).expect("load fixture");
    let indexed = index_document_images(&doc);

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
