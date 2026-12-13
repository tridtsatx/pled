use std::time::Instant;

use pled_harness_image::{CellPx, GraphicsProtocol};
use pled_harness_types::{AgentId, ImageRef, TranscriptItem, TranscriptKind};
use ratatui::text::Line;

use super::*;
use crate::state::image_cache::ImageSettings;

const W: u16 = 40;
const H: u16 = 16;

fn apply_test(buf: &mut Buffer, area: Rect, graphics: &mut Graphics, session: &mut SessionUiState) {
    let mut strip = ImageStripState::default();
    apply_to(buf, area, graphics, session, &mut strip);
}

/// A session whose main transcript holds `images` (so they count as the
/// newest), drawing with `proto`.
fn session_with(images: &[ImageRef], proto: GraphicsProtocol) -> SessionUiState {
    let mut session = SessionUiState::new(50);
    for (i, image) in images.iter().enumerate() {
        session.transcript.upsert(
            TranscriptItem {
                seq: i as u64 + 1,
                agent: AgentId::main(),
                ts_ms: 1,
                kind: TranscriptKind::Images {
                    images: vec![image.clone()],
                },
            },
            Instant::now(),
        );
    }
    let settings = ImageSettings {
        protocol: Some(proto),
        ..ImageSettings::default()
    };
    session.transcript.render.set_images(settings);
    session
}

/// The placeholder rows of `image` at `cols` x `rows`, drawn at (`x`, `y`);
/// rows above `top` are cut off (scrolled out), as the dialog would.
fn draw_image(
    buf: &mut Buffer,
    session: &mut SessionUiState,
    image: &ImageRef,
    (cols, rows): (u16, u16),
    (x, y): (u16, i32),
) -> u32 {
    let key = ImageKey::stored(&image.hash, cols, rows);
    let id = session.transcript.render.images.placement_id(&key);
    for (row, span) in crate::ui::image_rows::marker_spans(id, cols, rows)
        .into_iter()
        .enumerate()
    {
        let screen_y = y + row as i32;
        if (0..i32::from(H)).contains(&screen_y) {
            buf.set_line(x, screen_y as u16, &Line::from(span), cols);
        }
    }
    id
}

fn shot(name: &str) -> ImageRef {
    crate::ui::image_rows::image_rows_tests::stored_png(200, 100, name)
}

fn graphics() -> Graphics {
    Graphics::new(GraphicsProtocol::HalfBlocks, CellPx::FALLBACK)
}

fn area() -> Rect {
    Rect::new(0, 0, W, H)
}

/// What the event loop does between frames: run the jobs the pass asked for.
fn run_jobs(graphics: &mut Graphics, session: &mut SessionUiState) {
    for job in graphics.take_jobs() {
        let result = crate::state::graphics::encode(&job);
        graphics.finish(job.key, result);
    }
    for key in session.transcript.render.images.take_wants() {
        let decoded = crate::state::image_cache::decode(&key);
        session.transcript.render.images.insert(key, decoded);
    }
}

fn symbols(buf: &Buffer, y: u16) -> String {
    (0..W).map(|x| buf[(x, y)].symbol().to_string()).collect()
}

#[test]
fn half_blocks_replace_the_placeholders_once_decoded() {
    let img = shot("/tmp/hb.png");
    let mut session = session_with(std::slice::from_ref(&img), GraphicsProtocol::HalfBlocks);
    let mut gfx = graphics();
    let mut buf = Buffer::empty(area());
    draw_image(&mut buf, &mut session, &img, (20, 5), (2, 3));
    apply_test(&mut buf, area(), &mut gfx, &mut session);
    // Not decoded yet: blanks, never a missing-glyph box, and a decode asked for.
    assert!(!symbols(&buf, 3).contains(PLACEHOLDER));
    assert_eq!(symbols(&buf, 3).trim(), "");
    run_jobs(&mut gfx, &mut session);

    let mut buf = Buffer::empty(area());
    draw_image(&mut buf, &mut session, &img, (20, 5), (2, 3));
    apply_test(&mut buf, area(), &mut gfx, &mut session);
    assert_eq!(buf[(2, 3)].symbol(), "\u{2580}");
    assert_eq!(buf[(2, 3)].fg, Color::Rgb(200, 50, 50));
    assert_eq!(buf[(21, 7)].symbol(), "\u{2580}");
    assert_eq!(buf[(22, 7)].symbol(), " ", "outside the picture");
    assert!(gfx.take_plan().is_empty(), "half blocks are plain cells");
}

