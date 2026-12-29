//! Fuzzy prompt history search modal powered by workspace `nucleo-matcher`.
//!
//! Uses a single reused `Matcher` and UTF-32 scratch buffer to keep filtering fast
//! across [`MAX_PROMPT_HISTORY_ENTRIES`] × [`MAX_PROMPT_HISTORY_ENTRY_BYTES`] entries
//! without calling `model_catalog::best_alignment`. Highlight indices are computed
//! only for the top [`MAX_PROMPT_HISTORY_RESULTS`] winners. Zero idle timers.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, MouseButton, Render, ScrollHandle, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, deferred, div, px, uniform_list,
};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use pled_harness_app::state::history_store::{ENTRY_MAX_BYTES, FILE_MAX_ENTRIES};
use pled_harness_i18n::t;

use crate::icons::{clock_icon, search_icon, x_icon};
use crate::prompts::InlineInput;
use crate::theme::{ActiveTheme as _, Theme};
use crate::widgets::{IconButton, Kbd, Scrollbar};

use super::common::{highlighted_text, modal_dimensions};

/// Key context assigned to [`PromptHistoryOverlay`] for keymap scoping.
pub const PROMPT_HISTORY_KEY_CONTEXT: &str = "PromptHistory";

/// Maximum history entries retained in memory (aligned with `history_store::FILE_MAX_ENTRIES`).
pub const MAX_PROMPT_HISTORY_ENTRIES: usize = FILE_MAX_ENTRIES;

/// Maximum UTF-8 byte length per entry (aligned with `history_store::ENTRY_MAX_BYTES`).
pub const MAX_PROMPT_HISTORY_ENTRY_BYTES: usize = ENTRY_MAX_BYTES;

/// Maximum ranked rows displayed in the virtualized results list.
pub const MAX_PROMPT_HISTORY_RESULTS: usize = 200;

const ROW_HEIGHT: f32 = 32.0;
const ROW_PREVIEW_MAX_CHARS: usize = 180;

type SelectCallback = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Events emitted by [`PromptHistoryOverlay`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptHistoryEvent {
    /// User confirmed a prompt entry (`Enter` or row click).
    Selected(String),
    /// User dismissed the modal (`Esc` or scrim click).
    Closed,
}

/// One ranked match produced by [`filter_history_entries`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedHistoryEntry {
    /// Index into the normalized newest-first entries slice.
    pub entry_index: usize,
    /// `nucleo-matcher` score (`0` when the query is empty).
    pub score: u32,
    /// Single-line collapsed snippet rendered in the virtualized list.
    pub preview: String,
    /// Coalesced UTF-8 byte ranges highlighting the query inside `preview`.
    pub highlights: Vec<Range<usize>>,
}

/// Deduplicates `entries` (keeping the first/newest occurrence), drops empty or
/// oversized (`> MAX_PROMPT_HISTORY_ENTRY_BYTES`) entries, and caps the list to
/// [`MAX_PROMPT_HISTORY_ENTRIES`].
pub fn normalize_history_entries(entries: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(entries.len().min(MAX_PROMPT_HISTORY_ENTRIES));
    for entry in entries {
        if out.len() >= MAX_PROMPT_HISTORY_ENTRIES {
            break;
        }
        if entry.trim().is_empty() || entry.len() > MAX_PROMPT_HISTORY_ENTRY_BYTES {
            continue;
        }
        if seen.insert(entry.clone()) {
            out.push(entry);
        }
    }
    out
}

/// Collapses whitespace into single spaces and caps the snippet at [`ROW_PREVIEW_MAX_CHARS`].
pub fn collapse_preview(text: &str) -> String {
    let mut out = String::new();
    let mut chars = 0usize;
    let mut truncated = false;
    let mut pending_space = false;

    for ch in text.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            if chars >= ROW_PREVIEW_MAX_CHARS {
                truncated = true;
                break;
            }
            out.push(' ');
            chars += 1;
            pending_space = false;
        }
        if chars >= ROW_PREVIEW_MAX_CHARS {
            truncated = true;
            break;
        }
        out.push(ch);
        chars += 1;
    }
    if truncated {
        out.push('…');
    }
    out
}

