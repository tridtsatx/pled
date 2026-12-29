//! Modal editor for auto-wrapped large pasted-text attachments (`paste-N.txt`).
//!
//! Lets the user view and edit the pasted UTF-8 text, save changes back into the
//! chip, unwrap the text inline into the composer, or remove the attachment.
//! `Esc` (or clicking the scrim / close button) dismisses cleanly and restores
//! prior focus. Zero idle timers.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    MouseButton, Render, SharedString, Window, deferred, div, px,
};
use pled_harness_i18n::t;

use crate::composer::chips::{count_text_lines, format_pasted_meta, normalize_pasted_text};
use crate::icons::{file_text_icon, trash_icon, x_icon};
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonSize, ButtonVariant, IconButton, TextInput, TextInputStyle};

use super::common::modal_dimensions;

/// Key context assigned to [`PasteEditorOverlay`] for keymap scoping.
pub const PASTE_EDITOR_KEY_CONTEXT: &str = "PasteEditor";

type SaveCallback = Rc<dyn Fn(u64, &str, &mut Window, &mut App)>;
type ChipCallback = Rc<dyn Fn(u64, &mut Window, &mut App)>;
type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Events emitted by [`PasteEditorOverlay`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteEditorEvent {
    /// User saved edited text for `chip_id` (`Save` button or `Ctrl+Enter`).
    Saved { chip_id: u64, text: String },
    /// User requested unwrapping `chip_id` inline back into the composer.
    Unwrapped { chip_id: u64 },
    /// User requested removing `chip_id`.
    Removed { chip_id: u64 },
    /// User dismissed the editor without modifying the chip (`Esc`, `Cancel`, scrim).
    Closed,
}

/// Modal editor for inspecting and modifying a [`crate::composer::chips::AttachmentKind::PastedText`] chip.
pub struct PasteEditorOverlay {
    chip_id: u64,
    filename: SharedString,
    editor: Entity<TextInput>,
    line_count: usize,
    byte_count: usize,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    on_save: Option<SaveCallback>,
    on_unwrap: Option<ChipCallback>,
    on_remove: Option<ChipCallback>,
    on_close: Option<CloseCallback>,
}

impl EventEmitter<PasteEditorEvent> for PasteEditorOverlay {}

impl Focusable for PasteEditorOverlay {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PasteEditorOverlay {
    /// Creates a paste editor modal seeded with `chip_id`, `filename`, and `initial_text`.
    pub fn new(
        chip_id: u64,
        filename: impl Into<SharedString>,
        initial_text: impl AsRef<str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let previous_focus = window.focused(cx);
        let normalized = normalize_pasted_text(initial_text.as_ref());
        let line_count = count_text_lines(&normalized);
        let byte_count = normalized.len();
        let weak_change = cx.weak_entity();

        let editor = cx.new(|cx| {
            let mut input = TextInput::multi_line(t!("overlay-paste-editor-placeholder"), cx)
                .style(TextInputStyle::Bare)
                .key_context(PASTE_EDITOR_KEY_CONTEXT)
                .line_height(px(20.0))
                .min_height(px(200.0))
                .max_height(px(460.0))
                .on_change(move |text, _window, cx| {
                    if let Some(entity) = weak_change.upgrade() {
                        entity.update(cx, |this, cx| {
                            this.line_count = count_text_lines(text);
                            this.byte_count = text.len();
                            cx.notify();
                        });
                    }
                });
            input.set_text(&normalized, Some(window));
            input
        });
        editor.focus_handle(cx).focus(window, cx);

        Self {
            chip_id,
            filename: filename.into(),
            editor,
            line_count,
            byte_count,
            focus_handle,
            previous_focus,
            on_save: None,
            on_unwrap: None,
            on_remove: None,
            on_close: None,
        }
    }

    /// Registers a callback invoked when the user saves edited text.
    pub fn on_save(mut self, handler: impl Fn(u64, &str, &mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the user unwraps the paste inline into the composer.
    pub fn on_unwrap(mut self, handler: impl Fn(u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_unwrap = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the user removes the attachment chip.
    pub fn on_remove(mut self, handler: impl Fn(u64, &mut Window, &mut App) + 'static) -> Self {
        self.on_remove = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the modal is dismissed without saving.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Returns the attachment chip id currently being edited.
    pub fn chip_id(&self) -> u64 {
        self.chip_id
    }

    /// Returns the current buffer text.
    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).text().to_owned()
    }

    /// Focuses the multi-line text buffer.
    pub fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        self.editor.focus_handle(cx).focus(window, cx);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = normalize_pasted_text(self.editor.read(cx).text());
        if text.is_empty() {
            self.remove(window, cx);
            return;
        }
        let chip_id = self.chip_id;
        let on_save = self.on_save.clone();
        self.restore_focus(window, cx);
        cx.emit(PasteEditorEvent::Saved {
            chip_id,
            text: text.clone(),
        });
        if let Some(cb) = on_save {
            cb(chip_id, &text, window, cx);
        }
    }

    fn unwrap_inline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chip_id = self.chip_id;
        let on_unwrap = self.on_unwrap.clone();
        self.restore_focus(window, cx);
        cx.emit(PasteEditorEvent::Unwrapped { chip_id });
        if let Some(cb) = on_unwrap {
            cb(chip_id, window, cx);
        }
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chip_id = self.chip_id;
        let on_remove = self.on_remove.clone();
        self.restore_focus(window, cx);
        cx.emit(PasteEditorEvent::Removed { chip_id });
        if let Some(cb) = on_remove {
            cb(chip_id, window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_close = self.on_close.clone();
        self.restore_focus(window, cx);
        cx.emit(PasteEditorEvent::Closed);
        if let Some(cb) = on_close {
            cb(window, cx);
        }
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(prev) = self.previous_focus.take() {
            window.focus(&prev, cx);
        }
    }

    fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let mods = &ks.modifiers;
        let primary_mod = mods.control || mods.platform;

        if key == "escape" && !mods.modified() {
            self.close(window, cx);
            cx.stop_propagation();
        } else if key == "enter" && primary_mod && !mods.shift && !mods.alt {
            self.save(window, cx);
            cx.stop_propagation();
        }
    }
}

impl Render for PasteEditorOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let viewport = crate::frame::size(window, cx);
        let (modal_w, modal_max_h, top_pad) = modal_dimensions(viewport, true);
        let meta = format_pasted_meta(self.line_count, self.byte_count);

        let header = div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .px(theme.spacing.s16)
            .py(theme.spacing.s12)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .child(file_text_icon(theme.fg_dim, px(16.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(theme.spacing.s8)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(theme.font_sizes.fs_14)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.fg_strong)
                            .child(t!(
                                "overlay-paste-editor-title",
                                name = self.filename.as_ref()
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(theme.fonts.mono.clone())
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(meta),
                    ),
            )
            .child(
                IconButton::new("paste-editor-close", x_icon(theme.fg_dim, px(14.0)))
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close(window, cx);
                    })),
            );

        let body = div().flex_1().min_h_0().p(theme.spacing.s16).child(
            div()
                .size_full()
                .min_h(px(220.0))
                .p(theme.spacing.s12)
                .rounded(theme.radii.sm)
                .border(theme.borders.thin)
                .border_color(theme.line_strong)
                .bg(theme.surface)
                .font_family(theme.fonts.mono.clone())
                .text_size(theme.font_sizes.fs_13)
                .overflow_hidden()
                .child(self.editor.clone()),
        );

        let footer = div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s8)
            .px(theme.spacing.s16)
            .py(theme.spacing.s12)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(
                        Button::new("paste-editor-remove", t!("overlay-paste-editor-remove"))
                            .variant(ButtonVariant::Danger)
                            .size(ButtonSize::Sm)
                            .leading_icon(trash_icon(theme.red, px(13.0)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.remove(window, cx);
                            })),
                    )
                    .child(
                        Button::new("paste-editor-unwrap", t!("overlay-paste-editor-unwrap"))
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.unwrap_inline(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .child(
                        Button::new("paste-editor-cancel", t!("overlay-paste-editor-cancel"))
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .kbd("Esc")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close(window, cx);
                            })),
                    )
                    .child(
                        Button::new("paste-editor-save", t!("overlay-paste-editor-save"))
                            .primary()
                            .size(ButtonSize::Sm)
                            .kbd("Ctrl+Enter")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save(window, cx);
                            })),
                    ),
            );

        let modal = div()
            .id(("paste-editor-modal", cx.entity_id()))
            .key_context(PASTE_EDITOR_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(modal_w)
            .max_h(modal_max_h)
            .bg(theme.raised)
            .border(theme.borders.thin)
            .border_color(theme.line_strong)
            .rounded(theme.radii.lg)
            .shadow(vec![theme.shadow_modal.clone()])
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(footer);

        let scrim = div()
            .id("paste-editor-scrim")
            .occlude()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(top_pad)
            .px(theme.spacing.s16)
            .pb(theme.spacing.s16)
            .bg(theme.scrim)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close(window, cx);
                }),
            )
            .child(modal);

        deferred(scrim).with_priority(10).into_any_element()
    }
}