#[test]
fn a_sixel_is_drawn_once_and_moves_with_the_text() {
    let img = shot("/tmp/sx.png");
    let mut session = session_with(std::slice::from_ref(&img), GraphicsProtocol::Sixel);
    let mut gfx = graphics();
    let frame = |gfx: &mut Graphics, session: &mut SessionUiState, y: i32| {
        let mut buf = Buffer::empty(area());
        draw_image(&mut buf, session, &img, (20, 5), (2, y));
        apply_test(&mut buf, area(), gfx, session);
        (buf, gfx.take_plan())
    };

    // Frame 1: the payload is not encoded yet; half blocks stand in once the
    // cells are decoded (blank before that), nothing is written.
    let (_, plan) = frame(&mut gfx, &mut session, 3);
    assert!(plan.is_empty());
    run_jobs(&mut gfx, &mut session);

    // Frame 2: the sixel goes out at the picture's top-left cell, over blanks.
    let (buf, plan) = frame(&mut gfx, &mut session, 3);
    assert_eq!(plan.draws.len(), 1);
    let (x, y, payload) = &plan.draws[0];
    assert_eq!((*x, *y), (2, 3));
    assert!(payload.starts_with("\x1bP") && payload.ends_with("\x1b\\"));
    let sixel = icy_sixel::SixelImage::decode(payload.as_bytes()).expect("sixel");
    assert_eq!(
        (sixel.width, sixel.height),
        (200, 96),
        "5 rows of 20 px, six-aligned"
    );
    assert!(plan.repaint.is_empty());
    assert_eq!(buf[(2, 3)].symbol(), " ");
    assert_eq!(gfx.on_screen.len(), 1);

    // Frame 3: nothing moved — nothing is written.
    let (_, plan) = frame(&mut gfx, &mut session, 3);
    assert!(plan.is_empty(), "{plan:?}");

    // Frame 4: scrolled up by one row, still whole: the same payload at the
    // new cell, and the old cells repainted so no ghost row stays.
    let (_, plan) = frame(&mut gfx, &mut session, 2);
    assert_eq!(plan.draws.len(), 1);
    assert_eq!((plan.draws[0].0, plan.draws[0].1), (2, 2));
    assert_eq!(plan.repaint.len(), 20 * 5);
    assert!(plan.repaint.iter().any(|(x, y, _)| (*x, *y) == (2, 7)));

    // Frame 5: two rows scrolled out: the crop (rows 2..5) is a new payload;
    // half blocks show the visible rows meanwhile and the old one is wiped.
    let (buf, plan) = frame(&mut gfx, &mut session, -2);
    assert!(plan.draws.is_empty());
    assert_eq!(plan.repaint.len(), 20 * 5);
    assert_eq!(buf[(2, 0)].symbol(), "\u{2580}");
    run_jobs(&mut gfx, &mut session);
    let (_, plan) = frame(&mut gfx, &mut session, -2);
    assert_eq!(plan.draws.len(), 1);
    assert_eq!((plan.draws[0].0, plan.draws[0].1), (2, 0));
    let crop = icy_sixel::SixelImage::decode(plan.draws[0].2.as_bytes()).expect("sixel");
    assert_eq!(
        (crop.width, crop.height),
        (200, 60),
        "only the 3 visible rows"
    );
    assert_eq!(gfx.on_screen[0].rows, (2, 5));
}

#[test]
fn an_overlay_on_a_sixel_crops_it_to_the_rows_left_whole() {
    let img = shot("/tmp/ov.png");
    let mut session = session_with(std::slice::from_ref(&img), GraphicsProtocol::Sixel);
    let mut gfx = graphics();
    let frame = |gfx: &mut Graphics, session: &mut SessionUiState, overlay: bool| {
        let mut buf = Buffer::empty(area());
        draw_image(&mut buf, session, &img, (20, 5), (2, 3));
        if overlay {
            // A popup over the picture's fourth row, part of its width.
            buf.set_string(10, 6, "popup", ratatui::style::Style::default());
        }
        apply_test(&mut buf, area(), gfx, session);
        (buf, gfx.take_plan())
    };
    frame(&mut gfx, &mut session, false);
    run_jobs(&mut gfx, &mut session);
    let (_, plan) = frame(&mut gfx, &mut session, false);
    assert_eq!(plan.draws.len(), 1);

    let (buf, plan) = frame(&mut gfx, &mut session, true);
    assert!(
        symbols(&buf, 6).contains("popup"),
        "the overlay stays on top"
    );
    assert_eq!(
        buf[(2, 6)].symbol(),
        "\u{2580}",
        "the cut row is half blocks"
    );
    assert_eq!(plan.repaint.len(), 20 * 5, "the whole sixel goes");
    assert!(
        plan.draws.is_empty(),
        "rows 0..3 are a new crop, encoded first"
    );
    run_jobs(&mut gfx, &mut session);
    let (_, plan) = frame(&mut gfx, &mut session, true);
    assert_eq!(plan.draws.len(), 1);
    assert_eq!(gfx.on_screen[0].rows, (0, 3));
    assert_eq!(gfx.on_screen[0].area, Rect::new(2, 3, 20, 3));
}

