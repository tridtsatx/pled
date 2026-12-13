//! A text field built on GPUI's `EntityInputHandler`: everything the soft keyboard sends
//! (commit, composition, autocorrect, delete, selection moves) reaches it through the
//! platform's input handler.
//!
//! One line, or a wrapping box that grows to `max_lines` and then scrolls to keep the cursor in
//! view. A tap places the cursor; there is no drag selection.

use std::ops::Range;

use gpui::{
    App, Autocapitalize, Bounds, Context, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, MouseButton, MouseDownEvent, Pixels, Point, Render, SharedString, TextInputAction,
    TextInputConfiguration, UTF16Selection, Window, actions, div, point, prelude::*, px,
};

use super::text_field_element::{FieldElement, Layout};
use super::theme;

actions!(
    text_field,
    [Backspace, Delete, Left, Right, Home, End, Enter]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("backspace", Backspace, Some("TextField")),
        gpui::KeyBinding::new("delete", Delete, Some("TextField")),
        gpui::KeyBinding::new("left", Left, Some("TextField")),
        gpui::KeyBinding::new("right", Right, Some("TextField")),
        gpui::KeyBinding::new("home", Home, Some("TextField")),
        gpui::KeyBinding::new("end", End, Some("TextField")),
        gpui::KeyBinding::new("enter", Enter, Some("TextField")),
    ]);
}

pub struct FieldConfig {
    pub placeholder: &'static str,
    /// Long lines wrap and the field grows with them (up to `max_lines`); otherwise it is one
    /// line that scrolls sideways.
    pub wrap: bool,
    pub max_lines: usize,
    /// The Enter key starts a new line; otherwise it submits.
    pub newlines: bool,
    pub autocorrect: bool,
    pub capitalize: Autocapitalize,
}

pub enum FieldEvent {
    Changed,
    Submit,
}

impl EventEmitter<FieldEvent> for TextField {}

pub struct TextField {
    focus: FocusHandle,
    pub(super) content: String,
    /// Byte offsets into `content`.
    pub(super) selected: Range<usize>,
    reversed: bool,
    pub(super) marked: Option<Range<usize>>,
    pub(super) config: FieldConfig,
    /// What the last paint laid out, for hit testing and the IME's geometry queries.
    layout: Option<Layout>,
    /// How far the content is scrolled to keep the cursor visible.
    pub(super) scroll: Point<Pixels>,
}

impl TextField {
    pub fn new(config: FieldConfig, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            content: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            config,
            layout: None,
            scroll: Point::default(),
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn placeholder(&self) -> SharedString {
        self.config.placeholder.into()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    pub(super) fn focus_handle_for_paint(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Inserts at the cursor, as typing would.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, text, window, cx);
    }

    /// Replaces everything and puts the cursor at the end.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = 0..self.content.len();
        let end = self.splice(range, text);
        self.selected = end..end;
        self.reversed = false;
        self.marked = None;
        self.scroll = Point::default();
        self.changed(window, cx);
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    pub(super) fn cursor_offset(&self) -> usize {
        self.cursor()
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn previous(&self, offset: usize) -> usize {
        self.content[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next(&self, offset: usize) -> usize {
        self.content[offset..]
            .chars()
            .next()
            .map_or(offset, |ch| offset + ch.len_utf8())
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.selected = self.previous(self.cursor())..self.cursor();
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.selected = self.cursor()..self.next(self.cursor());
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let target = if self.selected.is_empty() {
            self.previous(self.cursor())
        } else {
            self.selected.start
        };
        self.move_to(target, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let target = if self.selected.is_empty() {
            self.next(self.cursor())
        } else {
            self.selected.end
        };
        self.move_to(target, window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.config.newlines {
            self.replace_text_in_range(None, "\n", window, cx);
        } else {
            cx.emit(FieldEvent::Submit);
        }
    }

    fn on_tap(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        window.request_virtual_keyboard();
        let index = self.index_at(event.position);
        self.move_to(index, window, cx);
        cx.stop_propagation();
    }

    /// The byte offset nearest to a window position.
    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some(layout) = &self.layout else {
            return self.content.len();
        };
        let local = position - layout.bounds.origin + self.scroll;
        let mut top = Pixels::ZERO;
        for (start, line) in &layout.lines {
            let height = line.size(layout.line_height).height;
            if local.y < top + height {
                let offset = line
                    .closest_index_for_position(point(local.x, local.y - top), layout.line_height)
                    .unwrap_or_else(|offset| offset);
                return start + offset;
            }
            top += height;
        }
        self.content.len()
    }

    pub(super) fn set_layout(&mut self, layout: Layout) {
        self.layout = Some(layout);
    }

    fn utf16_offset(&self, byte: usize) -> usize {
        self.content[..byte.min(self.content.len())]
            .encode_utf16()
            .count()
    }

    fn byte_offset(&self, utf16: usize) -> usize {
        let mut units = 0;
        for (index, ch) in self.content.char_indices() {
            if units >= utf16 {
                return index;
            }
            units += ch.len_utf16();
        }
        self.content.len()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16_offset(range.start)..self.utf16_offset(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.byte_offset(range.start)..self.byte_offset(range.end)
    }

    /// Replaces `range`, keeping a one-line field free of line breaks.
    fn splice(&mut self, range: Range<usize>, text: &str) -> usize {
        let text = if self.config.newlines {
            text.to_string()
        } else {
            text.replace(['\n', '\r'], " ")
        };
        self.content.replace_range(range.clone(), &text);
        range.start + text.len()
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        *adjusted = Some(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let end = self.splice(range, text);
        self.selected = end..end;
        self.reversed = false;
        self.marked = None;
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let start = range.start;
        let end = self.splice(range, text);
        self.marked = (end > start).then_some(start..end);
        // The selection is relative to the inserted text.
        self.selected = match selected_utf16 {
            Some(selected) => {
                let base = self.utf16_offset(start);
                self.byte_offset(base + selected.start)..self.byte_offset(base + selected.end)
            }
            None => end..end,
        };
        self.reversed = false;
        self.changed(window, cx);
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.range_from_utf16(&range_utf16);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.utf16_offset(self.index_at(position)))
    }

    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        TextInputConfiguration {
            autocorrect: self.config.autocorrect,
            autocapitalize: self.config.capitalize,
            suggestions: self.config.autocorrect,
            input_action: if self.config.newlines {
                TextInputAction::Enter
            } else {
                TextInputAction::Done
            },
        }
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("TextField")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::enter))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_tap))
            .w_full()
            .flex_none()
            .px(px(12.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(if self.focus.is_focused(window) {
                theme::focus()
            } else {
                theme::line()
            })
            .bg(theme::surface())
            .text_size(px(theme::BODY_SIZE))
            .line_height(px(24.))
            .overflow_hidden()
            .child(FieldElement { field: cx.entity() })
    }
}

/// A field entity, as the screens create them.
pub fn field(config: FieldConfig, cx: &mut App) -> Entity<TextField> {
    cx.new(|cx| TextField::new(config, cx))
}
