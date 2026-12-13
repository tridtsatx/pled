//! Reusable GPUI single-line and multi-line text input core with IME
//! (`EntityInputHandler`), clipboard, word/line navigation, soft wrap,
//! auto-height scrolling, and a capped undo/redo ring. Zero idle timers.

#[path = "text_input_buffer.rs"]
mod buffer;
#[path = "text_input_element.rs"]
mod element;
#[path = "text_input_geometry.rs"]
mod geometry;
#[path = "text_input_ime.rs"]
mod ime;
#[path = "text_input_keys.rs"]
mod keys;
#[path = "text_input_nav.rs"]
mod nav;

use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, CursorStyle, Entity, FocusHandle, Focusable, MouseButton, MouseUpEvent,
    Pixels, SharedString, Window, div, px,
};

use crate::theme::ActiveTheme as _;

use buffer::DEFAULT_MULTILINE_MAX_HEIGHT;
use element::TextInputElement;
use geometry::TextInputLayout;

pub use buffer::{EditGroup, TextBuffer, UNDO_MAX_BYTES, UNDO_RING_CAP, clamp_char_boundary};
pub use element::TextInputHost;
pub use geometry::{
    RowSelectionSpan, VisualSubRow, clamp_auto_height, scroll_x_for_cursor, scroll_y_for_cursor,
    selection_spans_for_rows, vertical_row_step, visual_row_for_offset,
};
pub use keys::TextInputKeyOutcome;

/// Default key context assigned to standalone [`TextInput`] instances.
pub const DEFAULT_TEXT_INPUT_KEY_CONTEXT: &str = "TextInput";

