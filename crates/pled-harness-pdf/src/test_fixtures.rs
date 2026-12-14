//! Deterministic tiny PDF fixture builders using `pdf-writer` (all under a few KB).

use image::{ExtendedColorType, Rgb, RgbImage};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};

#[path = "test_fixtures_scan.rs"]
pub mod scan;

fn encode_jpeg(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
    let mut img = RgbImage::from_pixel(w, h, Rgb(color));
    // Add a stripe so the JPEG isn't completely uniform.
    for x in 0..w {
        img.put_pixel(x, h / 2, Rgb([255 - color[0], color[1], 255 - color[2]]));
    }
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    enc.encode(img.as_raw(), w, h, ExtendedColorType::Rgb8)
        .expect("encode jpeg");
    out
}

fn raw_rgb_bytes(w: u32, h: u32, color: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            if (x + y) % 5 == 0 {
                out.extend_from_slice(&[255 - color[0], color[1], color[2]]);
            } else {
                out.extend_from_slice(&color);
            }
        }
    }
    out
}

/// 3-page text PDF with headings (22pt bold), body paragraphs (11pt), and list items.
pub fn text_with_headings_pdf() -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let font_regular = Ref::new(3);
    let font_bold = Ref::new(4);

    let page_ids = [Ref::new(10), Ref::new(11), Ref::new(12)];
    let content_ids = [Ref::new(20), Ref::new(21), Ref::new(22)];

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids(page_ids).count(3);
    pdf.type1_font(font_regular).base_font(Name(b"Helvetica"));
    pdf.type1_font(font_bold).base_font(Name(b"Helvetica-Bold"));

    let page_specs: [(&str, &[&str]); 3] = [
        (
            "Architecture Overview",
            &[
                "Pled Harness runs tool calls inside an isolated daemon.",
                "- First bullet item describing tokens",
                "- Second bullet item describing memory caps",
            ],
        ),
        (
            "Isolation Model",
            &[
                "Untrusted PDF documents execute in a sandboxed child worker.",
                "The parent enforces a wall-clock timeout and memory cap.",
            ],
        ),
        (
            "Final Notes",
            &[
                "Page three verifies multi-page range selection.",
                "Every element entering model context is strictly bounded.",
            ],
        ),
    ];

    for (i, (heading, lines)) in page_specs.iter().enumerate() {
        let mut page = pdf.page(page_ids[i]);
        page.parent(pages_id);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
        page.contents(content_ids[i]);
        {
            let mut resources = page.resources();
            let mut fonts = resources.fonts();
            fonts.pair(Name(b"F1"), font_regular);
            fonts.pair(Name(b"F2"), font_bold);
        }
        page.finish();

        let mut content = Content::new();
        content.begin_text();
        content.set_font(Name(b"F2"), 22.0);
        content.next_line(72.0, 720.0);
        content.show(Str(heading.as_bytes()));
        content.end_text();

        let mut y = 670.0;
        for line in *lines {
            content.begin_text();
            content.set_font(Name(b"F1"), 11.0);
            content.next_line(72.0, y);
            content.show(Str(line.as_bytes()));
            content.end_text();
            y -= 20.0;
        }
        pdf.stream(content_ids[i], &content.finish());
    }

    pdf.finish()
}

/// 3-page PDF with:
/// - a repeated logo (32×16 uncompressed RGB) on pages 1, 2, and 3;
/// - a unique diagram (64×48 JPEG) on page 2 with caption "Figure 1: System architecture".
pub fn images_with_dedupe_and_caption_pdf() -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let font_id = Ref::new(3);
    let logo_id = Ref::new(4);
    let diagram_id = Ref::new(5);

    let page_ids = [Ref::new(10), Ref::new(11), Ref::new(12)];
    let content_ids = [Ref::new(20), Ref::new(21), Ref::new(22)];

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids(page_ids).count(3);
    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));

    let logo_bytes = raw_rgb_bytes(32, 16, [20, 90, 200]);
    let mut logo = pdf.image_xobject(logo_id, &logo_bytes);
    logo.width(32);
    logo.height(16);
    logo.color_space().device_rgb();
    logo.bits_per_component(8);
    logo.finish();

    let diagram_jpeg = encode_jpeg(64, 48, [180, 50, 40]);
    let mut diagram = pdf.image_xobject(diagram_id, &diagram_jpeg);
    diagram.filter(Filter::DctDecode);
    diagram.width(64);
    diagram.height(48);
    diagram.color_space().device_rgb();
    diagram.bits_per_component(8);
    diagram.finish();

    for i in 0..3 {
        let mut page = pdf.page(page_ids[i]);
        page.parent(pages_id);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
        page.contents(content_ids[i]);
        {
            let mut resources = page.resources();
            resources.fonts().pair(Name(b"F1"), font_id);
            let mut xobjs = resources.x_objects();
            xobjs.pair(Name(b"ImLogo"), logo_id);
            if i == 1 {
                xobjs.pair(Name(b"ImDiag"), diagram_id);
            }
        }
        page.finish();

        let mut content = Content::new();
        // Top header logo on every page
        content.save_state();
        content.transform([32.0, 0.0, 0.0, 16.0, 72.0, 740.0]);
        content.x_object(Name(b"ImLogo"));
        content.restore_state();

        let bodies = [
            "Introduction summarizes the quarterly architecture review.",
            "System components communicate across bounded IPC channels.",
            "Conclusion lists operational limits and verification steps.",
        ];
        content.begin_text();
        content.set_font(Name(b"F1"), 11.0);
        content.next_line(72.0, 680.0);
        content.show(Str(bodies[i].as_bytes()));
        content.end_text();

        if i == 1 {
            // Diagram on page 2 with a Figure caption immediately below it
            content.save_state();
            content.transform([200.0, 0.0, 0.0, 150.0, 72.0, 460.0]);
            content.x_object(Name(b"ImDiag"));
            content.restore_state();

            content.begin_text();
            content.set_font(Name(b"F1"), 10.0);
            content.next_line(72.0, 440.0);
            content.show(Str(b"Figure 1: System architecture overview"));
            content.end_text();
        }

        pdf.stream(content_ids[i], &content.finish());
    }

    pdf.finish()
}

