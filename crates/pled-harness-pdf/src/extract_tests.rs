use crate::limits::{MAX_RENDER_LONG_SIDE, WorkerLimits};
use crate::protocol::{WorkerMode, WorkerRequest, WorkerResponse};
use crate::test_fixtures::{
    images_with_dedupe_and_caption_pdf, mixed_text_and_scan_pdf, multi_page_text_pdf,
    scanned_only_pdf, text_with_headings_pdf,
};

use super::process_request_in_process;

fn write_temp_pdf(bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sample.pdf");
    std::fs::write(&path, bytes).expect("write pdf");
    (dir, path)
}

#[test]
fn extracts_markdown_with_headings_and_page_markers() {
    let (_dir, path) = write_temp_pdf(&text_with_headings_pdf());
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) = process_request_in_process(&req).expect("markdown") else {
        panic!("expected markdown response");
    };
    assert_eq!(res.total_pages, 3);
    assert_eq!(res.shown_pages, vec![1, 2, 3]);
    assert!(res.scanned_pages.is_empty());
    assert!(res.markdown.contains("<!-- Page 1 -->"), "{}", res.markdown);
    assert!(res.markdown.contains("<!-- Page 2 -->"), "{}", res.markdown);
    assert!(res.markdown.contains("<!-- Page 3 -->"), "{}", res.markdown);
    assert!(
        res.markdown.contains("# Architecture Overview"),
        "expected heading markdown:\n{}",
        res.markdown
    );
    assert!(res.markdown.contains("isolated daemon"), "{}", res.markdown);
}

#[test]
fn respects_page_ranges() {
    let (_dir, path) = write_temp_pdf(&text_with_headings_pdf());
    let req = WorkerRequest {
        path: path.clone(),
        mode: WorkerMode::Markdown,
        pages: Some("2-3".to_string()),
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) = process_request_in_process(&req).expect("markdown") else {
        panic!("expected markdown");
    };
    assert_eq!(res.shown_pages, vec![2, 3]);
    assert!(!res.markdown.contains("Architecture Overview"));
    assert!(res.markdown.contains("Isolation Model"));
    assert!(res.markdown.contains("Final Notes"));

    let single = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: Some("2".to_string()),
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(single_res) =
        process_request_in_process(&single).expect("single page")
    else {
        panic!("expected markdown");
    };
    assert_eq!(single_res.shown_pages, vec![2]);
    assert!(
        single_res.markdown.contains("Isolation Model"),
        "single page 2 markdown:\n{}",
        single_res.markdown
    );

    // Also test a 2-page PDF where page 1 has an image and page 2 has 2 short text lines.
    let (_dir2, path2) = write_temp_pdf(&images_with_dedupe_and_caption_pdf());
    let p2 = WorkerRequest {
        path: path2,
        mode: WorkerMode::Markdown,
        pages: Some("3".to_string()),
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(p2_res) = process_request_in_process(&p2).expect("page 3") else {
        panic!("expected markdown");
    };
    assert!(
        p2_res
            .markdown
            .contains("Conclusion lists operational limits"),
        "page 3 markdown:\n{}",
        p2_res.markdown
    );
}

#[test]
fn short_two_line_second_page_extracts_as_text() {
    use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
    let mut pdf = Pdf::new();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2))
        .kids([Ref::new(10), Ref::new(11)])
        .count(2);
    pdf.type1_font(Ref::new(3)).base_font(Name(b"Helvetica"));
    pdf.type1_font(Ref::new(4))
        .base_font(Name(b"Helvetica-Bold"));

    for (i, page_ref, content_ref, title) in [
        (1, Ref::new(10), Ref::new(20), "Page One Heading"),
        (2, Ref::new(11), Ref::new(21), "Page Two Heading"),
    ] {
        let mut page = pdf.page(page_ref);
        page.parent(Ref::new(2));
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
        page.contents(content_ref);
        {
            let mut res = page.resources();
            let mut fonts = res.fonts();
            fonts.pair(Name(b"F1"), Ref::new(3));
            fonts.pair(Name(b"F2"), Ref::new(4));
            fonts.finish();
        }
        page.finish();

        let mut c = Content::new();
        c.begin_text();
        c.set_font(Name(b"F2"), 20.0);
        c.next_line(72.0, 720.0);
        c.show(Str(title.as_bytes()));
        c.end_text();

        c.begin_text();
        c.set_font(Name(b"F1"), 11.0);
        c.next_line(72.0, 680.0);
        c.show(Str(format!("Body text for page {i}.").as_bytes()));
        c.end_text();
        pdf.stream(content_ref, &c.finish());
    }
    let bytes = pdf.finish();
    let (_dir, path) = write_temp_pdf(&bytes);
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: Some("2".to_string()),
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) = process_request_in_process(&req).expect("ok") else {
        panic!("expected markdown");
    };
    assert_eq!(res.shown_pages, vec![2]);
    assert!(res.scanned_pages.is_empty(), "{:?}", res.scanned_pages);
    assert!(
        res.markdown.contains("Page Two Heading"),
        "markdown:\n{}",
        res.markdown
    );
}

