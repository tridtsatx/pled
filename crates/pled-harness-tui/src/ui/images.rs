//! Pasted-image preview strip above the input (spec §1): one row of
//! ~20-column thumbnails, one per live `[Image N]` token, each centered over
//! the first occurrence of its token in the input text.
//!
//! A thumbnail is drawn like a transcript picture (`ui::image_rows`):
//! placeholder cells naming the image, which the frame's image pass
//! (`ui::graphics`) turns into pixels — kitty placeholders as they are, a
//! sixel or iTerm2 payload, or half blocks. Its ids and half-block cells are
//! the strip's own (`state.image_strip.cells`), keyed by the paste's file.

use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use pled_harness_render::display_width;

use super::image_rows::marker_spans;
use crate::state::AppState;
use crate::state::image_cache::{ImageKey, ImageSrc};
use crate::state::images::THUMB_SLOT_W;

#[cfg(test)]
#[path = "images_tests.rs"]
mod images_tests;

/// One thumbnail: its placeholder rows and where they go.
struct Thumb {
    area: Rect,
    lines: Vec<Line<'static>>,
}

#[derive(Default)]
pub(crate) struct PreparedImages {
    thumbs: Vec<Thumb>,
}

/// A live paste: token, its `[Image N]` label, the file, its pixel size.
type LiveImage = (usize, String, PathBuf, Option<(u32, u32)>);

pub(crate) fn prepare(area: Rect, input: Rect, state: &mut AppState) -> PreparedImages {
    let settings = state.image_settings();
    state.image_strip.cells.settings = settings;
    if area.width == 0 || area.height == 0 || !settings.pictures() {
        return PreparedImages::default();
    }
    let live: Vec<LiveImage> = state
        .live_pasted_images()
        .iter()
        .map(|record| {
            (
                record.token,
                record.token_label(),
                record.path.clone(),
                record.dims,
            )
        })
        .collect();
    if live.is_empty() {
        return PreparedImages::default();
    }
    let labels: Vec<(usize, String, PathBuf)> = live
        .iter()
        .map(|(token, label, path, _)| (*token, label.clone(), path.clone()))
        .collect();
    let mut thumbs = Vec::new();
    for (token, path, slot) in layout_slots(state, &labels, input, area) {
        if slot.width < 4 || slot.height == 0 {
            continue;
        }
        // A paste whose size could not be read takes the whole slot.
        let dims = live
            .iter()
            .find(|image| image.0 == token)
            .and_then(|image| image.3);
        let (cols, rows) = match dims {
            Some((w, h)) => {
                pled_harness_image::fit_cells(w, h, settings.cell, slot.width, slot.height)
            }
            None => (slot.width, slot.height),
        };
        if cols == 0 || rows == 0 {
            continue;
        }
        let key = ImageKey {
            src: ImageSrc::File(path),
            cols,
            rows,
        };
        let id = state.image_strip.cells.placement_id(&key);
        thumbs.push(Thumb {
            area: Rect::new(slot.x + (slot.width - cols) / 2, slot.y, cols, rows),
            lines: marker_spans(id, cols, rows)
                .into_iter()
                .map(Line::from)
                .collect(),
        });
    }
    PreparedImages { thumbs }
}

pub(crate) fn draw(frame: &mut Frame, prepared: &PreparedImages) {
    let buffer = frame.buffer_mut();
    for thumb in &prepared.thumbs {
        for (row, line) in thumb.lines.iter().enumerate() {
            let y = thumb.area.y.saturating_add(row as u16);
            if y < thumb.area.bottom() {
                buffer.set_line(thumb.area.x, y, line, thumb.area.width);
            }
        }
    }
}

