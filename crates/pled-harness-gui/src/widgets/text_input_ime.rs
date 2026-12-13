//! `EntityInputHandler` / IME implementation shared by [`super::TextInput`] and wrapper entities.

use std::ops::Range;

use gpui::{
    App, Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point, px,
    size,
};

use super::TextInput;
use super::buffer::{EditGroup, clamp_char_boundary};
use super::geometry::{CARET_WIDTH, TextInputLayout};

impl TextInput {
    /// Computes window-space bounds for a UTF-8 byte range using the last painted layout
    /// (the same coordinate geometry used by `EntityInputHandler::bounds_for_range`).
    pub fn bounds_for_utf8_range(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let bounds = self.last_bounds?;
        match self.last_layout.as_ref() {
            Some(TextInputLayout::SingleLine(line)) => {
                let start = clamp_char_boundary(line.text.as_ref(), range.start);
                let end = clamp_char_boundary(line.text.as_ref(), range.end.max(start));
                Some(Bounds::from_corners(
                    point(
                        bounds.left() + line.x_for_index(start) - self.scroll_x,
                        bounds.top(),
                    ),
                    point(
                        bounds.left() + line.x_for_index(end) - self.scroll_x,
                        bounds.bottom(),
                    ),
                ))
            }
            Some(TextInputLayout::MultiLine(ml)) => {
                let start = clamp_char_boundary(ml.text.as_ref(), range.start);
                let end = clamp_char_boundary(ml.text.as_ref(), range.end.max(start));
                ml.bounds_for_utf8_range(start..end, bounds, self.scroll_y)
            }
            None => Some(Bounds::new(
                bounds.origin,
                size(px(CARET_WIDTH), self.line_height),
            )),
        }
    }

    /// Window-space anchor bounds at the current caret (or input origin before first text paint),
    /// suitable for anchoring a `widgets::Popover` at the caret.
    pub fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let offset = self.buffer.cursor_offset();
        self.bounds_for_utf8_range(offset..offset)
    }
    pub fn ime_text_for_range(
        &self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
    ) -> Option<String> {
        let range = self.buffer.range_from_utf16(&range_utf16);
        actual_range.replace(self.buffer.range_to_utf16(&range));
        Some(self.buffer.text()[range].to_owned())
    }

    pub fn ime_selected_text_range(&self) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.buffer.range_to_utf16(&self.buffer.selected_range()),
            reversed: self.buffer.selection_reversed(),
        })
    }

    pub fn ime_set_selected_text_range(&mut self, range_utf16: Range<usize>, window: &Window) {
        let range = self.buffer.range_from_utf16(&range_utf16);
        self.buffer.set_selected_range(range);
        self.clear_vertical_goal();
        self.reveal_cursor = true;
        window.notify_text_selection_changed(&self.focus_handle);
    }

    pub fn ime_text_length_utf16(&self) -> Option<usize> {
        Some(self.buffer.len_utf16())
    }

    pub fn ime_marked_text_range(&self) -> Option<Range<usize>> {
        self.buffer
            .marked_range()
            .as_ref()
            .map(|r| self.buffer.range_to_utf16(r))
    }

    pub fn ime_unmark_text(&mut self, window: &Window) {
        self.buffer.unmark_text();
        window.notify_text_input_changed(&self.focus_handle);
    }

    pub fn ime_replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let range = self.resolve_ime_range(range_utf16);
        let group = if new_text.chars().count() == 1 && range.is_empty() {
            EditGroup::InsertChar
        } else {
            EditGroup::Other
        };
        self.buffer.replace_range(range, new_text, Some(group));
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        window.notify_text_input_changed(&self.focus_handle);
        self.fire_on_change(window, cx);
    }

    pub fn ime_replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let range = self.resolve_ime_range(range_utf16);
        self.buffer
            .replace_and_mark_range(range, new_text, new_selected_range_utf16);
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        window.notify_text_input_changed(&self.focus_handle);
        self.fire_on_change(window, cx);
    }

    pub fn ime_bounds_for_range(
        &self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.buffer.range_from_utf16(&range_utf16);
        match self.last_layout.as_ref()? {
            TextInputLayout::SingleLine(line) => {
                if line.text.as_ref() != self.buffer.text() {
                    return None;
                }
                Some(Bounds::from_corners(
                    point(
                        bounds.left() + line.x_for_index(range.start) - self.scroll_x,
                        bounds.top(),
                    ),
                    point(
                        bounds.left() + line.x_for_index(range.end) - self.scroll_x,
                        bounds.bottom(),
                    ),
                ))
            }
            TextInputLayout::MultiLine(ml) => {
                if ml.text.as_ref() != self.buffer.text() {
                    return None;
                }
                ml.bounds_for_utf8_range(range, bounds, self.scroll_y)
            }
        }
    }

    pub fn ime_selection_bounds_for_range(
        &self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.buffer.range_from_utf16(&range_utf16);
        match self.last_layout.as_ref() {
            Some(TextInputLayout::SingleLine(_)) => self
                .ime_bounds_for_range(range_utf16, bounds)
                .into_iter()
                .collect(),
            Some(TextInputLayout::MultiLine(ml)) if ml.text.as_ref() == self.buffer.text() => {
                ml.selection_bounds_for_utf8_range(range, bounds, self.scroll_y)
            }
            _ => Vec::new(),
        }
    }

    pub fn ime_character_index_for_point(&self, position: Point<Pixels>) -> Option<usize> {
        let bounds = self.last_bounds?;
        match self.last_layout.as_ref()? {
            TextInputLayout::SingleLine(line) => {
                if line.text.as_ref() != self.buffer.text() {
                    return None;
                }
                let line_point = bounds.localize(&position)?;
                let utf8 = line.closest_index_for_x(line_point.x + self.scroll_x);
                Some(self.buffer.offset_to_utf16(utf8))
            }
            TextInputLayout::MultiLine(ml) => {
                if ml.text.as_ref() != self.buffer.text() {
                    return None;
                }
                bounds.localize(&position)?;
                let utf8 = ml.closest_index_for_point(position, bounds, self.scroll_y);
                Some(self.buffer.offset_to_utf16(utf8))
            }
        }
    }

    fn resolve_ime_range(&self, range_utf16: Option<Range<usize>>) -> Range<usize> {
        range_utf16
            .as_ref()
            .map(|r| self.buffer.range_from_utf16(r))
            .or_else(|| self.buffer.marked_range())
            .unwrap_or_else(|| self.buffer.selected_range())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        self.ime_text_for_range(range_utf16, actual_range)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.ime_selected_text_range()
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime_set_selected_text_range(range_utf16, window);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.ime_text_length_utf16()
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.ime_marked_text_range()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ime_unmark_text(window);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime_replace_text_in_range(range_utf16, new_text, window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime_replace_and_mark_text_in_range(
            range_utf16,
            new_text,
            new_selected_range_utf16,
            window,
            cx,
        );
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.ime_bounds_for_range(range_utf16, bounds)
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.ime_selection_bounds_for_range(range_utf16, bounds)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.ime_character_index_for_point(point)
    }
}
