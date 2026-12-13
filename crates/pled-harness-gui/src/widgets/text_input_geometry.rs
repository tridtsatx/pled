//! Visual sub-row geometry, wrapped multi-line layout hit-testing, selection rects,
//! and auto-height / scroll math for [`super::TextInput`].

use std::ops::Range;

use gpui::{
    Bounds, Font, Hsla, Pixels, Point, ShapedLine, SharedString, TextRun, UnderlineStyle, Window,
    WrappedLine, point, px, size,
};

use super::buffer::clamp_char_boundary;

pub(super) const CARET_WIDTH: f32 = 1.5;
const NEWLINE_SELECTION_STUB: f32 = 6.0;

pub(super) fn build_text_runs(
    display_text: &str,
    is_empty: bool,
    marked_range: Option<&Range<usize>>,
    font: Font,
    color: Hsla,
) -> Vec<TextRun> {
    let base_run = TextRun {
        len: display_text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    if is_empty {
        return vec![base_run];
    }
    let Some(marked) = marked_range else {
        return vec![base_run];
    };
    let start = clamp_char_boundary(display_text, marked.start);
    let end = clamp_char_boundary(display_text, marked.end.max(start));
    vec![
        TextRun {
            len: start,
            ..base_run.clone()
        },
        TextRun {
            len: end.saturating_sub(start),
            underline: Some(UnderlineStyle {
                color: Some(base_run.color),
                thickness: px(1.0),
                wavy: false,
            }),
            ..base_run.clone()
        },
        TextRun {
            len: display_text.len().saturating_sub(end),
            ..base_run
        },
    ]
    .into_iter()
    .filter(|run| run.len > 0)
    .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn shape_multiline_layout(
    display_text: SharedString,
    is_empty: bool,
    marked_range: Option<&Range<usize>>,
    font: Font,
    font_size: Pixels,
    color: Hsla,
    line_height: Pixels,
    wrap_width: Pixels,
    window: &Window,
) -> MultiLineLayout {
    let runs = build_text_runs(&display_text, is_empty, marked_range, font, color);
    let lines: Vec<WrappedLine> = window
        .text_system()
        .shape_text(
            display_text.clone(),
            font_size,
            &runs,
            Some(wrap_width.max(px(1.0))),
            None,
        )
        .map(|sl| sl.into_iter().collect())
        .unwrap_or_default();
    MultiLineLayout::build(display_text, lines, line_height, wrap_width)
}

/// One visual row produced by splitting logical lines at soft-wrap boundaries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualSubRow {
    /// Index of the logical (`\n`-delimited) line this sub-row belongs to.
    pub line_ix: usize,
    /// Start UTF-8 byte offset in the full buffer.
    pub byte_start: usize,
    /// End UTF-8 byte offset in the full buffer (excludes trailing `\n`).
    pub byte_end: usize,
    /// Unwrapped X offset (px) where this sub-row begins within its logical line.
    pub start_x: f32,
    /// Unwrapped X offset (px) where this sub-row ends within its logical line.
    pub end_x: f32,
    /// Top Y offset (px) relative to the start of the text content.
    pub top: f32,
    /// Height of this visual row (px).
    pub height: f32,
    /// Whether this sub-row ended at a soft wrap (rather than `\n` or EOF).
    pub soft_wrapped: bool,
}

/// Selection intersection with a single [`VisualSubRow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowSelectionSpan {
    pub row_ix: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub includes_newline: bool,
}

/// Cached multi-line shaped layout for hit-testing, caret anchoring (`bounds_for_range`),
/// and Up/Down visual line navigation.
pub(super) struct MultiLineLayout {
    pub(super) text: SharedString,
    pub(super) lines: Vec<WrappedLine>,
    pub(super) line_starts: Vec<usize>,
    pub(super) rows: Vec<VisualSubRow>,
    pub(super) line_height: Pixels,
    pub(super) content_height: Pixels,
    pub(super) wrap_width: Pixels,
}

/// Last painted text layout for single-line or multi-line [`super::TextInput`].
pub(super) enum TextInputLayout {
    SingleLine(Box<ShapedLine>),
    MultiLine(MultiLineLayout),
}

