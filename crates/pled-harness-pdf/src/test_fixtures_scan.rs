//! Fixtures for per-page scan classification and bounded image indexing.

use pdf_writer::types::TextRenderingMode;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};

use super::encode_jpeg;

/// What one page of [`pages_pdf`] draws.
#[derive(Clone, Copy)]
pub enum PageKind {
    /// Real, selectable text.
    Text(&'static str),
    /// A full-page raster and nothing else.
    Scan,
    /// A full-page raster with an invisible (render mode 3) OCR text layer on top.
    OcrScan(&'static str),
    /// A full-page background fill (`re f`), then real text.
    BackgroundText(&'static str),
    /// A full-page background fill and nothing else.
    BackgroundOnly,
}

fn write_lines(content: &mut Content, text: &str, invisible: bool) {
    for (n, y) in [700.0, 680.0, 660.0].into_iter().enumerate() {
        content.begin_text();
        if invisible {
            content.set_text_rendering_mode(TextRenderingMode::Invisible);
        }
        content.set_font(Name(b"F1"), 12.0);
        content.next_line(72.0, y);
        content.show(Str(format!("{text} (line {})", n + 1).as_bytes()));
        content.end_text();
    }
}

fn draw_scan(content: &mut Content) {
    content.save_state();
    content.transform([590.0, 0.0, 0.0, 770.0, 11.0, 11.0]);
    content.x_object(Name(b"ImScan"));
    content.restore_state();
}

/// One page per entry of `kinds`, sharing one font and one scan image.
pub fn pages_pdf(kinds: &[PageKind]) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let (catalog_id, pages_id, font_id, scan_id) =
        (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4));
    let page_ref = |i: usize| Ref::new(10 + 2 * i as i32);
    let content_ref = |i: usize| Ref::new(11 + 2 * i as i32);

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id)
        .kids((0..kinds.len()).map(page_ref))
        .count(kinds.len() as i32);
    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));

    let scan_jpeg = encode_jpeg(120, 160, [225, 222, 214]);
    let mut img = pdf.image_xobject(scan_id, &scan_jpeg);
    img.filter(Filter::DctDecode);
    img.width(120);
    img.height(160);
    img.color_space().device_rgb();
    img.bits_per_component(8);
    img.finish();

    for (i, kind) in kinds.iter().enumerate() {
        let mut page = pdf.page(page_ref(i));
        page.parent(pages_id);
        page.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
        page.contents(content_ref(i));
        {
            let mut resources = page.resources();
            resources.fonts().pair(Name(b"F1"), font_id);
            resources.x_objects().pair(Name(b"ImScan"), scan_id);
        }
        page.finish();

        let mut content = Content::new();
        match *kind {
            PageKind::Text(text) => write_lines(&mut content, text, false),
            PageKind::Scan => draw_scan(&mut content),
            PageKind::OcrScan(text) => {
                draw_scan(&mut content);
                write_lines(&mut content, text, true);
            }
            PageKind::BackgroundText(text) => {
                content.set_fill_gray(0.93);
                content.rect(0.0, 0.0, 612.0, 792.0);
                content.fill_nonzero();
                content.set_fill_gray(0.0);
                write_lines(&mut content, text, false);
            }
            PageKind::BackgroundOnly => {
                content.set_fill_gray(0.93);
                content.rect(0.0, 0.0, 612.0, 792.0);
                content.fill_nonzero();
            }
        }
        pdf.stream(content_ref(i), &content.finish());
    }
    pdf.finish()
}

/// Two pages: page 1 is plain text; page 2 draws form `F0`, which draws `F1` `fanout`
/// times, and so on down to `F{depth}`, which draws one tiny image when `leaf_image` is
/// set and nothing otherwise. The forms carry no `/Resources` of their own (they inherit
/// the page's), so the walk visits about `fanout^depth` operations.
pub fn nested_forms_pdf(depth: usize, fanout: usize, leaf_image: bool) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let (catalog_id, pages_id, font_id, leaf_id) =
        (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4));
    let form_ref = |k: usize| Ref::new(100 + k as i32);
    let (page1, page2, content1, content2) =
        (Ref::new(10), Ref::new(11), Ref::new(20), Ref::new(21));

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids([page1, page2]).count(2);
    pdf.type1_font(font_id).base_font(Name(b"Helvetica"));

    let leaf_pixels = [200u8; 4 * 4 * 3];
    let mut leaf = pdf.image_xobject(leaf_id, &leaf_pixels);
    leaf.width(4);
    leaf.height(4);
    leaf.color_space().device_rgb();
    leaf.bits_per_component(8);
    leaf.finish();

    for k in 0..=depth {
        let mut content = Content::new();
        if k < depth {
            let next = format!("F{}", k + 1);
            for _ in 0..fanout {
                content.save_state();
                content.x_object(Name(next.as_bytes()));
                content.restore_state();
            }
        } else if leaf_image {
            content.x_object(Name(b"ImLeaf"));
        } else {
            content.save_state();
            content.restore_state();
        }
        let bytes = content.finish();
        let mut form = pdf.form_xobject(form_ref(k), &bytes);
        form.bbox(Rect::new(0.0, 0.0, 612.0, 792.0));
        form.finish();
    }

    let mut p1 = pdf.page(page1);
    p1.parent(pages_id);
    p1.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
    p1.contents(content1);
    p1.resources().fonts().pair(Name(b"F1"), font_id);
    p1.finish();
    let mut c1 = Content::new();
    write_lines(&mut c1, "Plain first page", false);
    pdf.stream(content1, &c1.finish());

    let mut p2 = pdf.page(page2);
    p2.parent(pages_id);
    p2.media_box(Rect::new(0.0, 0.0, 612.0, 792.0));
    p2.contents(content2);
    {
        let mut resources = p2.resources();
        let mut xobjs = resources.x_objects();
        for k in 0..=depth {
            xobjs.pair(Name(format!("F{k}").as_bytes()), form_ref(k));
        }
        xobjs.pair(Name(b"ImLeaf"), leaf_id);
    }
    p2.finish();
    let mut c2 = Content::new();
    c2.x_object(Name(b"F0"));
    pdf.stream(content2, &c2.finish());

    pdf.finish()
}