#[test]
fn kitty_placeholders_stay_and_the_image_is_sent_once() {
    let img = shot("/tmp/kt.png");
    let mut session = session_with(std::slice::from_ref(&img), GraphicsProtocol::Kitty);
    let mut gfx = graphics();
    let frame = |gfx: &mut Graphics, session: &mut SessionUiState| {
        let mut buf = Buffer::empty(area());
        let id = draw_image(&mut buf, session, &img, (20, 5), (2, 3));
        apply_test(&mut buf, area(), gfx, session);
        (buf, gfx.take_plan(), id)
    };
    frame(&mut gfx, &mut session);
    run_jobs(&mut gfx, &mut session);
    let (buf, plan, id) = frame(&mut gfx, &mut session);
    assert_eq!(plan.kitty.len(), 1);
    assert!(plan.kitty[0].starts_with(&format!("\x1b_Ga=T,U=1,f=100,t=d,q=2,i={id},c=20,r=5,")));
    assert!(
        buf[(2, 3)].symbol().starts_with(PLACEHOLDER),
        "the cells are the image"
    );
    let (buf, plan, _) = frame(&mut gfx, &mut session);
    assert!(plan.is_empty(), "the terminal holds it");
    assert!(buf[(5, 4)].symbol().starts_with(PLACEHOLDER));

    // Switching the protocol away deletes it on the terminal.
    let mut settings = session.transcript.render.images.settings;
    settings.protocol = Some(GraphicsProtocol::Sixel);
    session.transcript.render.set_images(settings);
    let (_, plan, _) = frame(&mut gfx, &mut session);
    assert_eq!(plan.kitty, vec![pled_harness_image::kitty::delete(id)]);
}

#[test]
fn images_past_the_live_cap_fall_back_to_half_blocks() {
    let old = shot("/tmp/old.png");
    let new = {
        // Same pixels would share the hash: make the newer one differ.
        let mut img = image::RgbImage::from_pixel(200, 100, image::Rgb([1, 2, 3]));
        img.put_pixel(0, 0, image::Rgb([9, 9, 9]));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("encode");
        let hash = pled_harness_image::store::put(&bytes, "image/png").expect("put");
        ImageRef {
            hash,
            ..old.clone()
        }
    };
    let mut session = session_with(&[old.clone(), new.clone()], GraphicsProtocol::Sixel);
    let mut settings = session.transcript.render.images.settings;
    settings.live = 1;
    session.transcript.render.set_images(settings);
    let mut gfx = graphics();
    let frame = |gfx: &mut Graphics, session: &mut SessionUiState| {
        let mut buf = Buffer::empty(area());
        draw_image(&mut buf, session, &old, (10, 3), (0, 0));
        draw_image(&mut buf, session, &new, (10, 3), (0, 5));
        apply_test(&mut buf, area(), gfx, session);
        (buf, gfx.take_plan())
    };
    frame(&mut gfx, &mut session);
    run_jobs(&mut gfx, &mut session);
    let (buf, plan) = frame(&mut gfx, &mut session);
    assert_eq!(plan.draws.len(), 1, "only the newest is a sixel");
    assert_eq!((plan.draws[0].0, plan.draws[0].1), (0, 5));
    assert_eq!(
        buf[(0, 0)].symbol(),
        "\u{2580}",
        "the older one is half blocks"
    );
}