impl MultiLineLayout {
    pub(super) fn build(
        text: SharedString,
        lines: Vec<WrappedLine>,
        line_height: Pixels,
        wrap_width: Pixels,
    ) -> Self {
        let lh = f32::from(line_height).max(1.0);
        let mut line_starts = Vec::with_capacity(lines.len());
        let mut rows = Vec::with_capacity(lines.len());
        let mut line_start = 0usize;
        let mut row_top = 0.0_f32;

        for (line_ix, wrapped) in lines.iter().enumerate() {
            line_starts.push(line_start);
            let line_end = line_start + wrapped.len();
            let unwrapped = &wrapped.unwrapped_layout;
            let mut row_start = line_start;
            let mut row_start_x = 0.0_f32;

            for boundary in wrapped.wrap_boundaries() {
                if let Some(glyph) = unwrapped
                    .runs
                    .get(boundary.run_ix)
                    .and_then(|run| run.glyphs.get(boundary.glyph_ix))
                {
                    let end_byte = line_start + glyph.index;
                    let end_x = f32::from(glyph.position.x);
                    rows.push(VisualSubRow {
                        line_ix,
                        byte_start: row_start,
                        byte_end: end_byte,
                        start_x: row_start_x,
                        end_x,
                        top: row_top,
                        height: lh,
                        soft_wrapped: true,
                    });
                    row_start = end_byte;
                    row_start_x = end_x;
                    row_top += lh;
                }
            }

            rows.push(VisualSubRow {
                line_ix,
                byte_start: row_start,
                byte_end: line_end,
                start_x: row_start_x,
                end_x: f32::from(unwrapped.width),
                top: row_top,
                height: lh,
                soft_wrapped: false,
            });
            row_top += lh;
            line_start = line_end + 1;
        }

        Self {
            text,
            lines,
            line_starts,
            rows,
            line_height,
            content_height: px(row_top.max(lh)),
            wrap_width,
        }
    }

    pub(super) fn x_in_row(&self, row: &VisualSubRow, byte_offset: usize) -> Pixels {
        let Some(&line_start) = self.line_starts.get(row.line_ix) else {
            return px(0.0);
        };
        let Some(line) = self.lines.get(row.line_ix) else {
            return px(0.0);
        };
        let local = byte_offset.saturating_sub(line_start).min(line.len());
        let unwrapped_x = line.unwrapped_layout.x_for_index(local);
        (unwrapped_x - px(row.start_x)).max(px(0.0))
    }

    pub(super) fn caret_position(&self, offset: usize) -> (Pixels, Pixels, Pixels) {
        let Some(row_ix) = visual_row_for_offset(&self.rows, offset) else {
            return (px(0.0), px(0.0), self.line_height);
        };
        let row = &self.rows[row_ix];
        let x = self.x_in_row(row, offset);
        (x, px(row.top), px(row.height))
    }

    pub(super) fn bounds_for_utf8_range(
        &self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        scroll_y: Pixels,
    ) -> Option<Bounds<Pixels>> {
        if range.start >= range.end {
            let (x, top, height) = self.caret_position(range.start);
            return Some(Bounds::new(
                point(bounds.left() + x, bounds.top() + top - scroll_y),
                size(px(CARET_WIDTH), height),
            ));
        }
        let rects = self.selection_bounds_for_utf8_range(range, bounds, scroll_y);
        let mut iter = rects.into_iter();
        let mut acc = iter.next()?;
        for rect in iter {
            acc = acc.union(&rect);
        }
        Some(acc)
    }

    pub(super) fn selection_bounds_for_utf8_range(
        &self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        scroll_y: Pixels,
    ) -> Vec<Bounds<Pixels>> {
        selection_spans_for_rows(&self.rows, range)
            .into_iter()
            .filter_map(|span| {
                let row = self.rows.get(span.row_ix)?;
                let left = bounds.left() + self.x_in_row(row, span.byte_start);
                let extra = if span.includes_newline {
                    px(NEWLINE_SELECTION_STUB)
                } else {
                    px(0.0)
                };
                let right = bounds.left() + self.x_in_row(row, span.byte_end) + extra;
                let top = bounds.top() + px(row.top) - scroll_y;
                let bottom = top + px(row.height);
                Some(Bounds::from_corners(point(left, top), point(right, bottom)))
            })
            .collect()
    }

