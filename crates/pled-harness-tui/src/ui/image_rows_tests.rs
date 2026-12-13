use std::time::Instant;

use pled_harness_render::{ColorMode, Theme};
use pled_harness_types::{AgentId, TranscriptItem, TranscriptKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;
use crate::state::transcript::Transcript;

fn opts(width: u16) -> RenderOptions {
    RenderOptions::with_theme_color(width, false, Theme::truecolor(), ColorMode::Truecolor)
}

fn text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

fn shot(w: u32, h: u32, name: Option<&str>) -> ImageRef {
    ImageRef {
        hash: "a".repeat(64),
        mime: "image/png".into(),
        width: Some(w),
        height: Some(h),
        name: name.map(str::to_string),
    }
}

/// `mockMain` row 4: ` ▣ Image #1 ` cyan on the selection colour, then
/// `  1280×720 · png · 214 KB` dim, on the band.
#[test]
fn the_chip_reads_like_the_mockup() {
    let opts = opts(87);
    let mut cache = ImageCellCache::default();
    cache.settings.protocol = None;
    let image = shot(1280, 720, None);
    cache.set_size(&ImageSrc::Stored(image.hash.clone()), Some(214 * 1024));
    let lines = render_images(std::slice::from_ref(&image), 87, &opts, Some(&mut cache));
    // Chip, the band's bottom row, the blank line after the band.
    assert_eq!(lines.len(), 3);
    let chip = &lines[0];
    assert!(
        text(chip)
            .starts_with("\u{258c}  \u{25a3} Image #1   1280\u{d7}720 \u{b7} png \u{b7} 214 KB"),
        "{:?}",
        text(chip)
    );
    let label = &chip.spans[1];
    assert_eq!(label.content, " \u{25a3} Image #1 ");
    assert_eq!(label.style.fg, opts.theme.cyan.fg);
    assert_eq!(label.style.bg, opts.theme.selected_bg.bg);
    let meta = &chip.spans[2];
    assert_eq!(meta.style.fg, opts.theme.dim.fg);
    assert_eq!(
        meta.style.bg, opts.theme.surface.bg,
        "the band under the meta"
    );
    // Every row is the band: bar first, padded to the width.
    for line in &lines[..2] {
        assert_eq!(line.spans[0].content, "\u{258c} ");
        let width: usize = line
            .spans
            .iter()
            .map(|s| pled_harness_render::display_width(&s.content))
            .sum();
        assert_eq!(width, 87);
    }
    assert!(lines[2].spans.is_empty());
}

/// The size is read from the stored file's metadata, never by a decode — a
/// kitty or sixel picture needs no half blocks for its chip — and with
/// pictures off the chip still gets it.
#[test]
fn an_unknown_size_leaves_the_kb_out_and_asks_for_the_metadata() {
    let opts = opts(80);
    for protocol in [
        Some(pled_harness_image::GraphicsProtocol::Sixel),
        Some(pled_harness_image::GraphicsProtocol::Kitty),
        None,
    ] {
        let mut cache = ImageCellCache::default();
        cache.settings.protocol = protocol;
        let image = shot(100, 50, None);
        let lines = render_images(std::slice::from_ref(&image), 80, &opts, Some(&mut cache));
        assert!(text(&lines[0]).contains("100\u{d7}50 \u{b7} png"));
        assert!(!text(&lines[0]).contains("KB"));
        assert_eq!(
            cache.take_size_wants(),
            vec![ImageSrc::Stored(image.hash.clone())],
            "{protocol:?}"
        );
        assert!(cache.take_wants().is_empty(), "no decode: {protocol:?}");
    }
}

/// The size lands: the transcript drops the cached chip, so the next frame
/// draws `… · 1.0 KB`.
#[test]
fn a_size_that_lands_redraws_the_chip() {
    let opts = opts(80);
    let image = shot(10, 10, None);
    let mut transcript = Transcript::new(10);
    transcript.upsert(
        TranscriptItem {
            seq: 2,
            agent: AgentId::main(),
            ts_ms: 1,
            kind: TranscriptKind::Images {
                images: vec![image.clone()],
            },
        },
        Instant::now(),
    );
    let render = |transcript: &mut Transcript| {
        let mut terminal = Terminal::new(TestBackend::new(80, 6)).expect("terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                let prepared = crate::ui::dialog::prepare(area, transcript, &opts, 0, 0);
                crate::ui::dialog::draw(frame, area, &prepared);
            })
            .expect("draw");
        let buffer = terminal.backend().buffer().clone();
        (0..80)
            .map(|x| buffer[(x, 0)].symbol().to_string())
            .collect::<String>()
    };
    assert!(!render(&mut transcript).contains("KB"));
    let src = ImageSrc::Stored(image.hash.clone());
    assert_eq!(
        transcript.render.images.take_size_wants(),
        vec![src.clone()]
    );
    crate::state::images::image_size_ready(&mut transcript, &src, Some(1024));
    assert!(render(&mut transcript).contains("png \u{b7} 1.0 KB"));
}