type TextEventCallback = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type CancelCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Visual container chrome for [`TextInput::render_host`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextInputStyle {
    /// Bordered single-line input box matching `InlineInput` (28 px height, focus ring).
    #[default]
    Framed,
    /// Unframed transparent surface embedded inside a parent card (e.g. `Composer`).
    Bare,
}

/// Reusable single-line or soft-wrapped multi-line GPUI text input.
///
/// Caret rendering is strictly steady while focused (zero background blink timers).
pub struct TextInput {
    focus_handle: FocusHandle,
    buffer: TextBuffer,
    placeholder: SharedString,
    key_context: SharedString,
    style: TextInputStyle,
    masked: bool,
    text_size: Option<Pixels>,
    line_height: Pixels,
    min_height: Pixels,
    max_height: Pixels,
    last_layout: Option<TextInputLayout>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
    scroll_y: Pixels,
    reveal_cursor: bool,
    pending_ime_notify: bool,
    is_selecting: bool,
    goal_x: Option<Pixels>,
    goal_col: Option<usize>,
    on_submit: Option<TextEventCallback>,
    on_cancel: Option<CancelCallback>,
    on_change: Option<TextEventCallback>,
}

impl TextInput {
    /// Creates an empty framed single-line text input entity.
    pub fn single_line(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self::new_with_focus(placeholder, false, cx.focus_handle())
    }

    /// Creates an empty bare multi-line soft-wrapping text input entity (auto-height up to 240 px).
    pub fn multi_line(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self::new_with_focus(placeholder, true, cx.focus_handle())
    }

    /// Creates a [`TextInput`] backed by an externally allocated [`FocusHandle`],
    /// allowing wrapper entities (`InlineInput`, `Composer`) to share one entity and focus handle.
    pub fn new_with_focus(
        placeholder: impl Into<SharedString>,
        multiline: bool,
        focus_handle: FocusHandle,
    ) -> Self {
        let line_height = if multiline { px(21.0) } else { px(18.0) };
        let style = if multiline {
            TextInputStyle::Bare
        } else {
            TextInputStyle::Framed
        };
        Self {
            focus_handle,
            buffer: TextBuffer::new(multiline),
            placeholder: placeholder.into(),
            key_context: SharedString::new_static(DEFAULT_TEXT_INPUT_KEY_CONTEXT),
            style,
            masked: false,
            text_size: None,
            line_height,
            min_height: line_height,
            max_height: px(DEFAULT_MULTILINE_MAX_HEIGHT),
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.0),
            scroll_y: px(0.0),
            reveal_cursor: false,
            pending_ime_notify: false,
            is_selecting: false,
            goal_x: None,
            goal_col: None,
            on_submit: None,
            on_cancel: None,
            on_change: None,
        }
    }

    /// Limits total character count when inserting or replacing text.
    pub fn max_chars(mut self, max_chars: usize) -> Self {
        self.buffer.set_max_chars(Some(max_chars));
        self
    }

    /// Sets framed vs bare container chrome.
    pub fn style(mut self, style: TextInputStyle) -> Self {
        self.style = style;
        self
    }

    /// Masks rendered text with bullet characters (`•`) and disables copy/cut to clipboard.
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Returns whether this input masks displayed text.
    pub fn is_masked(&self) -> bool {
        self.masked
    }

    /// Overrides the GPUI key context string attached to the input container.
    pub fn key_context(mut self, key_context: impl Into<SharedString>) -> Self {
        self.key_context = key_context.into();
        self
    }

    /// Overrides the text font size (defaults to `fs_13` for single-line, `fs_14` for multi-line).
    pub fn text_size(mut self, size: Pixels) -> Self {
        self.text_size = Some(size);
        self
    }

    /// Overrides line height in pixels.
    pub fn line_height(mut self, height: Pixels) -> Self {
        self.line_height = height;
        if self.min_height < height {
            self.min_height = height;
        }
        self
    }

    /// Sets the minimum content height for multi-line auto-sizing.
    pub fn min_height(mut self, height: Pixels) -> Self {
        self.min_height = height;
        self
    }

    /// Sets the maximum content height before internal vertical scrolling begins.
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = height;
        self
    }

    /// Registers a handler invoked when `Enter` submits a single-line input.
    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    /// Registers a handler invoked when `Escape` cancels a single-line input.
    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    /// Registers a handler invoked whenever the text buffer changes via user input.
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn is_multiline(&self) -> bool {
        self.buffer.is_multiline()
    }

    pub fn placeholder(&self) -> &SharedString {
        &self.placeholder
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>) {
        self.placeholder = placeholder.into();
    }

    pub fn cursor_offset(&self) -> usize {
        self.buffer.cursor_offset()
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.buffer.selected_range()
    }

    pub fn focus_handle_ref(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn last_bounds(&self) -> Option<Bounds<Pixels>> {
        self.last_bounds
    }

    fn commit_paint(
        &mut self,
        layout: Option<TextInputLayout>,
        bounds: Bounds<Pixels>,
        scroll_x: Pixels,
        scroll_y: Pixels,
    ) {
        self.last_layout = layout;
        self.last_bounds = Some(bounds);
        self.scroll_x = scroll_x;
        self.scroll_y = scroll_y;
        self.reveal_cursor = false;
        self.pending_ime_notify = false;
    }

    /// Replaces the text programmatically, placing the caret at the end and resetting scroll.
    pub fn set_text(&mut self, text: impl AsRef<str>, window: Option<&Window>) {
        self.buffer.set_text(text.as_ref());
        self.scroll_x = px(0.0);
        self.scroll_y = px(0.0);
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        self.notify_ime_text_changed(window);
    }

    /// Clears the buffer and resets selection, scroll, and history.
    pub fn clear(&mut self, window: Option<&Window>) {
        self.set_text("", window);
    }

    /// Inserts `text` at the current caret/selection with undo support (used for Quote in reply).
    pub fn insert_text(&mut self, text: &str, window: Option<&Window>) {
        let range = self.buffer.selected_range();
        self.buffer
            .replace_range(range, text, Some(EditGroup::Other));
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        self.notify_ime_text_changed(window);
    }

    /// Replaces an explicit UTF-8 byte `range` with `text` and moves the caret to the end of it.
    pub fn replace_utf8_range(&mut self, range: Range<usize>, text: &str, window: Option<&Window>) {
        self.buffer
            .replace_range(range, text, Some(EditGroup::Other));
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        self.notify_ime_text_changed(window);
    }

    /// Focuses this text input in `window`.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Reverts the last recorded edit. Returns `true` if content changed.
    pub fn undo(&mut self, window: Option<&Window>) -> bool {
        if !self.buffer.undo() {
            return false;
        }
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        self.notify_ime_text_changed(window);
        true
    }

    /// Re-applies the last undone edit. Returns `true` if content changed.
    pub fn redo(&mut self, window: Option<&Window>) -> bool {
        if !self.buffer.redo() {
            return false;
        }
        self.reveal_cursor = true;
        self.clear_vertical_goal();
        self.notify_ime_text_changed(window);
        true
    }

    /// Builds the custom painting `Element` for any [`TextInputHost`].
    pub(crate) fn render_element<V: TextInputHost>(
        &self,
        entity: Entity<V>,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme();
        TextInputElement::new(
            entity,
            theme.fg_dim,
            theme.sel,
            theme.accent,
            theme.scrollbar_thumb(false),
            theme.radii.sm,
        )
    }

    /// Renders a complete interactive container + text element for `entity`
    /// (used by standalone `Entity<TextInput>` and `InlineInput`).
    pub fn render_host<V: TextInputHost>(
        &mut self,
        entity: Entity<V>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let focused = self.focus_handle.is_focused(window);
        let focus_shadow = theme.focus_ring_shadow();
        let default_font_size = if self.buffer.is_multiline() {
            theme.font_sizes.fs_14
        } else {
            theme.font_sizes.fs_13
        };
        let font_size = self.text_size.unwrap_or(default_font_size);
        let framed = self.style == TextInputStyle::Framed;
        let is_multiline = self.buffer.is_multiline();

        div()
            .id(("text-input", cx.entity_id()))
            .key_context(self.key_context.as_ref())
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(|host: &mut V, event, window, cx| {
                let outcome = host.text_input_mut().handle_key_down(event, window, cx);
                if outcome.consumed {
                    cx.stop_propagation();
                }
                if outcome.text_changed || outcome.selection_changed {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|host: &mut V, event, window, cx| {
                    host.text_input_mut().handle_mouse_down(event, window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|host: &mut V, _: &MouseUpEvent, _, _| {
                    host.text_input_mut().handle_mouse_up();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|host: &mut V, _: &MouseUpEvent, _, _| {
                    host.text_input_mut().handle_mouse_up();
                }),
            )
            .on_mouse_move(cx.listener(|host: &mut V, event, window, cx| {
                if host.text_input_mut().handle_mouse_move(event, window) {
                    cx.notify();
                }
            }))
            .when(is_multiline, |this| {
                this.on_scroll(cx.listener(|host: &mut V, event, _window, cx| {
                    if host.text_input_mut().handle_scroll(event) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
            })
            .flex()
            .flex_row()
            .when(!is_multiline, |this| this.items_center())
            .w_full()
            .text_size(font_size)
            .line_height(self.line_height)
            .text_color(if framed { theme.fg } else { theme.fg_strong })
            .overflow_hidden()
            .when(framed, |this| {
                let input = &theme.components.input;
                this.h(input.height)
                    .px(input.pad_x)
                    .rounded(input.radius)
                    .border(input.border_width)
                    .border_color(if focused {
                        theme.focus
                    } else {
                        theme.line_strong
                    })
                    .bg(input.bg)
                    .when(focused, |el| el.shadow(vec![focus_shadow]))
            })
            .child(self.render_element(entity, cx))
    }

    fn clear_vertical_goal(&mut self) {
        self.goal_x = None;
        self.goal_col = None;
    }

    fn notify_ime_text_changed(&mut self, window: Option<&Window>) {
        if let Some(window) = window {
            window.notify_text_input_changed(&self.focus_handle);
            self.pending_ime_notify = false;
        } else {
            self.pending_ime_notify = true;
        }
    }

    fn fire_on_change(&self, window: &mut Window, cx: &mut App) {
        if let Some(handler) = self.on_change.clone() {
            let snapshot = self.buffer.text().to_owned();
            window.defer(cx, move |window, cx| {
                handler(&snapshot, window, cx);
            });
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInputHost for TextInput {
    fn text_input(&self) -> &TextInput {
        self
    }

    fn text_input_mut(&mut self) -> &mut TextInput {
        self
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_host(cx.entity(), window, cx)
    }
}

/// Replaces every scalar value in `raw` with a bullet (`•`) for masked secret rendering.
pub(crate) fn mask_text_for_display(raw: &str) -> String {
    const BULLET: char = '\u{2022}';
    let mut out = String::with_capacity(raw.chars().count() * BULLET.len_utf8());
    for _ in raw.chars() {
        out.push(BULLET);
    }
    out
}

/// Maps a UTF-8 byte offset in `raw` to the corresponding byte offset in [`mask_text_for_display`].
pub(crate) fn raw_to_masked_byte_offset(raw: &str, raw_offset: usize) -> usize {
    const BULLET_LEN: usize = '\u{2022}'.len_utf8();
    let clamped = clamp_char_boundary(raw, raw_offset);
    raw[..clamped].chars().count() * BULLET_LEN
}

/// Maps a UTF-8 byte offset in [`mask_text_for_display`] back to the corresponding byte offset in `raw`.
pub(crate) fn masked_to_raw_byte_offset(raw: &str, masked_offset: usize) -> usize {
    const BULLET_LEN: usize = '\u{2022}'.len_utf8();
    let char_idx = masked_offset / BULLET_LEN;
    raw.char_indices()
        .nth(char_idx)
        .map_or(raw.len(), |(idx, _)| idx)
}

#[cfg(test)]
#[path = "text_input_tests.rs"]
mod text_input_tests;
