//! Filterable keyboard shortcuts sheet modal arranged as a responsive section grid.

#[path = "shortcuts/logic.rs"]
mod logic;

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, MouseButton, Render, ScrollHandle, Window, deferred, div, px,
};
use pled_harness_i18n::t;

use crate::icons::{keyboard_icon, search_icon, x_icon};
use crate::prompts::InlineInput;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{ButtonSize, IconButton, Kbd, KbdGroup, Scrollbar};

use super::common::{highlighted_text, modal_dimensions};

pub use logic::{FilteredShortcutEntry, FilteredShortcutSection, ShortcutEntry, filter_shortcuts};

/// Keybinding context pushed on the modal root of [`ShortcutsSheet`].
pub const SHORTCUTS_SHEET_KEY_CONTEXT: &str = "ShortcutsSheet";

type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Events emitted by [`ShortcutsSheet`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutsSheetEvent {
    /// User dismissed the sheet via `Esc`, close button, or outside click.
    Closed,
}

/// Filterable keyboard shortcuts modal sheet (`Ctrl+/` or `?`).
pub struct ShortcutsSheet {
    entries: Vec<ShortcutEntry>,
    query: String,
    sections: Vec<FilteredShortcutSection>,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    filter_input: Entity<InlineInput>,
    scroll_handle: ScrollHandle,
    on_close: Option<CloseCallback>,
}

impl EventEmitter<ShortcutsSheetEvent> for ShortcutsSheet {}

impl Focusable for ShortcutsSheet {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ShortcutsSheet {
    /// Creates a shortcuts sheet over `entries` and focuses the filter box.
    pub fn new(entries: Vec<ShortcutEntry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let previous_focus = window.focused(cx);
        let weak_change = cx.weak_entity();
        let weak_cancel = weak_change.clone();

        let filter_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("overlay-shortcuts-filter-placeholder"),
                cx,
            )
            .on_change(move |text, _window, cx| {
                if let Some(entity) = weak_change.upgrade() {
                    entity.update(cx, |this, cx| this.apply_query(text, cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| this.close(window, cx));
                }
            })
        });

        filter_input.focus_handle(cx).focus(window, cx);

        let sections = filter_shortcuts(&entries, "");
        Self {
            entries,
            query: String::new(),
            sections,
            focus_handle,
            previous_focus,
            filter_input,
            scroll_handle: ScrollHandle::new(),
            on_close: None,
        }
    }

    /// Registers a close callback alongside [`ShortcutsSheetEvent::Closed`].
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Replaces the displayed shortcut entries and re-applies the active filter.
    pub fn set_entries(&mut self, entries: Vec<ShortcutEntry>, cx: &mut Context<Self>) {
        self.entries = entries;
        self.sections = filter_shortcuts(&self.entries, &self.query);
        cx.notify();
    }

    /// Updates the filter query programmatically.
    pub fn set_query(&mut self, query: &str, window: &Window, cx: &mut Context<Self>) {
        self.filter_input
            .update(cx, |input, cx| input.set_text(query, window, cx));
        self.apply_query(query, cx);
    }

    /// Focuses the filter field.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.filter_input.focus_handle(cx).focus(window, cx);
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn sections(&self) -> &[FilteredShortcutSection] {
        &self.sections
    }

    pub fn total_matching(&self) -> usize {
        self.sections.iter().map(|s| s.items.len()).sum()
    }

    fn apply_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query.to_owned();
            self.sections = filter_shortcuts(&self.entries, &self.query);
            cx.notify();
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_focus(window, cx);
        cx.emit(ShortcutsSheetEvent::Closed);
        if let Some(cb) = self.on_close.clone() {
            cb(window, cx);
        }
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(prev) = self.previous_focus.take()
            && self.focus_handle.contains_focused(window, cx)
        {
            window.focus(&prev, cx);
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        if ks.key == "escape" && !ks.modifiers.modified() {
            self.close(window, cx);
            cx.stop_propagation();
        } else if ks.key == "u" && ks.modifiers.control && !ks.modifiers.alt {
            self.set_query("", window, cx);
            cx.stop_propagation();
        }
    }

    fn render_section(&self, section: &FilteredShortcutSection, theme: &Theme) -> AnyElement {
        let rows = section.items.iter().filter_map(|item| {
            let entry = self.entries.get(item.entry_index)?;
            let label_el = highlighted_text(entry.label.clone(), &item.label_highlights, theme);

            let mut chord_elements: Vec<AnyElement> = Vec::new();
            for (ix, chord) in entry.chords.iter().enumerate() {
                if ix > 0 {
                    chord_elements.push(
                        div()
                            .text_size(theme.font_sizes.fs_11)
                            .text_color(theme.fg_faint)
                            .child(t!("overlay-shortcuts-chord-or"))
                            .into_any_element(),
                    );
                }
                chord_elements.push(KbdGroup::new(chord.iter().cloned()).into_any_element());
            }

            Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s8)
                    .min_h(theme.layout.row_h)
                    .py(px(3.0))
                    .border_b(theme.borders.thin)
                    .border_color(theme.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.font_sizes.fs_13)
                            .text_color(theme.fg)
                            .child(label_el),
                    )
                    .when_some(entry.note.clone(), |this, note| {
                        this.child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme.font_sizes.fs_11)
                                .text_color(theme.fg_faint)
                                .child(note),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_shrink_0()
                            .gap(theme.spacing.s4)
                            .children(chord_elements),
                    ),
            )
        });

        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .mb(theme.spacing.s6)
                    .text_size(theme.font_sizes.fs_12)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_dim)
                    .child(section.section.clone()),
            )
            .children(rows)
            .into_any_element()
    }
}