#[test]
fn half_blocks_off_leave_the_space_blank() {
    let img = shot("/tmp/off.png");
    let mut session = session_with(std::slice::from_ref(&img), GraphicsProtocol::Sixel);
    let mut settings = session.transcript.render.images.settings;
    settings.halfblocks = false;
    session.transcript.render.set_images(settings);
    let mut gfx = graphics();
    let mut buf = Buffer::empty(area());
    draw_image(&mut buf, &mut session, &img, (20, 5), (2, 3));
    apply_test(&mut buf, area(), &mut gfx, &mut session);
    run_jobs(&mut gfx, &mut session);
    let mut buf = Buffer::empty(area());
    draw_image(&mut buf, &mut session, &img, (20, 5), (2, -4));
    apply_test(&mut buf, area(), &mut gfx, &mut session);
    // One row left: a new crop is pending, and no half blocks stand in.
    assert_eq!(symbols(&buf, 0).trim(), "");
}

#[test]
fn a_placeholder_naming_nothing_is_blanked() {
    let mut session = SessionUiState::new(10);
    let mut gfx = graphics();
    // Registered so the pass runs, but the buffer names another id.
    session
        .transcript
        .render
        .images
        .placement_id(&ImageKey::stored("x", 1, 1));
    let mut buf = Buffer::empty(area());
    let mut cell = String::new();
    pled_harness_image::kitty::push_placeholder(&mut cell, 0, 0);
    buf.set_string(
        1,
        1,
        &cell,
        ratatui::style::Style::default().fg(Color::Rgb(0, 0, 0)),
    );
    buf.set_string(
        3,
        1,
        &cell,
        ratatui::style::Style::default().fg(Color::Rgb(9, 9, 9)),
    );
    apply_test(&mut buf, area(), &mut gfx, &mut session);
    assert_eq!(buf[(1, 1)].symbol(), " ");
    assert_eq!(buf[(3, 1)].symbol(), " ");
}

fn hit(x: u16, y: u16, row: u16, col: u16) -> Hit {
    Hit { x, y, row, col }
}

fn grid(x0: u16, y0: u16, rows: std::ops::Range<u16>, cols: u16) -> Vec<Hit> {
    rows.flat_map(|row| (0..cols).map(move |col| hit(x0 + col, y0 + row, row, col)))
        .collect()
}

#[test]
fn the_adjacent_crops_are_one_scrolled_line_either_way() {
    // Fully in view: it moves without a new payload.
    assert!(adjacent_crops((0, 5), 5).is_empty());
    // Cut at the top: one more row lost (content up) or regained (down).
    assert_eq!(adjacent_crops((2, 5), 5), vec![(3, 5), (1, 5)]);
    // Cut at the bottom.
    assert_eq!(adjacent_crops((0, 3), 5), vec![(0, 4), (0, 2)]);
    // Taller than the viewport: both edges move.
    assert_eq!(adjacent_crops((2, 4), 9), vec![(3, 5), (1, 3)]);
    // Never an empty or out-of-range crop.
    assert_eq!(adjacent_crops((4, 5), 5), vec![(3, 5)]);
    assert_eq!(adjacent_crops((0, 1), 5), vec![(0, 2)]);
}

/// Streaming text scrolls an image cut by the top edge one line at a time:
/// the next crop is encoded ahead, so the next line draws the sixel at once
/// instead of half blocks while it encodes.
#[test]
fn the_next_crop_is_ready_when_the_next_line_scrolls() {
    let img = shot("/tmp/pf.png");
    let mut session = session_with(std::slice::from_ref(&img), GraphicsProtocol::Sixel);
    let mut gfx = graphics();
    let frame = |gfx: &mut Graphics, session: &mut SessionUiState, y: i32| {
        let mut buf = Buffer::empty(area());
        draw_image(&mut buf, session, &img, (20, 5), (2, y));
        apply_test(&mut buf, area(), gfx, session);
        (buf, gfx.take_plan())
    };
    frame(&mut gfx, &mut session, -1);
    run_jobs(&mut gfx, &mut session); // the visible crop and one prefetch
    let (_, plan) = frame(&mut gfx, &mut session, -1);
    assert_eq!(plan.draws.len(), 1);
    run_jobs(&mut gfx, &mut session); // the other prefetch
    let (buf, plan) = frame(&mut gfx, &mut session, -2);
    assert_eq!(
        plan.draws.len(),
        1,
        "drawn on the first frame at the new line"
    );
    assert_eq!(buf[(2, 0)].symbol(), " ", "no half blocks in between");
    assert_eq!(gfx.on_screen[0].rows, (2, 5));
}

