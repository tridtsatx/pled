//! The frame's image pass (spec §6): turn the placeholder cells the transcript
//! and the paste strip drew (`ui::image_rows`) into pixels, after everything
//! else is in the buffer — so a picture is wherever its rows landed, cropped
//! by the viewport and under any overlay drawn on top of it.
//!
//! Per image (one id) on screen:
//! * kitty: the cells are the image. The pass makes sure the terminal holds it
//!   (one transmit, then nothing) and the terminal crops by itself.
//! * sixel / iTerm2: the longest run of whole rows that is visible is one
//!   placement, drawn after the frame at its top-left cell from a payload of
//!   just those rows; the cells under it become blanks. Rows cut by an overlay
//!   are drawn as half blocks.
//! * half blocks: as the protocol, as the fallback for an image past the live
//!   cap (`[ui] images_live`), and while its payload is still being encoded;
//!   blank when `[ui] image_halfblocks` is off or the cells are not decoded yet.
//!
//! A placement that moved, changed or went away has its old cells written
//! again after the frame (ratatui's diff does not know the terminal still has
//! pixels there), then the new placements are drawn — all inside the frame's
//! synchronized update, so nothing flickers and no ghost image stays. Nothing
//! is decoded or encoded here: a missing payload is a want for the event loop.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;

use pled_harness_image::GraphicsProtocol;
use pled_harness_image::kitty::{PLACEHOLDER, parse_placeholder, rgb_id};
use pled_harness_render::rgb_to_ansi16;
use ratatui::Frame;
use ratatui::backend::Backend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use crate::state::AppState;
use crate::state::graphics::{Graphics, Payload, PayloadKey, Placement, Plan};
use crate::state::image_cache::{ImageCellCache, ImageKey, ImageSettings, Lookup};
use crate::state::images::ImageStripState;
use crate::state::session::SessionUiState;

#[cfg(test)]
#[path = "graphics_tests.rs"]
mod graphics_tests;

/// One placeholder cell found in the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hit {
    x: u16,
    y: u16,
    row: u16,
    col: u16,
}

/// Which cache drew an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Main,
    Panel,
    Strip,
}

/// Run the pass over the finished frame; what to write after it goes into
/// `state.graphics.plan`.
pub(crate) fn apply(frame: &mut Frame, state: &mut AppState) {
    let area = frame.area();
    let AppState {
        graphics,
        core,
        image_strip,
        ..
    } = state;
    apply_to(
        frame.buffer_mut(),
        area,
        graphics,
        &mut core.session,
        image_strip,
    );
}

