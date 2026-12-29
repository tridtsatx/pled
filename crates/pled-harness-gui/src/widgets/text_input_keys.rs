//! Keyboard, clipboard, mouse-selection, and wheel-scroll handlers for [`super::TextInput`].

use gpui::{
    App, ClipboardItem, KeyDownEvent, MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent,
    Window, px,
};

use super::buffer::EditGroup;
use super::geometry::TextInputLayout;
use super::{TextInput, masked_to_raw_byte_offset};

/// Outcome of routing a [`KeyDownEvent`] through [`TextInput::handle_key_down`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextInputKeyOutcome {
    pub consumed: bool,
    pub text_changed: bool,
    pub selection_changed: bool,
}

impl TextInputKeyOutcome {
    pub(super) const fn consumed_only() -> Self {
        Self {
            consumed: true,
            text_changed: false,
            selection_changed: false,
        }
    }

    pub(super) const fn selection() -> Self {
        Self {
            consumed: true,
            text_changed: false,
            selection_changed: true,
        }
    }

    pub(super) const fn edited() -> Self {
        Self {
            consumed: true,
            text_changed: true,
            selection_changed: true,
        }
    }

    pub(super) const fn maybe_edited(changed: bool) -> Self {
        Self {
            consumed: true,
            text_changed: changed,
            selection_changed: changed,
        }
    }
}