#[test]
fn the_picture_is_placeholder_rows_under_the_chip() {
    let opts = opts(87);
    let mut cache = ImageCellCache::default();
    cache.settings.protocol = Some(pled_harness_image::GraphicsProtocol::Sixel);
    // 1280x720 in 100x20 cells of 10x20 px: 71x20.
    let lines = render_images(&[shot(1280, 720, None)], 87, &opts, Some(&mut cache));
    assert_eq!(lines.len(), 1 + 20 + 2);
    let row = &lines[1];
    assert_eq!(row.spans[0].content, "\u{258c} ", "inside the band");
    let marker = &row.spans[1];
    let Some(Color::Rgb(r, g, b)) = marker.style.fg else {
        panic!("the id rides the foreground");
    };
    assert_eq!(marker.style.bg, opts.theme.surface.bg);
    let id = kitty::rgb_id(r, g, b);
    let key = cache.key_of(id).expect("the cache knows its id");
    assert_eq!((key.cols, key.rows), (71, 20));
    assert_eq!(
        marker
            .content
            .chars()
            .filter(|c| *c == kitty::PLACEHOLDER)
            .count(),
        71
    );
    let cells: Vec<char> = lines[5].spans[1].content.chars().collect();
    let cell: String = cells[3 * 3..3 * 3 + 3].iter().collect();
    assert_eq!(kitty::parse_placeholder(&cell), Some((4, 3)));
    // The same image again keeps its id.
    let again = render_images(&[shot(1280, 720, None)], 87, &opts, Some(&mut cache));
    assert_eq!(again[1].spans[1].style.fg, marker.style.fg);
}

#[test]
fn a_narrow_band_or_a_low_cap_bounds_the_picture() {
    let opts = opts(30);
    let mut cache = ImageCellCache::default();
    cache.settings.max_rows = 4;
    let lines = render_images(&[shot(4000, 4000, None)], 30, &opts, Some(&mut cache));
    // Width 30 leaves 28 columns; 4 rows of 20 px = 80 px tall -> 8 columns.
    assert_eq!(lines.len(), 1 + 4 + 2);
    let id = match lines[1].spans[1].style.fg {
        Some(Color::Rgb(r, g, b)) => kitty::rgb_id(r, g, b),
        other => panic!("{other:?}"),
    };
    let key = cache.key_of(id).expect("registered");
    assert_eq!((key.cols, key.rows), (8, 4));
}

#[test]
fn pictures_off_or_ascii_draw_the_chip_alone() {
    let mut cache = ImageCellCache::default();
    cache.settings.protocol = None;
    let lines = render_images(&[shot(100, 100, None)], 80, &opts(80), Some(&mut cache));
    assert_eq!(lines.len(), 3);
    assert!(!cache.has_ids());

    let ascii = RenderOptions::with_theme_color(80, true, Theme::truecolor(), ColorMode::Truecolor);
    let mut cache = ImageCellCache::default();
    let lines = render_images(&[shot(100, 100, None)], 80, &ascii, Some(&mut cache));
    assert_eq!(lines.len(), 3);
    assert!(text(&lines[0]).contains(" Image #1   100x100 . png"));
    // No cache at all: chips only too (`render_cell`).
    assert_eq!(
        render_images(&[shot(1, 1, None)], 80, &opts(80), None).len(),
        3
    );
}