fn apply_to(
    buf: &mut Buffer,
    area: Rect,
    graphics: &mut Graphics,
    session: &mut SessionUiState,
    image_strip: &mut ImageStripState,
) {
    if graphics.last_area != area {
        // ratatui cleared and repainted the screen: every sixel is gone.
        graphics.last_area = area;
        graphics.on_screen.clear();
    }
    let settings = session.transcript.render.images.settings;
    let drawn_any = session.transcript.render.images.has_ids()
        || session.panel.agent_transcript.render.images.has_ids()
        || image_strip.cells.has_ids();
    if !drawn_any && graphics.on_screen.is_empty() && graphics.kitty.is_empty() {
        return;
    }
    // Only what this frame shows is worth encoding: a crop scrolled past
    // while it waited is dropped, not encoded ahead of the visible one.
    graphics.clear_wants();
    let hits = scan(buf);
    let live_main = newest(&session.transcript, &hits, settings.live);
    let live_panel = newest(&session.panel.agent_transcript, &hits, settings.live);

    let mut placements: Vec<(Placement, std::sync::Arc<String>)> = Vec::new();
    let mut kitty_drawn = HashSet::new();
    let mut ids: Vec<u32> = hits.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let cells = &hits[&id];
        let Some((owner, key)) = resolve(session, image_strip, id) else {
            blank(buf, cells);
            continue;
        };
        let live = match owner {
            Owner::Strip => true,
            Owner::Main => key.hash().is_some_and(|hash| live_main.contains(hash)),
            Owner::Panel => key.hash().is_some_and(|hash| live_panel.contains(hash)),
        };
        let cache = owner_cache(session, image_strip, owner);
        match settings.protocol {
            Some(GraphicsProtocol::Kitty) if live => {
                kitty_drawn.insert(id);
                if graphics.kitty_holds(id, &key) {
                    continue;
                }
                let payload_key = PayloadKey {
                    image: key.clone(),
                    proto: GraphicsProtocol::Kitty,
                    rows: (0, key.rows),
                    cell: settings.cell,
                    id,
                };
                match graphics.payload(&payload_key) {
                    Payload::Ready(transmit) => {
                        graphics.forget_payload(&payload_key);
                        graphics
                            .plan
                            .kitty
                            .push(std::sync::Arc::unwrap_or_clone(transmit));
                        graphics.kitty_add(id, key);
                    }
                    Payload::Pending | Payload::Failed => {
                        fallback(buf, cells, cache, &key, &settings);
                    }
                }
            }
            Some(proto @ (GraphicsProtocol::Sixel | GraphicsProtocol::Iterm2)) if live => {
                let Some(block) = visible_block(cells, key.cols) else {
                    fallback(buf, cells, cache, &key, &settings);
                    continue;
                };
                let payload_key = PayloadKey {
                    image: key.clone(),
                    proto,
                    rows: block.rows,
                    cell: settings.cell,
                    id: 0,
                };
                for rows in adjacent_crops(block.rows, key.rows) {
                    graphics.prefetch(PayloadKey {
                        rows,
                        ..payload_key.clone()
                    });
                }
                match graphics.payload(&payload_key) {
                    Payload::Ready(payload) => {
                        let (inside, outside): (Vec<Hit>, Vec<Hit>) = cells
                            .iter()
                            .copied()
                            .partition(|hit| block.area.contains((hit.x, hit.y).into()));
                        blank(buf, &inside);
                        fallback(buf, &outside, cache, &key, &settings);
                        placements.push((
                            Placement {
                                id,
                                area: block.area,
                                rows: block.rows,
                                proto,
                                fingerprint: 0,
                            },
                            payload,
                        ));
                    }
                    Payload::Pending | Payload::Failed => {
                        fallback(buf, cells, cache, &key, &settings);
                    }
                }
            }
            // Past the live cap, half blocks as the protocol, or pictures off.
            Some(
                GraphicsProtocol::Kitty
                | GraphicsProtocol::Sixel
                | GraphicsProtocol::Iterm2
                | GraphicsProtocol::HalfBlocks,
            )
            | None => fallback(buf, cells, cache, &key, &settings),
        }
    }

    if settings.protocol == Some(GraphicsProtocol::Kitty) {
        graphics.kitty_trim(usize::from(settings.live), &kitty_drawn);
    } else {
        graphics.kitty_drop_all();
    }
    plan_placements(buf, graphics, placements);
}

/// Diff this frame's sixel / iTerm2 placements against the last frame's: the
/// ones gone or changed are repainted from the buffer, the new or changed ones
/// drawn; an unchanged one costs nothing.
fn plan_placements(
    buf: &Buffer,
    graphics: &mut Graphics,
    placements: Vec<(Placement, std::sync::Arc<String>)>,
) {
    let mut next = Vec::with_capacity(placements.len());
    let mut draws = Vec::new();
    for (mut placement, payload) in placements {
        placement.fingerprint = fingerprint(buf, placement.area);
        draws.push((placement.clone(), payload));
        next.push(placement);
    }
    let previous = std::mem::take(&mut graphics.on_screen);
    let plan: &mut Plan = &mut graphics.plan;
    for old in previous.iter().filter(|old| !next.contains(old)) {
        repaint_area(buf, old.area, &mut plan.repaint);
    }
    for (placement, payload) in draws {
        if !previous.contains(&placement) {
            plan.draws
                .push((placement.area.x, placement.area.y, payload));
        }
    }
    graphics.on_screen = next;
}

