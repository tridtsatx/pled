use std::sync::{Arc, LazyLock};

use image::{ExtendedColorType, Rgb, RgbImage};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};
use serde_json::json;

use crate::builtin::read::ReadTool;
use crate::test_support::{StubToolHost, stub_ctx};
use crate::{Tool, ToolError};

fn init_image_store() {
    static DIR: LazyLock<tempfile::TempDir> =
        LazyLock::new(|| tempfile::tempdir().expect("tempdir"));
    pled_harness_image::store::init(DIR.path().to_path_buf());
}

fn encode_jpeg(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
    let img = RgbImage::from_pixel(w, h, Rgb(color));
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    enc.encode(img.as_raw(), w, h, ExtendedColorType::Rgb8)
        .expect("jpeg");
    out
}

fn sample_text_and_image_pdf() -> Vec<u8> {
    let mut pdf = Pdf::new();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2))
        .kids([Ref::new(10), Ref::new(11)])
        .count(2);
    pdf.type1_font(Ref::new(3)).base_font(Name(b"Helvetica"));
    pdf.type1_font(Ref::new(4))
        .base_font(Name(b"Helvetica-Bold"));

    let jpeg = encode_jpeg(48, 32, [40, 120, 200]);
    let mut img = pdf.image_xobject(Ref::new(5), &jpeg);
    img.filter(Filter::DctDecode);
    img.width(48);
    img.height(32);
    img.color_space().device_rgb();
    img.bits_per_component(8);
    img.finish();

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
            if i == 1 {
                res.x_objects().pair(Name(b"Im0"), Ref::new(5));
            }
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

        if i == 1 {
            c.save_state();
            c.transform([120.0, 0.0, 0.0, 80.0, 72.0, 560.0]);
            c.x_object(Name(b"Im0"));
            c.restore_state();

            c.begin_text();
            c.set_font(Name(b"F1"), 10.0);
            c.next_line(72.0, 540.0);
            c.show(Str(b"Figure 1: Sample embedded figure"));
            c.end_text();
        }
        pdf.stream(content_ref, &c.finish());
    }
    pdf.finish()
}

fn sample_scanned_pdf() -> Vec<u8> {
    let mut pdf = Pdf::new();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2)).kids([Ref::new(3)]).count(1);

    let jpeg = encode_jpeg(100, 140, [220, 215, 200]);
    let mut img = pdf.image_xobject(Ref::new(4), &jpeg);
    img.filter(Filter::DctDecode);
    img.width(100);
    img.height(140);
    img.color_space().device_rgb();
    img.bits_per_component(8);
    img.finish();

    let mut page = pdf.page(Ref::new(3));
    page.parent(Ref::new(2));
    page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
    page.contents(Ref::new(5));
    page.resources()
        .x_objects()
        .pair(Name(b"ImScan"), Ref::new(4));
    page.finish();

    let mut c = Content::new();
    c.save_state();
    c.transform([590.0, 0.0, 0.0, 770.0, 11.0, 11.0]);
    c.x_object(Name(b"ImScan"));
    c.restore_state();
    pdf.stream(Ref::new(5), &c.finish());
    pdf.finish()
}

fn setup_pdf(name: &str, bytes: &[u8], vision: bool) -> (tempfile::TempDir, crate::ToolCtx) {
    init_image_store();
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(name), bytes).expect("write pdf");
    let host = Arc::new(StubToolHost {
        supports_vision: vision,
        ..StubToolHost::default()
    });
    let mut ctx = stub_ctx(host);
    ctx.cwd = dir.path().to_path_buf();
    (dir, ctx)
}

