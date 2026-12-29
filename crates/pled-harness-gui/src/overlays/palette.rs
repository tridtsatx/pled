//! Categorised fuzzy command palette modal (`Ctrl+K` / double `Shift`).

#[path = "palette/logic.rs"]
mod logic;
#[path = "palette/render.rs"]
mod render;

use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    Render, ScrollStrategy, SharedString, UniformListScrollHandle, Window, deferred, div, px,
    uniform_list,
};
use pled_harness_i18n::t;

use crate::icons::search_icon;
use crate::prompts::InlineInput;
use crate::theme::{ActiveTheme as _, Theme, ThemeMode};
use crate::widgets::Scrollbar;

use super::common::modal_dimensions;

use logic::ensure_theme_action;
pub use logic::{
    PaletteCategory, PaletteItem, RankedPaletteItem, cycle_palette_category, rank_palette_items,
    slash_command_palette_items, step_palette_selection,
};

/// Key context assigned to [`CommandPalette`] for keymap scoping.
pub const COMMAND_PALETTE_KEY_CONTEXT: &str = "CommandPalette";

pub(super) const PALETTE_ROW_HEIGHT: f32 = 32.0;

type SelectCallback = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Events emitted by [`CommandPalette`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandPaletteEvent {
    /// User chose item `id` via Enter or click.
    Selected(SharedString),
    /// User dismissed the palette via Esc or outside scrim click.
    Closed,
}

/// Modal categorised fuzzy command palette backed by `uniform_list`.
pub struct CommandPalette {
    pub(super) items: Vec<PaletteItem>,
    query: String,
    pub(super) active_category: Option<PaletteCategory>,
    pub(super) ranked: Vec<RankedPaletteItem>,
    pub(super) category_counts: Vec<(PaletteCategory, usize)>,
    pub(super) selected_index: usize,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    search_input: gpui::Entity<InlineInput>,
    scroll_handle: UniformListScrollHandle,
    on_select: Option<SelectCallback>,
    on_close: Option<CloseCallback>,
}

impl EventEmitter<CommandPaletteEvent> for CommandPalette {}

impl Focusable for CommandPalette {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl CommandPalette {
    /// Creates a command palette over `items` and focuses the search field.
    pub fn new(items: Vec<PaletteItem>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_query(items, "", window, cx)
    }

    /// Creates a command palette pre-populated with `initial_query`.
    pub fn with_query(
        mut items: Vec<PaletteItem>,
        initial_query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        ensure_theme_action(&mut items);
        let focus_handle = cx.focus_handle();
        let previous_focus = window.focused(cx);
        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();

        let search_input = cx.new(|cx| {
            let mut input = InlineInput::localized(
                pled_harness_i18n::key!("overlay-palette-search-placeholder"),
                cx,
            )
            .on_change(move |text, _window, cx| {
                if let Some(entity) = weak_change.upgrade() {
                    entity.update(cx, |this, cx| {
                        this.apply_query(text, cx);
                    });
                }
            })
            .on_submit(move |_text, window, cx| {
                if let Some(entity) = weak_submit.upgrade() {
                    entity.update(cx, |this, cx| {
                        this.activate_selected(window, cx);
                    });
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| {
                        this.close(window, cx);
                    });
                }
            });
            if !initial_query.is_empty() {
                input.set_text(initial_query, window, cx);
            }
            input
        });

        search_input.focus_handle(cx).focus(window, cx);

        let (ranked, category_counts) = rank_palette_items(&items, initial_query, None);
        Self {
            items,
            query: initial_query.to_owned(),
            active_category: None,
            ranked,
            category_counts,
            selected_index: 0,
            focus_handle,
            previous_focus,
            search_input,
            scroll_handle: UniformListScrollHandle::new(),
            on_select: None,
            on_close: None,
        }
    }

    /// Registers an optional selection callback alongside [`CommandPaletteEvent::Selected`].
    pub fn on_select(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Registers an optional close callback alongside [`CommandPaletteEvent::Closed`].
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Replaces the item catalog and recomputes ranking.
    pub fn set_items(&mut self, mut items: Vec<PaletteItem>, cx: &mut Context<Self>) {
        ensure_theme_action(&mut items);
        self.items = items;
        self.recompute(true, cx);
    }

    /// Updates the query text programmatically.
    pub fn set_query(&mut self, query: &str, window: &Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.set_text(query, window, cx));
        self.apply_query(query, cx);
    }

    /// Switches the active category filter (`None` for All).
    pub fn set_category(&mut self, category: Option<PaletteCategory>, cx: &mut Context<Self>) {
        if self.active_category != category {
            self.active_category = category;
            self.recompute(true, cx);
        }
    }

    /// Focuses the palette's search input.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.search_input.focus_handle(cx).focus(window, cx);
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn selected_index(&self) -> usize {
        self.selected_index
    }

    pub fn filtered_len(&self) -> usize {
        self.ranked.len()
    }

    pub fn active_category(&self) -> Option<PaletteCategory> {
        self.active_category
    }

    pub fn selected_item(&self) -> Option<&PaletteItem> {
        let ranked = self.ranked.get(self.selected_index)?;
        self.items.get(ranked.index)
    }

    fn apply_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query.to_owned();
            self.recompute(true, cx);
        }
    }

    fn recompute(&mut self, reset_selection: bool, cx: &mut Context<Self>) {
        let (ranked, category_counts) =
            rank_palette_items(&self.items, &self.query, self.active_category);
        self.ranked = ranked;
        self.category_counts = category_counts;
        if let Some(cat) = self.active_category
            && !self.category_counts.iter().any(|(c, _)| *c == cat)
        {
            self.active_category = None;
            let (all_ranked, all_counts) = rank_palette_items(&self.items, &self.query, None);
            self.ranked = all_ranked;
            self.category_counts = all_counts;
        }
        if reset_selection || self.selected_index >= self.ranked.len() {
            self.selected_index = 0;
            self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.ranked.len();
        if len == 0 {
            return;
        }
        let next = step_palette_selection(self.selected_index, len, delta);
        if next != self.selected_index {
            self.selected_index = next;
            self.scroll_handle
                .scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn jump_selection(&mut self, index: usize, cx: &mut Context<Self>) {
        let len = self.ranked.len();
        if len == 0 {
            return;
        }
        let next = index.min(len - 1);
        if next != self.selected_index {
            self.selected_index = next;
            self.scroll_handle
                .scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn cycle_category(&mut self, forward: bool, cx: &mut Context<Self>) {
        let available: Vec<PaletteCategory> =
            self.category_counts.iter().map(|(c, _)| *c).collect();
        let next = cycle_palette_category(self.active_category, &available, forward);
        self.set_category(next, cx);
    }

    pub(super) fn activate_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ranked) = self.ranked.get(index) else {
            return;
        };
        let Some(item) = self.items.get(ranked.index) else {
            return;
        };
        let id = item.id.clone();
        if id.as_ref() == "action:switch_theme" {
            let next_mode = match cx.theme().mode {
                ThemeMode::Dark => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
            };
            Theme::set_mode(next_mode, cx);
        }
        self.restore_focus(window, cx);
        cx.emit(CommandPaletteEvent::Selected(id.clone()));
        if let Some(cb) = self.on_select.clone() {
            cb(&id, window, cx);
        }
    }

    fn activate_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_index(self.selected_index, window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_focus(window, cx);
        cx.emit(CommandPaletteEvent::Closed);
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
        let mods = &ks.modifiers;
        match ks.key.as_str() {
            "up" => {
                self.move_selection(-1, cx);
                cx.stop_propagation();
            }
            "down" => {
                self.move_selection(1, cx);
                cx.stop_propagation();
            }
            "pageup" => {
                self.move_selection(-8, cx);
                cx.stop_propagation();
            }
            "pagedown" => {
                self.move_selection(8, cx);
                cx.stop_propagation();
            }
            "home" if mods.control || !self.search_input_focused(window, cx) => {
                self.jump_selection(0, cx);
                cx.stop_propagation();
            }
            "end" if mods.control || !self.search_input_focused(window, cx) => {
                self.jump_selection(self.ranked.len().saturating_sub(1), cx);
                cx.stop_propagation();
            }
            "tab" => {
                self.cycle_category(!mods.shift, cx);
                cx.stop_propagation();
            }
            "u" if mods.control && !mods.alt => {
                self.set_query("", window, cx);
                cx.stop_propagation();
            }
            "enter" => {
                self.activate_selected(window, cx);
                cx.stop_propagation();
            }
            "escape" => {
                self.close(window, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn search_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }
}

impl Render for CommandPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (modal_w, modal_max_h, top_pad) =
            modal_dimensions(crate::frame::size(window, cx), false);
        let count = self.ranked.len();
        let max_list_h = (f32::from(modal_max_h) - 132.0).clamp(120.0, 384.0);
        let list_h = (count as f32 * PALETTE_ROW_HEIGHT).clamp(PALETTE_ROW_HEIGHT, max_list_h);
        let result_label = t!("overlay-palette-result-count", count = count);

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .h(px(46.0))
            .px(theme.spacing.s12)
            .border_b(theme.borders.thin)
            .border_color(theme.line)
            .child(search_icon(theme.fg_faint, px(16.0)))
            .child(div().flex_1().min_w_0().child(self.search_input.clone()))
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_12)
                    .text_color(theme.fg_faint)
                    .child(result_label),
            );

        let tabs = render::render_category_tabs(self, &theme, cx);

        let body: AnyElement = if count == 0 {
            let trimmed = self.query.trim();
            let msg = if trimmed.is_empty() {
                t!("overlay-palette-empty")
            } else {
                t!("overlay-palette-no-matches", query = trimmed)
            };
            div()
                .p(theme.spacing.s16)
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(msg)
                .into_any_element()
        } else {
            let base_scroll = self.scroll_handle.0.borrow().base_handle.clone();
            let entity_id = cx.entity_id();
            let modal_w_px = f32::from(modal_w);
            let list = uniform_list(
                ("command-palette-list", entity_id),
                count,
                cx.processor(move |this, range: Range<usize>, _window, cx| {
                    let theme = cx.theme().clone();
                    range
                        .map(|ix| {
                            let ranked = this.ranked[ix].clone();
                            render::render_palette_row(this, ix, &ranked, modal_w_px, &theme, cx)
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.scroll_handle)
            .w_full()
            .h(px(list_h));

            div()
                .relative()
                .w_full()
                .p(theme.spacing.s4)
                .child(list)
                .child(Scrollbar::vertical(
                    ("palette-scrollbar", entity_id),
                    base_scroll,
                ))
                .into_any_element()
        };

        let footer = render::render_palette_footer(&theme);

        let modal = div()
            .id(("command-palette-modal", cx.entity_id()))
            .key_context(COMMAND_PALETTE_KEY_CONTEXT)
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
            .child(header)
            .child(tabs)
            .child(body)
            .child(footer);

        let scrim = div()
            .id(("command-palette-scrim", cx.entity_id()))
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
#[path = "palette_tests.rs"]
mod palette_tests;