/// The cells of `area` as the buffer holds them, glyph by glyph: a wide
/// glyph is written from its first cell (widening the row to the left when
/// the area starts on its second half) and its continuation cells are not
/// written at all — a blank there would cut the glyph in half.
fn repaint_area(buf: &Buffer, area: Rect, out: &mut Vec<(u16, u16, ratatui::buffer::Cell)>) {
    use unicode_width::UnicodeWidthStr;
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        // ratatui leaves the cell after a wide glyph blank and skips it when
        // diffing; glyphs are at most two cells wide, so only the cell just
        // left of the area can reach into it.
        let mut x = area.left();
        if x > buf.area.left() && buf[(x - 1, y)].symbol().width() > 1 {
            x -= 1;
        }
        while x < area.right() {
            let cell = &buf[(x, y)];
            out.push((x, y, cell.clone()));
            let width = cell.symbol().width().max(1);
            x = x.saturating_add(width as u16);
        }
    }
}

/// The crops an image cut by a viewport edge shows after one more scrolled
/// line, either way: `rows` is the visible run of a `total`-row image. An
/// image fully in view has none (it moves without a new payload).
fn adjacent_crops(rows: (u16, u16), total: u16) -> Vec<(u16, u16)> {
    let (start, end) = rows;
    let top = u16::from(start > 0);
    let bottom = u16::from(end < total);
    if top == 0 && bottom == 0 {
        return Vec::new();
    }
    // Content up one line: one more row lost at the top, one more shown at
    // the bottom; down is the reverse.
    [(start + top, end + bottom), (start - top, end - bottom)]
        .into_iter()
        .filter(|(a, b)| a < b && *b <= total)
        .collect()
}

/// Every placeholder cell of the buffer, by image id. A placeholder that
/// names no id (no RGB foreground, bad diacritics) is blanked right away: on a
/// terminal without kitty it would show as a missing-glyph box.
fn scan(buf: &mut Buffer) -> HashMap<u32, Vec<Hit>> {
    let mut hits: HashMap<u32, Vec<Hit>> = HashMap::new();
    let area = buf.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if !cell.symbol().starts_with(PLACEHOLDER) {
                continue;
            }
            let id = match cell.fg {
                Color::Rgb(r, g, b) => rgb_id(r, g, b),
                _ => 0,
            };
            let parsed = parse_placeholder(cell.symbol());
            match parsed {
                Some((row, col)) if id != 0 => {
                    hits.entry(id).or_default().push(Hit { x, y, row, col })
                }
                Some(_) | None => blank_cell(cell),
            }
        }
    }
    hits
}

/// The cache that handed out `id`, and the key it names.
fn resolve(
    session: &SessionUiState,
    image_strip: &ImageStripState,
    id: u32,
) -> Option<(Owner, ImageKey)> {
    [
        (Owner::Main, &session.transcript.render.images),
        (Owner::Panel, &session.panel.agent_transcript.render.images),
        (Owner::Strip, &image_strip.cells),
    ]
    .into_iter()
    .find_map(|(owner, cache)| cache.key_of(id).map(|key| (owner, key.clone())))
}

fn owner_cache<'a>(
    session: &'a mut SessionUiState,
    image_strip: &'a mut ImageStripState,
    owner: Owner,
) -> &'a mut ImageCellCache {
    match owner {
        Owner::Main => &mut session.transcript.render.images,
        Owner::Panel => &mut session.panel.agent_transcript.render.images,
        Owner::Strip => &mut image_strip.cells,
    }
}

/// The newest images of a transcript — only worked out when it has a picture
/// on screen.
fn newest(
    transcript: &crate::state::transcript::Transcript,
    hits: &HashMap<u32, Vec<Hit>>,
    live: u16,
) -> HashSet<String> {
    if hits
        .keys()
        .any(|id| transcript.render.images.key_of(*id).is_some())
    {
        transcript.newest_image_hashes(live).into_iter().collect()
    } else {
        HashSet::new()
    }
}

/// The part of an image a placement can show: the longest run of rows that
/// are visible whole, on consecutive screen rows at one column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    area: Rect,
    rows: (u16, u16),
}