/// Filters and ranks newest-first `entries` against `query` using `nucleo-matcher`.
///
/// Ties break by recency (smaller `entry_index` first). Highlight ranges are
/// computed only for the top `limit` winners.
pub fn filter_history_entries(
    entries: &[String],
    query: &str,
    limit: usize,
) -> Vec<RankedHistoryEntry> {
    if limit == 0 || entries.is_empty() {
        return Vec::new();
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return entries
            .iter()
            .enumerate()
            .take(limit)
            .map(|(entry_index, entry)| RankedHistoryEntry {
                entry_index,
                score: 0,
                preview: collapse_preview(entry),
                highlights: Vec::new(),
            })
            .collect();
    }

    let pattern = Pattern::parse(trimmed, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut utf32_buf = Vec::new();
    let mut scored: Vec<(u32, usize)> = Vec::new();

    for (entry_index, entry) in entries.iter().enumerate() {
        if let Some(score) = pattern.score(Utf32Str::new(entry, &mut utf32_buf), &mut matcher) {
            scored.push((score, entry_index));
        }
    }
    scored.sort_unstable_by_key(|&(score, idx)| (Reverse(score), idx));
    scored.truncate(limit);

    let mut idx_buf: Vec<u32> = Vec::new();
    scored
        .into_iter()
        .map(|(score, entry_index)| {
            let preview = collapse_preview(&entries[entry_index]);
            idx_buf.clear();
            let highlights = pattern
                .indices(
                    Utf32Str::new(&preview, &mut utf32_buf),
                    &mut matcher,
                    &mut idx_buf,
                )
                .map(|_| {
                    idx_buf.sort_unstable();
                    idx_buf.dedup();
                    char_indices_to_byte_ranges(&preview, &idx_buf)
                })
                .unwrap_or_default();
            RankedHistoryEntry {
                entry_index,
                score,
                preview,
                highlights,
            }
        })
        .collect()
}

/// Steps the highlighted row index by `delta`, wrapping around `0..len`.
pub fn step_history_selection(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let idx = current.min(len - 1) as isize;
    let total = len as isize;
    (idx + delta).rem_euclid(total) as usize
}

fn char_indices_to_byte_ranges(text: &str, indices: &[u32]) -> Vec<Range<usize>> {
    let mut wanted = indices.iter().copied().peekable();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (char_index, (start, ch)) in text.char_indices().enumerate() {
        let char_pos = char_index as u32;
        match wanted.peek() {
            Some(&next) if next == char_pos => {
                wanted.next();
            }
            Some(_) => continue,
            None => break,
        }
        let end = start + ch.len_utf8();
        match ranges.last_mut() {
            Some(prev) if prev.end == start => prev.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}

/// Modal fuzzy prompt history picker backed by `uniform_list` and a scrollable preview pane.
pub struct PromptHistoryOverlay {
    entries: Vec<String>,
    query: String,
    ranked: Vec<RankedHistoryEntry>,
    selected_index: usize,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    search_input: Entity<InlineInput>,
    list_scroll: UniformListScrollHandle,
    preview_scroll: ScrollHandle,
    on_select: Option<SelectCallback>,
    on_close: Option<CloseCallback>,
}

impl EventEmitter<PromptHistoryEvent> for PromptHistoryOverlay {}

impl Focusable for PromptHistoryOverlay {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PromptHistoryOverlay {
    /// Creates a prompt history overlay from newest-first `entries`.
    pub fn new(
        entries_newest_first: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let entries = normalize_history_entries(entries_newest_first);
        let ranked = filter_history_entries(&entries, "", MAX_PROMPT_HISTORY_RESULTS);
        let focus_handle = cx.focus_handle();
        let previous_focus = window.focused(cx);

        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        let search_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("overlay-history-search-placeholder"),
                cx,
            )
            .on_change(move |text, _window, cx| {
                if let Some(entity) = weak_change.upgrade() {
                    entity.update(cx, |this, cx| this.apply_query(text, cx));
                }
            })
            .on_submit(move |_text, window, cx| {
                if let Some(entity) = weak_submit.upgrade() {
                    entity.update(cx, |this, cx| this.confirm_selected(window, cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| this.close(window, cx));
                }
            })
        });
        search_input.focus_handle(cx).focus(window, cx);

        Self {
            entries,
            query: String::new(),
            ranked,
            selected_index: 0,
            focus_handle,
            previous_focus,
            search_input,
            list_scroll: UniformListScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            on_select: None,
            on_close: None,
        }
    }

    /// Creates a prompt history overlay from oldest-first entries (e.g. `history_store::load`).
    pub fn from_oldest_first(
        mut entries: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        entries.reverse();
        Self::new(entries, window, cx)
    }

    /// Registers a callback invoked when the user confirms a prompt entry.
    pub fn on_select(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the modal is dismissed without selecting.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Replaces the entry list (newest first) and re-runs the current query.
    pub fn set_entries(&mut self, entries_newest_first: Vec<String>, cx: &mut Context<Self>) {
        self.entries = normalize_history_entries(entries_newest_first);
        self.ranked =
            filter_history_entries(&self.entries, &self.query, MAX_PROMPT_HISTORY_RESULTS);
        self.selected_index = 0;
        self.scroll_to_selected();
        cx.notify();
    }

    /// Returns the active filter query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Returns the current ranked rows.
    pub fn results(&self) -> &[RankedHistoryEntry] {
        &self.ranked
    }

    /// Returns the index of the highlighted row inside [`Self::results`].
    pub fn selected_index(&self) -> usize {
        self.selected_index
    }

    /// Returns the full text of the highlighted prompt entry, if any.
    pub fn selected_entry(&self) -> Option<&str> {
        let ranked = self.ranked.get(self.selected_index)?;
        self.entries.get(ranked.entry_index).map(String::as_str)
    }

    /// Focuses the modal search input.
    pub fn focus_search(&self, window: &mut Window, cx: &mut App) {
        self.search_input.focus_handle(cx).focus(window, cx);
    }

    fn apply_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query == query {
            return;
        }
        self.query.clear();
        self.query.push_str(query);
        self.ranked =
            filter_history_entries(&self.entries, &self.query, MAX_PROMPT_HISTORY_RESULTS);
        self.selected_index = 0;
        self.scroll_to_selected();
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let next = step_history_selection(self.selected_index, self.ranked.len(), delta);
        if next != self.selected_index {
            self.selected_index = next;
            self.scroll_to_selected();
            cx.notify();
        }
    }

    fn select_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.ranked.len() {
            self.selected_index = index;
            self.confirm_selected(window, cx);
        }
    }

    fn confirm_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.selected_entry().map(ToOwned::to_owned) else {
            return;
        };
        let on_select = self.on_select.clone();
        self.restore_focus(window, cx);
        cx.emit(PromptHistoryEvent::Selected(text.clone()));
        if let Some(cb) = on_select {
            cb(&text, window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_close = self.on_close.clone();
        self.restore_focus(window, cx);
        cx.emit(PromptHistoryEvent::Closed);
        if let Some(cb) = on_close {
            cb(window, cx);
        }
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(prev) = self.previous_focus.take() {
            window.focus(&prev, cx);
        }
    }

    fn scroll_to_selected(&self) {
        if !self.ranked.is_empty() {
            self.list_scroll
                .scroll_to_item(self.selected_index, ScrollStrategy::Nearest);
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
        let no_ctrl_cmd = !mods.control && !mods.platform;

        if key == "up" && no_ctrl_cmd && !mods.alt {
            self.move_selection(-1, cx);
            cx.stop_propagation();
        } else if key == "down" && no_ctrl_cmd && !mods.alt {
            self.move_selection(1, cx);
            cx.stop_propagation();
        } else if key == "enter" && !mods.modified() {
            self.confirm_selected(window, cx);
            cx.stop_propagation();
        } else if key == "escape" && !mods.modified() {
            self.close(window, cx);
            cx.stop_propagation();
        }
    }

    fn render_row(
        &self,
        ix: usize,
        ranked: &RankedHistoryEntry,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = ix == self.selected_index;
        let text_el = highlighted_text(ranked.preview.clone(), &ranked.highlights, theme);

        div()
            .id(("prompt-history-row", ix))
            .cursor_pointer()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(theme.spacing.s12)
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .bg(if selected {
                theme.sel
            } else {
                gpui::transparent_black()
            })
            .text_size(theme.font_sizes.fs_13)
            .text_color(if selected { theme.fg_strong } else { theme.fg })
            .when(!selected, |this| this.hover(|s| s.bg(theme.hover)))
            .on_mouse_move(cx.listener(move |this, _, _window, cx| {
                if this.selected_index != ix {
                    this.selected_index = ix;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_index(ix, window, cx);
            }))
            .child(div().flex_shrink_0().child(clock_icon(
                if selected {
                    theme.accent_text
                } else {
                    theme.fg_faint
                },
                px(13.0),
            )))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(text_el),
            )
            .into_any_element()
    }
}

impl Render for PromptHistoryOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let viewport = crate::frame::size(window, cx);
        let (modal_w, modal_max_h, top_pad) = modal_dimensions(viewport, true);
        let match_count = self.ranked.len();

        let search_bar = div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.s8)
            .px(theme.spacing.s16)
            .py(theme.spacing.s12)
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
                    .child(format!("{match_count}")),
            )
            .child(
                IconButton::new("prompt-history-close", x_icon(theme.fg_dim, px(13.0)))
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close(window, cx);
                    })),
            );

        let list_pane: AnyElement = if self.ranked.is_empty() {
            let empty_msg = if self.entries.is_empty() {
                t!("overlay-history-empty")
            } else {
                t!("overlay-history-no-match")
            };
            div()
                .flex_1()
                .min_h(px(140.0))
                .flex()
                .items_center()
                .justify_center()
                .p(theme.spacing.s16)
                .text_size(theme.font_sizes.fs_13)
                .text_color(theme.fg_dim)
                .child(empty_msg)
                .into_any_element()
        } else {
            let base_scroll = self.list_scroll.0.borrow().base_handle.clone();
            div()
                .relative()
                .flex_1()
                .min_h(px(140.0))
                .overflow_hidden()
                .child(
                    uniform_list(
                        "prompt-history-list",
                        match_count,
                        cx.processor(move |this, range: Range<usize>, _window, cx| {
                            let theme = cx.theme().clone();
                            range
                                .filter_map(|ix| {
                                    let ranked = this.ranked.get(ix)?;
                                    Some(this.render_row(ix, ranked, &theme, cx))
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.list_scroll),
                )
                .child(Scrollbar::vertical(
                    "prompt-history-list-scrollbar",
                    base_scroll,
                ))
                .into_any_element()
        };

        let preview_text = self
            .selected_entry()
            .map(ToOwned::to_owned)
            .unwrap_or_default();
        let preview_pane = self.selected_entry().is_some().then(|| {
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .border_t(theme.borders.thin)
                .border_color(theme.line)
                .bg(theme.bg_side)
                .child(
                    div()
                        .px(theme.spacing.s16)
                        .pt(theme.spacing.s8)
                        .pb(theme.spacing.s4)
                        .text_size(theme.font_sizes.fs_11)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.fg_faint)
                        .child(t!("overlay-history-preview-heading")),
                )
                .child(
                    div()
                        .relative()
                        .h(px(140.0))
                        .overflow_hidden()
                        .child(
                            div()
                                .id("prompt-history-preview-scroll")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.preview_scroll)
                                .px(theme.spacing.s16)
                                .pb(theme.spacing.s12)
                                .font_family(theme.fonts.mono.clone())
                                .text_size(theme.font_sizes.fs_12)
                                .text_color(theme.fg)
                                .child(preview_text),
                        )
                        .child(Scrollbar::vertical(
                            "prompt-history-preview-scrollbar",
                            self.preview_scroll.clone(),
                        )),
                )
        });

        let kbd_item = |key_label: &'static str, label: String| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.s4)
                .child(Kbd::new(SharedString::new_static(key_label)))
                .child(div().text_color(theme.fg_faint).child(label))
        };

        let footer = div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(theme.spacing.s16)
            .px(theme.spacing.s16)
            .py(theme.spacing.s8)
            .border_t(theme.borders.thin)
            .border_color(theme.line)
            .text_size(theme.font_sizes.fs_11)
            .child(kbd_item("↑↓", t!("overlay-history-kbd-move")))
            .child(kbd_item("Enter", t!("overlay-history-kbd-insert")))
            .child(kbd_item("Esc", t!("overlay-history-kbd-close")));

        let modal = div()
            .id(("prompt-history-modal", cx.entity_id()))
            .key_context(PROMPT_HISTORY_KEY_CONTEXT)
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
            .child(search_bar)
            .child(list_pane)
            .children(preview_pane)
            .child(footer);

        let scrim = div()
            .id("prompt-history-scrim")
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

#[cfg(test)]
#[path = "prompt_history_tests.rs"]
mod prompt_history_tests;