#[test]
fn the_message_text_drops_the_pasted_paths() {
    let images = [
        shot(1, 1, Some("/tmp/pled-pastes-15705/paste_1_1.png")),
        shot(1, 1, Some("/tmp/pled-pastes-15705/paste_1_2.png")),
    ];
    assert_eq!(
        band_text(
            "the background is @/tmp/pled-pastes-15705/paste_1_1.png swampy",
            &images,
            false
        ),
        "the background is swampy"
    );
    assert_eq!(
        band_text(
            "@/tmp/pled-pastes-15705/paste_1_1.png @/tmp/pled-pastes-15705/paste_1_2.png",
            &images,
            false
        ),
        ""
    );
    assert_eq!(
        band_text(
            "compare @/tmp/pled-pastes-15705/paste_1_2.png",
            &images,
            false
        ),
        "compare"
    );
    let shown = "see @/tmp/pled-pastes-15705/paste_1_1.png";
    assert_eq!(band_text(shown, &images, true), shown);
    // Another file's path stays.
    assert_eq!(
        band_text("see @/etc/hosts", &images, false),
        "see @/etc/hosts"
    );
}

#[test]
fn an_attached_message_leaves_the_bottom_row_to_its_images() {
    let opts = opts(40);
    let images = [shot(1, 1, Some("/tmp/p.png"))];
    let settings = ImageSettings::default();
    let lines = user_message("look @/tmp/p.png", &images, &opts, &settings);
    // Top row and the text: no bottom row, no gap.
    assert_eq!(lines.len(), 2);
    assert_eq!(text(&lines[1]).trim_end(), "\u{258c} look");
    // Only images: the top row alone.
    assert_eq!(
        user_message("@/tmp/p.png", &images, &opts, &settings).len(),
        1
    );
}

fn init_store() {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| tempfile::tempdir().expect("tempdir"));
    pled_harness_image::store::init(dir.path().to_path_buf());
}

pub(crate) fn stored_png(w: u32, h: u32, name: &str) -> ImageRef {
    init_store();
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        w,
        h,
        image::Rgb([200, 50, 50]),
    ));
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .expect("encode");
    let hash = pled_harness_image::store::put(&bytes, "image/png").expect("put");
    ImageRef {
        hash,
        mime: "image/png".into(),
        width: Some(w),
        height: Some(h),
        name: Some(name.to_string()),
    }
}

/// The user's session (spec §6): the paste's `@path` is not shown; the chip
/// and the picture sit inside the one band, right under the text.
#[test]
fn a_pasted_image_is_drawn_inside_the_user_band() {
    let path = "/tmp/pled-pastes-15705/paste_1760000000000_1.png";
    let image = stored_png(200, 100, path);
    let mut transcript = Transcript::new(50);
    let now = Instant::now();
    for (seq, kind) in [
        (
            1,
            TranscriptKind::User {
                text: format!("the background is swampy @{path}"),
            },
        ),
        (
            2,
            TranscriptKind::Images {
                images: vec![image],
            },
        ),
    ] {
        transcript.upsert(
            TranscriptItem {
                seq,
                agent: AgentId::main(),
                ts_ms: seq,
                kind,
            },
            now,
        );
    }
    let settings = ImageSettings {
        protocol: Some(pled_harness_image::GraphicsProtocol::Sixel),
        ..ImageSettings::default()
    };
    transcript.render.set_images(settings);

    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("terminal");
    let render_opts = opts(80);
    terminal
        .draw(|frame| {
            let area = frame.area();
            let prepared = crate::ui::dialog::prepare(area, &mut transcript, &render_opts, 0, 0);
            crate::ui::dialog::draw(frame, area, &prepared);
        })
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let row = |y: u16| -> String {
        (0..80)
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect()
    };
    let text_row = (0..24)
        .find(|y| row(*y).contains("the background is swampy"))
        .expect("text drawn");
    assert!(!row(text_row).contains('@'), "{}", row(text_row));
    assert!(row(text_row - 1).starts_with('\u{258c}'), "top band row");
    assert!(
        row(text_row + 1).contains("Image #1"),
        "the chip right under the text"
    );
    // 200x100 at 10x20 px cells: 20 columns, 5 rows of placeholders, then the
    // band's bottom row.
    for y in text_row + 2..text_row + 7 {
        assert!(row(y).starts_with('\u{258c}'));
        assert!(row(y).contains(kitty::PLACEHOLDER), "row {y}");
    }
    assert!(!row(text_row + 7).contains(kitty::PLACEHOLDER));
    assert!(row(text_row + 7).starts_with('\u{258c}'));
    assert_eq!(
        crate::ui::cells::decoration_width(
            &crate::state::transcript::CellKind::Item(TranscriptKind::Images { images: vec![] }),
            &Line::from(vec![Span::raw("\u{258c} "), Span::raw("x")]),
            &render_opts,
        ),
        2,
        "a copy drops the band bar on picture rows too"
    );
}