/// One slot per live record. Each slot is centered over the first occurrence
/// of its `[Image N]` token in the input text — `input` is the input rect:
/// text renders at `input.x + 2` and wraps at `input.width - 2`, bash mode
/// included (it draws the same wrapped rows behind the same prefix).
/// Records in text order (sorted by center, not insertion order); a record
/// whose token position did not resolve — a mid-frame deletion race,
/// `live_pasted_images` requires the token in the text — packs at the right
/// end. When NO token resolves, the strip falls back to a left-packed row.
/// Slots never overlap and never draw outside `area`.
fn layout_slots(
    state: &AppState,
    live: &[(usize, String, std::path::PathBuf)],
    input: Rect,
    area: Rect,
) -> Vec<(usize, std::path::PathBuf, Rect)> {
    let centers: Vec<Option<u16>> = live
        .iter()
        .map(|(_, label, _)| token_center(&state.input, input, label))
        .collect();

    // No token resolved at all (the whole set was deleted mid-frame):
    // the pre-centering left-packed row.
    if centers.iter().all(Option::is_none) {
        return live
            .iter()
            .enumerate()
            .filter_map(|(i, (token, _, path))| {
                let x = area.x.saturating_add(i as u16 * THUMB_SLOT_W);
                (x < area.right()).then(|| {
                    (
                        *token,
                        path.clone(),
                        Rect::new(x, area.y, THUMB_SLOT_W.min(area.right() - x), area.height),
                    )
                })
            })
            .collect();
    }

    let n = live.len() as u16;
    let mut slot_w = if n.saturating_mul(THUMB_SLOT_W) <= area.width {
        THUMB_SLOT_W
    } else {
        (area.width / n).max(4)
    };
    // Two token centres `g` columns apart can only carry non-overlapping
    // centred slots up to `g` wide — narrow the thumbs so neighbours still
    // sit over their tokens instead of packing into a left-to-right row.
    let mut resolved: Vec<u16> = centers.iter().flatten().copied().collect();
    resolved.sort_unstable();
    for gap in resolved.windows(2).map(|p| p[1] - p[0]) {
        slot_w = slot_w.min(gap);
    }
    slot_w = slot_w.max(4);

    // Text order: resolved tokens sorted by their center column first, then
    // unresolved ones (sentinel ideal packs them at the right end).
    let mut order: Vec<usize> = (0..live.len()).collect();
    order.sort_by_key(|&i| centers[i].unwrap_or(u16::MAX));
    let ideals: Vec<u16> = order
        .iter()
        .map(|&i| match centers[i] {
            Some(center) => center.saturating_sub(slot_w / 2),
            None => u16::MAX,
        })
        .collect();
    let xs = place_slots(&ideals, slot_w, area);

    order
        .iter()
        .zip(xs)
        .filter_map(|(&i, x)| {
            let (token, _, path) = &live[i];
            let w = slot_w.min(area.right().saturating_sub(x));
            (x < area.right() && w > 0)
                .then(|| (*token, path.clone(), Rect::new(x, area.y, w, area.height)))
        })
        .collect()
}

/// Absolute screen column of the center cell of `label`'s first occurrence
/// in the input text — `None` while the text holds no such token.
fn token_center(input: &crate::state::InputState, input_rect: Rect, label: &str) -> Option<u16> {
    let byte = input.text.find(label)?;
    let token_w = display_width(label);
    // Bash mode draws the same wrapped rows behind the same 2-cell prefix as
    // a plain prompt, so one rule places both. A token may split across rows
    // (`[Image` / `N]`) — anchor by the column where it STARTS.
    let start = 2 + input.wrapped_position_of_byte(byte, input_rect.width).1;
    Some(
        input_rect
            .x
            .saturating_add(start as u16)
            .saturating_add((token_w / 2) as u16),
    )
}

/// Resolve slot left edges inside `[area.x, area.right())` from ideal edges:
/// forward pass for left bounds and non-overlap, backward pass for the right
/// bound, forward once more for the head the pull-back may have pushed off
/// `area.x`. With `n * slot_w <= area.width` the result is fully in bounds;
/// tighter strips degrade to packing and the caller clips each slot's width.
fn place_slots(ideals: &[u16], slot_w: u16, area: Rect) -> Vec<u16> {
    let mut xs = ideals.to_vec();
    let mut right = area.x;
    for x in xs.iter_mut() {
        *x = (*x).max(right);
        right = x.saturating_add(slot_w);
    }
    let mut right = area.right();
    for x in xs.iter_mut().rev() {
        *x = (*x).min(right.saturating_sub(slot_w));
        right = *x;
    }
    let mut right = area.x;
    for x in xs.iter_mut() {
        *x = (*x).max(right);
        right = x.saturating_add(slot_w);
    }
    xs
}

/// Split one input line into spans, drawing the `[Image N]` paste tokens in `chip`
/// style and the rest in `base`.
pub fn style_chips(line: &str, base: Style, chip: Style) -> Vec<Span<'static>> {
    let chips = image_token_ranges(line);
    if chips.is_empty() {
        return vec![Span::styled(line.to_string(), base)];
    }
    let chars: Vec<char> = line.chars().collect();
    let mut spans = Vec::with_capacity(chips.len() * 2 + 1);
    let mut pos = 0;
    for (start, end) in chips {
        if start > pos {
            spans.push(Span::styled(
                chars[pos..start].iter().collect::<String>(),
                base,
            ));
        }
        spans.push(Span::styled(
            chars[start..end].iter().collect::<String>(),
            chip,
        ));
        pos = end;
    }
    if pos < chars.len() {
        spans.push(Span::styled(chars[pos..].iter().collect::<String>(), base));
    }
    spans
}

/// Char ranges (`end` exclusive, in order, non-overlapping) of the `[Image N]` and
/// `[Pasted #n, m lines]` paste tokens in `line`.
fn image_token_ranges(line: &str) -> Vec<(usize, usize)> {
    const HEAD: &str = "[Image ";
    let mut ranges = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let bytes: Vec<usize> = line.char_indices().map(|(at, _)| at).collect();
    let head: Vec<char> = HEAD.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // A paste chip is ASCII: its byte length is its char count.
        if let Some(len) = crate::state::pasted_text::token_len(&line[bytes[i]..]) {
            ranges.push((i, i + len));
            i += len;
            continue;
        }
        if i + head.len() < chars.len() && chars[i..i + head.len()] == head[..] {
            let digits = chars[i + head.len()..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            let close = i + head.len() + digits;
            if digits > 0 && chars.get(close) == Some(&']') {
                let end = close + 1;
                ranges.push((i, end));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    ranges
}