/// 1-page scanned PDF: full-page raster image with zero text operators.
pub fn scanned_only_pdf() -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let page_id = Ref::new(3);
    let image_id = Ref::new(4);
    let content_id = Ref::new(5);

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids([page_id]).count(1);

    let scan_jpeg = encode_jpeg(120, 160, [230, 225, 210]);
    let mut img = pdf.image_xobject(image_id, &scan_jpeg);
    img.filter(Filter::DctDecode);
    img.width(120);
    img.height(160);
    img.color_space().device_rgb();
    img.bits_per_component(8);
    img.finish();

    let mut page = pdf.page(page_id);
    page.parent(pages_id);
    page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
    page.contents(content_id);
    page.resources().x_objects().pair(Name(b"ImScan"), image_id);
    page.finish();

    let mut content = Content::new();
    content.save_state();
    content.transform([590.0, 0.0, 0.0, 770.0, 11.0, 11.0]);
    content.x_object(Name(b"ImScan"));
    content.restore_state();
    pdf.stream(content_id, &content.finish());

    pdf.finish()
}

/// 2-page mixed PDF: page 1 has extractable text, page 2 is a full-page scan.
pub fn mixed_text_and_scan_pdf() -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let font_id = Ref::new(3);
    let scan_id = Ref::new(4);
    let page1_id = Ref::new(10);
    let page2_id = Ref::new(11);
    let content1_id = Ref::new(20);
    let content2_id = Ref::new(21);

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids([page1_id, page2_id]).count(2);
    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));

    let scan_jpeg = encode_jpeg(120, 160, [215, 220, 230]);
    let mut img = pdf.image_xobject(scan_id, &scan_jpeg);
    img.filter(Filter::DctDecode);
    img.width(120);
    img.height(160);
    img.color_space().device_rgb();
    img.bits_per_component(8);
    img.finish();

    let mut p1 = pdf.page(page1_id);
    p1.parent(pages_id);
    p1.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
    p1.contents(content1_id);
    p1.resources().fonts().pair(Name(b"F1"), font_id);
    p1.finish();

    let mut c1 = Content::new();
    c1.begin_text();
    c1.set_font(Name(b"F1"), 12.0);
    c1.next_line(72.0, 700.0);
    c1.show(Str(b"Page one contains real selectable text."));
    c1.end_text();
    pdf.stream(content1_id, &c1.finish());

    let mut p2 = pdf.page(page2_id);
    p2.parent(pages_id);
    p2.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
    p2.contents(content2_id);
    p2.resources().x_objects().pair(Name(b"ImScan"), scan_id);
    p2.finish();

    let mut c2 = Content::new();
    c2.save_state();
    c2.transform([590.0, 0.0, 0.0, 770.0, 11.0, 11.0]);
    c2.x_object(Name(b"ImScan"));
    c2.restore_state();
    pdf.stream(content2_id, &c2.finish());

    pdf.finish()
}

/// Multi-page PDF with enough text per page to trigger markdown byte / page caps.
pub fn multi_page_text_pdf(page_count: u32, lines_per_page: usize) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let font_id = Ref::new(3);

    let mut page_ids = Vec::with_capacity(page_count as usize);
    let mut content_ids = Vec::with_capacity(page_count as usize);
    for i in 0..page_count {
        page_ids.push(Ref::new((10 + i * 2) as i32));
        content_ids.push(Ref::new((11 + i * 2) as i32));
    }

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id)
        .kids(page_ids.iter().copied())
        .count(page_count as i32);
    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));

    for i in 0..page_count {
        let mut page = pdf.page(page_ids[i as usize]);
        page.parent(pages_id);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
        page.contents(content_ids[i as usize]);
        page.resources().fonts().pair(Name(b"F1"), font_id);
        page.finish();

        let mut content = Content::new();
        let mut y = 740.0;
        let topics = [
            "compiler",
            "scheduler",
            "allocator",
            "transport",
            "protocol",
            "database",
            "renderer",
            "security",
            "caching",
            "indexing",
        ];
        let topic = topics[(i as usize) % topics.len()];
        for line_idx in 0..lines_per_page {
            let line = format!(
                "Section {topic} entry {} discusses unique details for chapter {} in depth.",
                line_idx + 1 + (i as usize) * 37,
                i + 1
            );
            content.begin_text();
            content.set_font(Name(b"F1"), 10.0);
            content.next_line(50.0, y);
            content.show(Str(line.as_bytes()));
            content.end_text();
            y -= 14.0;
            if y < 40.0 {
                break;
            }
        }
        pdf.stream(content_ids[i as usize], &content.finish());
    }

    pdf.finish()
}