#[test]
fn emits_image_placeholders_captions_and_dedupes_repeated_logos() {
    let (_dir, path) = write_temp_pdf(&images_with_dedupe_and_caption_pdf());
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) = process_request_in_process(&req).expect("markdown") else {
        panic!("expected markdown");
    };
    assert_eq!(res.listed_images, 2, "{}", res.markdown);
    assert!(
        res.markdown
            .contains("[image p1#1 32×16, repeats on 3 pages]"),
        "expected deduped logo placeholder:\n{}",
        res.markdown
    );
    assert!(
        !res.markdown.contains("[image p2#1") && !res.markdown.contains("[image p3#1"),
        "repeated logo must only be listed once:\n{}",
        res.markdown
    );
    assert!(
        res.markdown.contains("[image p2#2 64×48")
            && res
                .markdown
                .contains("caption: Figure 1: System architecture"),
        "expected captioned diagram placeholder:\n{}",
        res.markdown
    );
}

#[test]
fn scanned_page_auto_renders_when_vision_enabled_and_skips_render_without_vision() {
    let (_dir, path) = write_temp_pdf(&scanned_only_pdf());

    let vision_req = WorkerRequest {
        path: path.clone(),
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) = process_request_in_process(&vision_req).expect("vision")
    else {
        panic!("expected markdown");
    };
    assert_eq!(res.scanned_pages, vec![1]);
    assert_eq!(res.rendered_scanned_pages.len(), 1);
    let img = &res.rendered_scanned_pages[0];
    assert!(img.width <= MAX_RENDER_LONG_SIDE && img.height <= MAX_RENDER_LONG_SIDE);
    assert!(img.width > 0 && img.height > 0);

    let no_vision_req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: false,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) =
        process_request_in_process(&no_vision_req).expect("no vision")
    else {
        panic!("expected markdown");
    };
    assert_eq!(res.scanned_pages, vec![1]);
    assert!(res.rendered_scanned_pages.is_empty());
}

#[test]
fn mixed_pdf_extracts_text_page_and_renders_scanned_page() {
    let (_dir, path) = write_temp_pdf(&mixed_text_and_scan_pdf());
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Markdown(res) = process_request_in_process(&req).expect("mixed") else {
        panic!("expected markdown");
    };
    assert_eq!(res.shown_pages, vec![1, 2]);
    assert!(
        res.markdown
            .contains("Page one contains real selectable text.")
    );
    assert_eq!(res.scanned_pages, vec![2]);
    assert_eq!(res.rendered_scanned_pages.len(), 1);
    assert_eq!(res.rendered_scanned_pages[0].page, 2);
}

#[test]
fn images_mode_extracts_requested_embedded_images_and_errors_on_unknown_id() {
    let (_dir, path) = write_temp_pdf(&images_with_dedupe_and_caption_pdf());
    let req = WorkerRequest {
        path: path.clone(),
        mode: WorkerMode::Images,
        pages: None,
        images: vec!["p2#2".to_string(), "p1#1".to_string()],
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let WorkerResponse::Images(res) = process_request_in_process(&req).expect("images") else {
        panic!("expected images");
    };
    assert_eq!(res.images.len(), 2);
    assert_eq!(res.images[0].label, "p2#2");
    assert_eq!((res.images[0].width, res.images[0].height), (64, 48));
    assert_eq!(res.images[1].label, "p1#1");
    assert_eq!((res.images[1].width, res.images[1].height), (32, 16));

    let missing = WorkerRequest {
        path,
        mode: WorkerMode::Images,
        pages: None,
        images: vec!["p9#1".to_string()],
        render_scanned: true,
        limits: WorkerLimits::default(),
        fault: None,
    };
    let err = process_request_in_process(&missing).expect_err("missing id");
    assert!(err.to_string().contains("p9#1"), "{err}");
    assert!(err.to_string().contains("page 9 does not exist"), "{err}");
    assert!(err.to_string().contains("3 pages"), "{err}");

    let missing_index = WorkerRequest {
        images: vec!["p2#9".to_string()],
        ..missing
    };
    let err = process_request_in_process(&missing_index).expect_err("missing index");
    assert!(err.to_string().contains("p2#9"), "{err}");
    assert!(err.to_string().contains("p2#1, p2#2"), "{err}");
}

#[test]
fn render_mode_rasterizes_pages_within_caps() {
    let (_dir, path) = write_temp_pdf(&multi_page_text_pdf(10, 4));
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Render,
        pages: Some("1-10".to_string()),
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits {
            max_render_pages: 3,
            ..WorkerLimits::default()
        },
        fault: None,
    };
    let WorkerResponse::Render(res) = process_request_in_process(&req).expect("render") else {
        panic!("expected render");
    };
    assert_eq!(res.total_pages, 10);
    assert_eq!(res.pages.len(), 3);
    assert!(res.truncated_pages);
    assert_eq!(res.next_page, Some(4));
    for page in &res.pages {
        assert!(page.width <= MAX_RENDER_LONG_SIDE && page.height <= MAX_RENDER_LONG_SIDE);
        assert!(!page.decode_bytes().expect("b64").is_empty());
    }
}

#[test]
fn enforces_markdown_byte_cap_and_returns_continuation() {
    let (_dir, path) = write_temp_pdf(&multi_page_text_pdf(5, 25));
    let req = WorkerRequest {
        path,
        mode: WorkerMode::Markdown,
        pages: None,
        images: Vec::new(),
        render_scanned: true,
        limits: WorkerLimits {
            max_markdown_bytes: 900,
            ..WorkerLimits::default()
        },
        fault: None,
    };
    let WorkerResponse::Markdown(res) = process_request_in_process(&req).expect("capped") else {
        panic!("expected markdown");
    };
    assert!(res.truncated_bytes);
    assert!(
        res.markdown.len() <= 900,
        "markdown len {} exceeded 900",
        res.markdown.len()
    );
    assert!(res.next_page.is_some());
}