    pub(super) fn closest_index_for_point(
        &self,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        scroll_y: Pixels,
    ) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        let rel_y = f32::from(position.y - bounds.top() + scroll_y);
        if rel_y < 0.0 {
            return 0;
        }
        if rel_y >= f32::from(self.content_height) {
            return self.text.len();
        }
        let row = self
            .rows
            .iter()
            .find(|r| rel_y >= r.top && rel_y < r.top + r.height)
            .unwrap_or(&self.rows[self.rows.len() - 1]);
        self.closest_index_in_row(row, (position.x - bounds.left()).max(px(0.0)))
    }

    pub(super) fn vertical_move(
        &self,
        offset: usize,
        delta: isize,
        goal_x: Option<Pixels>,
    ) -> Option<(usize, Pixels)> {
        let cur_row_ix = visual_row_for_offset(&self.rows, offset)?;
        let cur_row = self.rows.get(cur_row_ix)?;
        let target_x = goal_x.unwrap_or_else(|| self.x_in_row(cur_row, offset));
        let next_row_ix = vertical_row_step(&self.rows, cur_row_ix, delta)?;
        let next_row = self.rows.get(next_row_ix)?;
        let next_offset = self.closest_index_in_row(next_row, target_x);
        Some((next_offset, target_x))
    }

    fn closest_index_in_row(&self, row: &VisualSubRow, rel_x: Pixels) -> usize {
        let Some(&line_start) = self.line_starts.get(row.line_ix) else {
            return row.byte_start;
        };
        let Some(line) = self.lines.get(row.line_ix) else {
            return row.byte_start;
        };
        let unwrapped_x = px(row.start_x) + rel_x;
        let local = line.unwrapped_layout.closest_index_for_x(unwrapped_x);
        let mut idx = (line_start + local).clamp(row.byte_start, row.byte_end);
        // Stay visually inside soft-wrapped rows instead of snapping to the next sub-row start.
        if row.soft_wrapped && idx == row.byte_end && row.byte_end > row.byte_start {
            idx = self.text[..idx]
                .char_indices()
                .next_back()
                .map_or(row.byte_start, |(prev, _)| prev.max(row.byte_start));
        }
        idx
    }
}

/// Clamps multi-line content height between `min_height` and `max_height`.
pub fn clamp_auto_height(content_height: f32, min_height: f32, max_height: f32) -> f32 {
    let hi = max_height.max(min_height);
    content_height.clamp(min_height, hi)
}

/// Adjusts vertical scroll offset so `[cursor_top, cursor_bottom]` remains inside `[0, viewport_h]`.
pub fn scroll_y_for_cursor(
    scroll_y: f32,
    cursor_top: f32,
    cursor_bottom: f32,
    viewport_h: f32,
    content_h: f32,
) -> f32 {
    let max_scroll = (content_h - viewport_h).max(0.0);
    let mut next = scroll_y.clamp(0.0, max_scroll);
    if viewport_h <= 0.0 {
        return 0.0;
    }
    if cursor_top < next {
        next = cursor_top;
    } else if cursor_bottom > next + viewport_h {
        next = cursor_bottom - viewport_h;
    }
    next.clamp(0.0, max_scroll)
}

/// Adjusts horizontal scroll offset (single-line) so `cursor_x` stays visible within `viewport_w`.
pub fn scroll_x_for_cursor(scroll_x: f32, cursor_x: f32, viewport_w: f32) -> f32 {
    if viewport_w <= 0.0 {
        return 0.0;
    }
    let mut next = scroll_x.max(0.0);
    if cursor_x < next {
        next = cursor_x;
    } else if cursor_x - next > viewport_w - 2.0 {
        next = (cursor_x - viewport_w + 2.0).max(0.0);
    }
    next.max(0.0)
}

/// Finds the unique [`VisualSubRow`] index owning UTF-8 byte `offset`.
///
/// Soft-wrapped rows own `byte_start..byte_end` (exclusive of `byte_end`, because the wrap
/// boundary starts the next visual row), whereas hard-ended rows own `byte_start..=byte_end`.
pub fn visual_row_for_offset(rows: &[VisualSubRow], offset: usize) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    for (ix, row) in rows.iter().enumerate() {
        if offset < row.byte_start {
            return Some(ix.saturating_sub(1));
        }
        let in_row = if row.soft_wrapped {
            offset < row.byte_end
        } else {
            offset <= row.byte_end
        };
        if in_row {
            return Some(ix);
        }
    }
    Some(rows.len() - 1)
}

/// Steps vertically from `current_row` by `delta` (`-1` for Up, `+1` for Down).
/// Returns `None` if already at the boundary edge.
pub fn vertical_row_step(rows: &[VisualSubRow], current_row: usize, delta: isize) -> Option<usize> {
    if rows.is_empty() || current_row >= rows.len() {
        return None;
    }
    let target = current_row as isize + delta;
    if target < 0 || target >= rows.len() as isize {
        return None;
    }
    Some(target as usize)
}

/// Computes per-row selection byte spans for a UTF-8 selection `range` across `rows`.
pub fn selection_spans_for_rows(
    rows: &[VisualSubRow],
    range: Range<usize>,
) -> Vec<RowSelectionSpan> {
    if range.start >= range.end || rows.is_empty() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    for (row_ix, row) in rows.iter().enumerate() {
        if row.byte_start > range.end {
            break;
        }
        let sel_start = range.start.max(row.byte_start);
        let sel_end = range.end.min(row.byte_end);
        let includes_newline =
            !row.soft_wrapped && range.start <= row.byte_end && range.end > row.byte_end;
        if sel_start < sel_end || includes_newline {
            spans.push(RowSelectionSpan {
                row_ix,
                byte_start: sel_start,
                byte_end: sel_end.max(sel_start),
                includes_newline,
            });
        }
    }
    spans
}