impl TextInput {
    /// Handles keyboard input for navigation, editing, clipboard, and undo/redo.
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut App,
    ) -> TextInputKeyOutcome {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = &ks.modifiers;
        let primary_mod = mods.control || mods.platform;

        if primary_mod && !mods.alt {
            return self.handle_primary_shortcut(key, mods.shift, window, cx);
        }
        if mods.alt && !primary_mod {
            return self.handle_alt_shortcut(key, mods.shift, window, cx);
        }
        if mods.alt {
            return TextInputKeyOutcome::default();
        }

        match key {
            "enter" => self.handle_enter_key(window, cx),
            "escape" => self.handle_escape_key(window, cx),
            "backspace" => {
                let changed = self.delete_backward(false, window, cx);
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "delete" => {
                let changed = self.delete_forward(false, window, cx);
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "left" => {
                let target = if !mods.shift && !self.buffer.selected_range().is_empty() {
                    self.buffer.selected_range().start
                } else {
                    self.buffer.previous_boundary(self.buffer.cursor_offset())
                };
                self.step_cursor(target, mods.shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "right" => {
                let target = if !mods.shift && !self.buffer.selected_range().is_empty() {
                    self.buffer.selected_range().end
                } else {
                    self.buffer.next_boundary(self.buffer.cursor_offset())
                };
                self.step_cursor(target, mods.shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "up" if self.buffer.is_multiline() => {
                self.move_vertical(-1, mods.shift, window);
                TextInputKeyOutcome::selection()
            }
            "down" if self.buffer.is_multiline() => {
                self.move_vertical(1, mods.shift, window);
                TextInputKeyOutcome::selection()
            }
            "home" => {
                let target = if self.buffer.is_multiline() {
                    self.buffer.line_start(self.buffer.cursor_offset())
                } else {
                    0
                };
                self.step_cursor(target, mods.shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "end" => {
                let target = if self.buffer.is_multiline() {
                    self.buffer.line_end(self.buffer.cursor_offset())
                } else {
                    self.buffer.len()
                };
                self.step_cursor(target, mods.shift, true, window);
                TextInputKeyOutcome::selection()
            }
            _ => TextInputKeyOutcome::default(),
        }
    }

    /// Handles left-button pointer down (focus, caret placement, double/triple click selection).
    pub fn handle_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        self.is_selecting = true;
        window.focus(&self.focus_handle, cx);
        window.request_virtual_keyboard();

        let target = self.index_for_mouse_position(event.position);
        match event.click_count {
            2 => {
                let start = self
                    .buffer
                    .previous_word_boundary(self.buffer.next_boundary(target));
                let end = self.buffer.next_word_boundary(start);
                self.buffer.set_selected_range(start..end);
                self.clear_vertical_goal();
                self.reveal_cursor = true;
                window.notify_text_selection_changed(&self.focus_handle);
            }
            3 => {
                if self.buffer.is_multiline() {
                    let start = self.buffer.line_start(target);
                    let end = self.buffer.line_end(target);
                    self.buffer.set_selected_range(start..end);
                } else {
                    self.buffer.select_all();
                }
                self.clear_vertical_goal();
                self.reveal_cursor = true;
                window.notify_text_selection_changed(&self.focus_handle);
            }
            _ => {
                self.step_cursor(target, event.modifiers.shift, true, window);
            }
        }
    }

    /// Ends active mouse drag selection.
    pub fn handle_mouse_up(&mut self) {
        self.is_selecting = false;
    }

    /// Updates drag selection while mouse button is held. Returns `true` if selection updated.
    pub fn handle_mouse_move(&mut self, event: &MouseMoveEvent, window: &Window) -> bool {
        if !self.is_selecting {
            return false;
        }
        if event.pressed_button != Some(gpui::MouseButton::Left) {
            self.is_selecting = false;
            return false;
        }
        let target = self.index_for_mouse_position(event.position);
        self.step_cursor(target, true, true, window);
        true
    }

    /// Scrolls a multi-line input vertically on wheel/trackpad events.
    pub fn handle_scroll(&mut self, event: &ScrollEvent) -> bool {
        if !self.buffer.is_multiline() {
            return false;
        }
        let Some(bounds) = self.last_bounds else {
            return false;
        };
        let Some(TextInputLayout::MultiLine(ml)) = self.last_layout.as_ref() else {
            return false;
        };
        let max_scroll = (f32::from(ml.content_height) - f32::from(bounds.size.height)).max(0.0);
        if max_scroll <= 0.5 {
            return false;
        }
        let delta = event.delta.pixel_delta(self.line_height);
        let next = (f32::from(self.scroll_y) - f32::from(delta.y)).clamp(0.0, max_scroll);
        if (next - f32::from(self.scroll_y)).abs() <= 0.01 {
            return false;
        }
        self.scroll_y = px(next);
        self.reveal_cursor = false;
        true
    }

    fn handle_primary_shortcut(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> TextInputKeyOutcome {
        match key {
            "a" => {
                self.buffer.select_all();
                self.clear_vertical_goal();
                window.notify_text_selection_changed(&self.focus_handle);
                TextInputKeyOutcome::selection()
            }
            "c" => {
                if !self.masked {
                    let sel = self.buffer.selected_range();
                    if !sel.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.buffer.text()[sel].to_owned(),
                        ));
                    }
                }
                TextInputKeyOutcome::consumed_only()
            }
            "x" => {
                let sel = self.buffer.selected_range();
                if !sel.is_empty() {
                    if !self.masked {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            self.buffer.text()[sel].to_owned(),
                        ));
                    }
                    self.ime_replace_text_in_range(None, "", window, cx);
                    TextInputKeyOutcome::edited()
                } else {
                    TextInputKeyOutcome::consumed_only()
                }
            }
            "v" => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.ime_replace_text_in_range(None, &text, window, cx);
                    TextInputKeyOutcome::edited()
                } else {
                    TextInputKeyOutcome::consumed_only()
                }
            }
            "z" => {
                let changed = if shift {
                    self.redo(Some(window))
                } else {
                    self.undo(Some(window))
                };
                if changed {
                    self.fire_on_change(window, cx);
                }
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "y" if !shift => {
                let changed = self.redo(Some(window));
                if changed {
                    self.fire_on_change(window, cx);
                }
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "left" => {
                let target = self
                    .buffer
                    .previous_word_boundary(self.buffer.cursor_offset());
                self.step_cursor(target, shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "right" => {
                let target = self.buffer.next_word_boundary(self.buffer.cursor_offset());
                self.step_cursor(target, shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "backspace" => {
                let changed = self.delete_backward(true, window, cx);
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "delete" => {
                let changed = self.delete_forward(true, window, cx);
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "home" => {
                self.step_cursor(0, shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "end" => {
                self.step_cursor(self.buffer.len(), shift, true, window);
                TextInputKeyOutcome::selection()
            }
            _ => TextInputKeyOutcome::default(),
        }
    }

    fn handle_alt_shortcut(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> TextInputKeyOutcome {
        match key {
            "left" => {
                let target = self
                    .buffer
                    .previous_word_boundary(self.buffer.cursor_offset());
                self.step_cursor(target, shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "right" => {
                let target = self.buffer.next_word_boundary(self.buffer.cursor_offset());
                self.step_cursor(target, shift, true, window);
                TextInputKeyOutcome::selection()
            }
            "backspace" => {
                let changed = self.delete_backward(true, window, cx);
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "delete" => {
                let changed = self.delete_forward(true, window, cx);
                TextInputKeyOutcome::maybe_edited(changed)
            }
            "enter" if self.buffer.is_multiline() => {
                self.ime_replace_text_in_range(None, "\n", window, cx);
                TextInputKeyOutcome::edited()
            }
            _ => TextInputKeyOutcome::default(),
        }
    }

    fn handle_enter_key(&mut self, window: &mut Window, cx: &mut App) -> TextInputKeyOutcome {
        if self.buffer.is_multiline() {
            self.ime_replace_text_in_range(None, "\n", window, cx);
            return TextInputKeyOutcome::edited();
        }
        if let Some(handler) = self.on_submit.clone() {
            let snapshot = self.buffer.text().to_owned();
            window.defer(cx, move |window, cx| {
                handler(&snapshot, window, cx);
            });
        }
        TextInputKeyOutcome::consumed_only()
    }

    fn handle_escape_key(&mut self, window: &mut Window, cx: &mut App) -> TextInputKeyOutcome {
        if self.buffer.is_multiline() {
            return TextInputKeyOutcome::default();
        }
        let Some(handler) = self.on_cancel.clone() else {
            return TextInputKeyOutcome::default();
        };
        window.defer(cx, move |window, cx| {
            handler(window, cx);
        });
        TextInputKeyOutcome::consumed_only()
    }

    fn delete_backward(&mut self, by_word: bool, window: &mut Window, cx: &mut App) -> bool {
        let range = if self.buffer.selected_range().is_empty() {
            let cursor = self.buffer.cursor_offset();
            let prev = if by_word {
                self.buffer.previous_word_boundary(cursor)
            } else {
                self.buffer.previous_boundary(cursor)
            };
            if prev == cursor {
                return false;
            }
            prev..cursor
        } else {
            self.buffer.selected_range()
        };
        let group = if !by_word && self.buffer.selected_range().is_empty() {
            EditGroup::DeleteBack
        } else {
            EditGroup::Other
        };
        self.buffer.replace_range(range, "", Some(group));
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        window.notify_text_input_changed(&self.focus_handle);
        self.fire_on_change(window, cx);
        true
    }

    fn delete_forward(&mut self, by_word: bool, window: &mut Window, cx: &mut App) -> bool {
        let range = if self.buffer.selected_range().is_empty() {
            let cursor = self.buffer.cursor_offset();
            let next = if by_word {
                self.buffer.next_word_boundary(cursor)
            } else {
                self.buffer.next_boundary(cursor)
            };
            if next == cursor {
                return false;
            }
            cursor..next
        } else {
            self.buffer.selected_range()
        };
        self.buffer.replace_range(range, "", Some(EditGroup::Other));
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        window.notify_text_input_changed(&self.focus_handle);
        self.fire_on_change(window, cx);
        true
    }

    fn move_vertical(&mut self, delta: isize, extend_selection: bool, window: &Window) {
        let cursor = self.buffer.cursor_offset();
        if let Some(TextInputLayout::MultiLine(ml)) = self.last_layout.as_ref()
            && ml.text.as_ref() == self.buffer.text()
        {
            if let Some((target, next_goal_x)) = ml.vertical_move(cursor, delta, self.goal_x) {
                self.goal_x = Some(next_goal_x);
                self.goal_col = None;
                self.step_cursor(target, extend_selection, false, window);
            } else {
                let edge = if delta < 0 { 0 } else { self.buffer.len() };
                self.step_cursor(edge, extend_selection, false, window);
            }
            return;
        }
        let (target, next_col) = if delta < 0 {
            self.buffer.logical_line_up(cursor, self.goal_col)
        } else {
            self.buffer.logical_line_down(cursor, self.goal_col)
        };
        self.goal_col = Some(next_col);
        self.goal_x = None;
        self.step_cursor(target, extend_selection, false, window);
    }

    fn step_cursor(
        &mut self,
        target: usize,
        extend_selection: bool,
        reset_goal: bool,
        window: &Window,
    ) {
        if extend_selection {
            self.buffer.select_to(target);
        } else {
            self.buffer.move_to(target);
        }
        if reset_goal {
            self.clear_vertical_goal();
        }
        self.reveal_cursor = true;
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.buffer.is_empty() {
            return 0;
        }
        let Some(bounds) = self.last_bounds else {
            return 0;
        };
        match self.last_layout.as_ref() {
            Some(TextInputLayout::SingleLine(line)) => {
                if position.y < bounds.top() {
                    return 0;
                }
                if position.y > bounds.bottom() {
                    return self.buffer.len();
                }
                let idx = line.closest_index_for_x(position.x - bounds.left() + self.scroll_x);
                if self.masked {
                    masked_to_raw_byte_offset(self.buffer.text(), idx)
                } else {
                    idx.min(self.buffer.len())
                }
            }
            Some(TextInputLayout::MultiLine(ml)) => ml
                .closest_index_for_point(position, bounds, self.scroll_y)
                .min(self.buffer.len()),
            None => 0,
        }
    }
}