fn visible_block(hits: &[Hit], cols: u16) -> Option<Block> {
    struct Row {
        y: u16,
        x0: u16,
        seen: Vec<bool>,
        ok: bool,
    }
    let mut rows: BTreeMap<u16, Row> = BTreeMap::new();
    for hit in hits {
        let x0 = hit.x.checked_sub(hit.col);
        let row = rows.entry(hit.row).or_insert_with(|| Row {
            y: hit.y,
            x0: x0.unwrap_or(0),
            seen: vec![false; usize::from(cols)],
            ok: true,
        });
        let fits = x0 == Some(row.x0) && hit.y == row.y;
        match row.seen.get_mut(usize::from(hit.col)) {
            Some(seen) if fits && !*seen => *seen = true,
            Some(_) | None => row.ok = false,
        }
    }
    let full: Vec<(u16, u16, u16)> = rows
        .into_iter()
        .filter(|(_, row)| row.ok && row.seen.iter().all(|seen| *seen))
        .map(|(index, row)| (index, row.y, row.x0))
        .collect();
    let mut best: Option<(usize, usize)> = None;
    let mut start = 0;
    for i in 0..full.len() {
        let continues = i > 0 && {
            let (prev, cur) = (full[i - 1], full[i]);
            cur.0 == prev.0 + 1 && cur.1 == prev.1 + 1 && cur.2 == prev.2
        };
        if !continues {
            start = i;
        }
        let len = i + 1 - start;
        if best.is_none_or(|(_, best_len)| len > best_len) {
            best = Some((start, len));
        }
    }
    let (start, len) = best?;
    let (row, y, x) = full[start];
    let len = u16::try_from(len).ok()?;
    Some(Block {
        area: Rect::new(x, y, cols, len),
        rows: (row, row + len),
    })
}

/// Half blocks where real graphics are not drawn, blanks when they are off
/// or not decoded yet (the lookup asks for the decode).
fn fallback(
    buf: &mut Buffer,
    hits: &[Hit],
    cache: &mut ImageCellCache,
    key: &ImageKey,
    settings: &ImageSettings,
) {
    if hits.is_empty() {
        return;
    }
    if !settings.halfblocks {
        return blank(buf, hits);
    }
    let image = match cache.lookup(key) {
        Lookup::Ready(image) => image,
        Lookup::Pending | Lookup::Failed(_) => return blank(buf, hits),
    };
    let color = |(r, g, b): (u8, u8, u8)| {
        if settings.truecolor {
            Color::Rgb(r, g, b)
        } else {
            rgb_to_ansi16(r, g, b)
        }
    };
    for hit in hits {
        let cell = &mut buf[(hit.x, hit.y)];
        match image
            .cells
            .get(usize::from(hit.row))
            .and_then(|row| row.get(usize::from(hit.col)))
        {
            Some(pixel) => {
                cell.set_symbol("\u{2580}");
                cell.fg = color(pixel.top);
                cell.bg = color(pixel.bottom);
            }
            None => blank_cell(cell),
        }
    }
}

fn blank(buf: &mut Buffer, hits: &[Hit]) {
    for hit in hits {
        blank_cell(&mut buf[(hit.x, hit.y)]);
    }
}

/// A blank on the cell's own background (the band, under a picture).
fn blank_cell(cell: &mut ratatui::buffer::Cell) {
    cell.set_symbol(" ");
    cell.fg = Color::Reset;
}

/// Hash of the cells under a placement: ratatui rewrites a cell only when it
/// changed, and a rewritten cell erases the pixels under it.
fn fingerprint(buf: &Buffer, area: Rect) -> u64 {
    let mut hasher = DefaultHasher::new();
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            buf[(x, y)].hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Write the plan after the frame, inside its synchronized update: the cells
/// of vacated placements, the positioned payloads, the kitty transmits and
/// deletes. The cursor is saved and restored around it, so ratatui's own
/// cursor state stays right.
pub(crate) fn flush<B: Backend + Write>(plan: &Plan, backend: &mut B) -> std::io::Result<()> {
    if plan.is_empty() {
        return Ok(());
    }
    backend.write_all(b"\x1b7")?;
    if !plan.repaint.is_empty() {
        backend
            .draw(plan.repaint.iter().map(|(x, y, cell)| (*x, *y, cell)))
            .map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    for (x, y, payload) in &plan.draws {
        // CUP is 1-based.
        write!(backend, "\x1b[{};{}H", y + 1, x + 1)?;
        backend.write_all(payload.as_bytes())?;
    }
    for escape in &plan.kitty {
        backend.write_all(escape.as_bytes())?;
    }
    backend.write_all(b"\x1b8")?;
    Write::flush(backend)
}