#[tokio::test]
async fn read_pdf_defaults_to_markdown_with_image_placeholder_and_pages_selector() {
    let (_dir, ctx) = setup_pdf("report.pdf", &sample_text_and_image_pdf(), true);

    let out = ReadTool
        .call(json!({"path": "report.pdf"}), &ctx)
        .await
        .expect("read pdf");
    assert!(out.content.contains("<!-- Page 1 -->"), "{}", out.content);
    assert!(out.content.contains("<!-- Page 2 -->"), "{}", out.content);
    assert!(out.content.contains("Page One Heading"), "{}", out.content);
    assert!(out.content.contains("Page Two Heading"), "{}", out.content);
    assert!(
        out.content.contains("[image p1#1 48×32")
            && out.content.contains("Figure 1: Sample embedded figure"),
        "{}",
        out.content
    );
    assert!(out.images.is_empty());

    let page2 = ReadTool
        .call(json!({"path": "report.pdf", "pages": "2"}), &ctx)
        .await
        .expect("page 2");
    assert!(
        !page2.content.contains("Page One Heading"),
        "{}",
        page2.content
    );
    assert!(
        page2.content.contains("Page Two Heading"),
        "{}",
        page2.content
    );
}

#[tokio::test]
async fn read_pdf_images_and_render_modes_store_and_attach_images() {
    let (_dir, ctx) = setup_pdf("report.pdf", &sample_text_and_image_pdf(), true);

    let imgs = ReadTool
        .call(
            json!({"path": "report.pdf", "mode": "images", "images": ["p1#1"]}),
            &ctx,
        )
        .await
        .expect("images mode");
    assert_eq!(imgs.images.len(), 1);
    assert_eq!(
        (imgs.images[0].width, imgs.images[0].height),
        (Some(48), Some(32))
    );
    assert!(
        pled_harness_image::store::load(&imgs.images[0].hash).is_ok(),
        "image must be stored in content-addressed store"
    );

    let rendered = ReadTool
        .call(
            json!({"path": "report.pdf", "mode": "render", "pages": "1"}),
            &ctx,
        )
        .await
        .expect("render mode");
    assert_eq!(rendered.images.len(), 1);
    let w = rendered.images[0].width.expect("width");
    let h = rendered.images[0].height.expect("height");
    assert!(w > 0 && w <= pled_harness_image::prepare::MAX_LONG_SIDE);
    assert!(h > 0 && h <= pled_harness_image::prepare::MAX_LONG_SIDE);
}

#[tokio::test]
async fn scanned_pdf_auto_renders_for_vision_model_and_errors_for_non_vision_model() {
    let (_dir, vision_ctx) = setup_pdf("scan.pdf", &sample_scanned_pdf(), true);
    let out = ReadTool
        .call(json!({"path": "scan.pdf"}), &vision_ctx)
        .await
        .expect("vision scan");
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert!(out.content.contains("scanned page"), "{}", out.content);

    let (_dir2, non_vision_ctx) = setup_pdf("scan.pdf", &sample_scanned_pdf(), false);
    let err = ReadTool
        .call(json!({"path": "scan.pdf"}), &non_vision_ctx)
        .await
        .expect_err("non-vision scan should fail with hint");
    assert!(err.to_string().contains("vision"), "{err}");

    let render_err = ReadTool
        .call(
            json!({"path": "scan.pdf", "mode": "render"}),
            &non_vision_ctx,
        )
        .await
        .expect_err("non-vision render should fail with hint");
    assert!(
        render_err.to_string().contains("does not accept images"),
        "{render_err}"
    );
}

#[tokio::test]
async fn rejects_mismatched_text_and_pdf_parameters() {
    let (_dir, ctx) = setup_pdf("report.pdf", &sample_text_and_image_pdf(), true);
    std::fs::write(ctx.cwd.join("notes.txt"), "hello\n").expect("write txt");

    for bad in [
        json!({"path": "report.pdf", "offset": 1}),
        json!({"path": "report.pdf", "mode": "outline"}),
        json!({"path": "report.pdf", "images": ["p1#1"]}),
        json!({"path": "notes.txt", "pages": "1"}),
        json!({"path": "notes.txt", "mode": "markdown"}),
    ] {
        let err = ReadTool.call(bad.clone(), &ctx).await.expect_err("invalid");
        assert!(
            matches!(err, ToolError::InvalidInput(_)),
            "{bad}: expected InvalidInput, got {err:?}"
        );
    }
}