impl Render for ShortcutsSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_id = cx.entity_id();
        let theme = cx.theme();
        let viewport = crate::frame::size(window, cx);
        let cols: u16 = if f32::from(viewport.width) >= 720.0 {
            2
        } else {
            1
        };
        let (modal_w, modal_max_h, top_pad) = modal_dimensions(viewport, true);
        let match_count = self.total_matching();
        let count_label = t!("overlay-shortcuts-count", count = match_count);

        let title_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .h(px(44.0))
            .px(theme.spacing.s16)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .child(keyboard_icon(theme.accent_text, px(16.0)))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(theme.font_sizes.fs_14)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.fg_strong)
                    .child(t!("overlay-shortcuts-title")),
            )
            .child(div().flex_1())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(t!("overlay-shortcuts-rebind-hint")),
            )
            .child(
                IconButton::new(("sc-close", entity_id), x_icon(theme.fg_dim, px(14.0)))
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close(window, cx);
                    })),
            );

        let filter_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .h(px(42.0))
            .px(theme.spacing.s16)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .child(search_icon(theme.fg_faint, px(15.0)))
            .child(div().flex_1().min_w_0().child(self.filter_input.clone()))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(count_label),
            );

        let body_max_h = (f32::from(modal_max_h) - 124.0).clamp(160.0, 520.0);
        let body: AnyElement = if self.sections.is_empty() {
            let trimmed = self.query.trim();
            let msg = if trimmed.is_empty() {
                t!("overlay-shortcuts-empty")
            } else {
                t!("overlay-shortcuts-no-matches", query = trimmed)
            };
            div()
                .p(theme.spacing.s16)
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(msg)
                .into_any_element()
        } else {
            let section_cards: Vec<AnyElement> = self
                .sections
                .iter()
                .map(|section| self.render_section(section, theme))
                .collect();

            div()
                .relative()
                .w_full()
                .min_h(px(0.0))
                .child(
                    div()
                        .id(("sc-scroll-grid", entity_id))
                        .w_full()
                        .max_h(px(body_max_h))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll_handle)
                        .p(theme.spacing.s16)
                        .child(
                            div()
                                .grid()
                                .grid_cols(cols)
                                .gap(theme.spacing.s24)
                                .children(section_cards),
                        ),
                )
                .child(Scrollbar::vertical(
                    ("sc-scrollbar", entity_id),
                    self.scroll_handle.clone(),
                ))
                .into_any_element()
        };

        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s12)
            .min_h(px(34.0))
            .px(theme.spacing.s16)
            .py(theme.spacing.s6)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .text_size(theme.font_sizes.fs_11)
            .text_color(theme.fg_faint)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s4)
                    .child(Kbd::literal("Ctrl+U"))
                    .child(t!("overlay-shortcuts-footer-clear-filter")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s4)
                    .child(Kbd::new("Esc"))
                    .child(t!("overlay-shortcuts-footer-close")),
            );

        let modal = div()
            .id(("shortcuts-sheet-modal", entity_id))
            .key_context(SHORTCUTS_SHEET_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .occlude()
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
            .child(title_bar)
            .child(filter_bar)
            .child(body)
            .child(footer);

        let scrim = div()
            .id(("shortcuts-sheet-scrim", entity_id))
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(top_pad)
            .bg(theme.scrim)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(modal);

        deferred(scrim).with_priority(10)
    }
}

#[cfg(test)]
#[path = "shortcuts_tests.rs"]
mod shortcuts_tests;