/// A placement's old cells are written glyph by glyph: the half of a wide
/// glyph is never written as a blank, and a glyph the area starts inside of
/// is written from its first cell.
#[test]
fn a_repaint_keeps_wide_glyphs_whole() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 10, 1));
    buf.set_string(
        0,
        0,
        "ab\u{4e2d}cd\u{6587}",
        ratatui::style::Style::default(),
    );
    // 中 at x 2-3, 文 at x 6-7.
    let mut out = Vec::new();
    repaint_area(&buf, Rect::new(3, 0, 5, 1), &mut out);
    let xs: Vec<u16> = out.iter().map(|(x, _, _)| *x).collect();
    assert_eq!(xs, vec![2, 4, 5, 6], "starts on 中, skips the half of 文");
    assert_eq!(out[0].2.symbol(), "\u{4e2d}");
    assert_eq!(out[3].2.symbol(), "\u{6587}");
}

#[test]
fn the_visible_block_is_the_longest_run_of_whole_rows() {
    let all = grid(5, 2, 0..4, 3);
    assert_eq!(
        visible_block(&all, 3),
        Some(Block {
            area: Rect::new(5, 2, 3, 4),
            rows: (0, 4)
        })
    );
    // Row 1 lost a cell (an overlay): rows 2..4 are the longer whole run.
    let cut: Vec<Hit> = all
        .iter()
        .copied()
        .filter(|h| !(h.row == 1 && h.col == 2))
        .collect();
    assert_eq!(
        visible_block(&cut, 3),
        Some(Block {
            area: Rect::new(5, 4, 3, 2),
            rows: (2, 4)
        })
    );
    // Scrolled: rows 2.. start at the top of the screen.
    let scrolled = grid(0, 0, 0..2, 2)
        .into_iter()
        .map(|h| hit(h.x, h.y, h.row + 2, h.col))
        .collect::<Vec<_>>();
    assert_eq!(visible_block(&scrolled, 2).map(|b| b.rows), Some((2, 4)));
    // A row seen twice on different screen rows is not whole.
    let mut twice = grid(0, 0, 0..1, 2);
    twice.push(hit(0, 5, 0, 0));
    assert_eq!(visible_block(&twice, 2), None);
    assert_eq!(visible_block(&[], 2), None);
}

#[test]
fn the_flush_repaints_then_draws_inside_a_saved_cursor() {
    let mut cell = ratatui::buffer::Cell::default();
    cell.set_symbol("x");
    let plan = Plan {
        repaint: vec![(1, 2, cell)],
        draws: vec![(4, 6, std::sync::Arc::new("SIXEL".to_string()))],
        kitty: vec!["KITTY".to_string()],
    };
    let mut written = Vec::<u8>::new();
    flush(
        &plan,
        &mut ratatui::backend::CrosstermBackend::new(&mut written),
    )
    .expect("flush");
    let out = String::from_utf8(written).expect("utf8");
    assert!(out.starts_with("\x1b7"), "{out:?}");
    assert!(out.ends_with("\x1b8"), "{out:?}");
    let x = out.find('x').expect("repainted cell");
    let sixel = out.find("\x1b[7;5HSIXEL").expect("positioned payload");
    let kitty = out.find("KITTY").expect("kitty");
    assert!(x < sixel && sixel < kitty, "{out:?}");

    let mut written = Vec::<u8>::new();
    flush(
        &Plan::default(),
        &mut ratatui::backend::CrosstermBackend::new(&mut written),
    )
    .expect("flush");
    assert!(written.is_empty(), "nothing to do writes nothing");
}

#[test]
fn a_resize_draws_every_placement_again() {
    let img = shot("/tmp/rs.png");
    let mut session = session_with(std::slice::from_ref(&img), GraphicsProtocol::Iterm2);
    let mut gfx = graphics();
    let mut frame = |area: Rect| {
        let mut buf = Buffer::empty(area);
        draw_image(&mut buf, &mut session, &img, (20, 5), (2, 3));
        apply_test(&mut buf, area, &mut gfx, &mut session);
        let plan = gfx.take_plan();
        run_jobs(&mut gfx, &mut session);
        plan
    };
    frame(area());
    assert_eq!(frame(area()).draws.len(), 1);
    let iterm = frame(area());
    assert!(iterm.is_empty());
    let resized = frame(Rect::new(0, 0, W + 4, H));
    assert_eq!(resized.draws.len(), 1, "ratatui cleared the screen");
    assert!(resized.repaint.is_empty(), "the clear already wiped it");
    assert!(
        resized.draws[0]
            .2
            .starts_with("\x1b]1337;File=inline=1;width=20;height=5;")
    );
}
