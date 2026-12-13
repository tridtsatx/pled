//! Lightweight single-line GPUI text input for prompts, overlays, and settings,
//! implemented as a thin wrapper around [`crate::widgets::TextInput`].

use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, EntityInputHandler, FocusHandle, Focusable, Pixels, Point, SharedString,
    UTF16Selection, Window,
};

use crate::widgets::{TextInput, TextInputHost, TextInputStyle};

/// Key context assigned to [`InlineInput`] so parent card and composer bindings stay isolated.
pub const INLINE_INPUT_KEY_CONTEXT: &str = "PromptInlineInput";

/// Single-line text input entity used inline inside prompt cards, overlays, and settings.
pub struct InlineInput {
    inner: TextInput,
    placeholder_key: Option<&'static str>,
    placeholder_generation: u64,
}

impl InlineInput {
    /// Creates an empty single-line input with `placeholder`.
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let inner = TextInput::new_with_focus(placeholder, false, cx.focus_handle())
            .style(TextInputStyle::Framed)
            .key_context(INLINE_INPUT_KEY_CONTEXT);
        Self {
            inner,
            placeholder_key: None,
            placeholder_generation: pled_harness_i18n::generation(),
        }
    }

    /// Keeps a translated placeholder current without replacing the input or its text.
    pub fn localized(key: &'static str, cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(pled_harness_i18n::tr(key), cx);
        input.placeholder_key = Some(key);
        input
    }

    /// Replaces only the placeholder, preserving the text, cursor and selection.
    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>) {
        let placeholder = placeholder.into();
        if self.inner.placeholder() != &placeholder {
            self.inner.set_placeholder(placeholder);
        }
    }

    /// Limits total character count when inserting or replacing text.
    pub fn max_chars(mut self, max_chars: usize) -> Self {
        self.inner = self.inner.max_chars(max_chars);
        self
    }

    /// Masks rendered text with bullet characters (`•`) and disables copy/cut to clipboard.
    pub fn masked(mut self, masked: bool) -> Self {
        self.inner = self.inner.masked(masked);
        self
    }

    /// Registers a handler invoked when `Enter` is pressed inside the input.
    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_submit(handler);
        self
    }

    /// Registers a handler invoked when `Escape` is pressed inside the input.
    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_cancel(handler);
        self
    }

    /// Registers a handler invoked whenever the text buffer changes.
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_change(handler);
        self
    }

    /// Returns the current text content.
    pub fn text(&self) -> &str {
        self.inner.text()
    }

    /// Replaces the text content programmatically and places the cursor at the end.
    pub fn set_text(&mut self, text: impl Into<String>, window: &Window, cx: &mut Context<Self>) {
        self.inner.set_text(text.into(), Some(window));
        cx.notify();
    }

    /// Clears the text buffer and resets selection and layout state.
    pub fn clear(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.inner.clear(Some(window));
        cx.notify();
    }

    /// Focuses this input inside `window`.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.inner.focus(window, cx);
    }
}

impl EntityInputHandler for InlineInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        self.inner.ime_text_for_range(range_utf16, actual_range)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.inner.ime_selected_text_range()
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inner.ime_set_selected_text_range(range_utf16, window);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.inner.ime_text_length_utf16()
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.inner.ime_marked_text_range()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inner.ime_unmark_text(window);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inner
            .ime_replace_text_in_range(range_utf16, new_text, window, cx);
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
        self.inner.ime_replace_and_mark_text_in_range(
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
        self.inner.ime_bounds_for_range(range_utf16, bounds)
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.inner
            .ime_selection_bounds_for_range(range_utf16, bounds)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.inner.ime_character_index_for_point(point)
    }
}

impl Focusable for InlineInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.inner.focus_handle(cx)
    }
}

impl TextInputHost for InlineInput {
    fn text_input(&self) -> &TextInput {
        &self.inner
    }

    fn text_input_mut(&mut self) -> &mut TextInput {
        &mut self.inner
    }
}

impl Render for InlineInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let generation = pled_harness_i18n::generation();
        if self.placeholder_generation != generation {
            self.placeholder_generation = generation;
            if let Some(key) = self.placeholder_key {
                self.set_placeholder(pled_harness_i18n::tr(key));
            }
        }
        self.inner.render_host(cx.entity(), window, cx)
    }
}
