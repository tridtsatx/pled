//! Right-rail find state, bar renderer, key routing, and bounds-based `on_next_frame` scrolling.
//!
//! Because [`super::rail::rail_scroll_view`] holds a single scrolling `body` div (not a virtual
//! list), `scroll_to_item` cannot target a match. Instead, the active match attaches a lightweight
//! prepaint `canvas` probe writing into [`ActiveMatchBounds`], and [`scroll_rail_find_on_next_frame`]
//! reads those recorded window bounds on the next frame to call `ScrollHandle::set_offset`.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Entity, Pixels, ScrollHandle, SharedString, Window, div, point, px,
};
use pled_harness_i18n::t;

use crate::icons::{arrow_down_icon, arrow_up_icon, x_icon};
use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;
use crate::widgets::IconButton;
pub use crate::widgets::code_block::{
    ActiveMatchBounds, FindHighlight, MAX_FIND_MATCHES, find_match_ranges,
};

use super::{UiArgCallback, UiCallback};

/// Action returned by [`handle_rail_find_key`] for keyboard dispatch inside the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailFindKeyAction {
    Open,
    Next,
    Prev,
    Close,
    Ignore,
}

/// Pure key routing for right-rail find (`Ctrl/Cmd+F`, `Enter`, `Shift+Enter`, `Esc`).
///
/// `Esc` closes find before closing the rail itself.
pub fn handle_rail_find_key(
    find_open: bool,
    key: &str,
    shift: bool,
    secondary: bool,
) -> RailFindKeyAction {
    if secondary && key == "f" {
        return RailFindKeyAction::Open;
    }
    if !find_open {
        return RailFindKeyAction::Ignore;
    }
    match (key, shift) {
        ("escape", _) => RailFindKeyAction::Close,
        ("enter", true) => RailFindKeyAction::Prev,
        ("enter", false) => RailFindKeyAction::Next,
        _ => RailFindKeyAction::Ignore,
    }
}

/// One case-insensitive match located inside a rail detail view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailFindMatch {
    /// Section index (line/block/row) within the searched content.
    pub section: usize,
    /// UTF-8 byte range inside that section's text.
    pub range: Range<usize>,
}

/// Pure state backing the right-rail find bar (independent of GPUI entities for unit testing).
#[derive(Clone, Debug)]
pub struct RailFindState {
    open: bool,
    query: String,
    needle: String,
    matches: Vec<RailFindMatch>,
    active: Option<usize>,
    truncated: bool,
    pending_scroll: bool,
    active_bounds: ActiveMatchBounds,
}

impl Default for RailFindState {
    fn default() -> Self {
        Self::new()
    }
}

impl RailFindState {
    /// Creates a closed, empty find state.
    pub fn new() -> Self {
        Self {
            open: false,
            query: String::new(),
            needle: String::new(),
            matches: Vec::new(),
            active: None,
            truncated: false,
            pending_scroll: false,
            active_bounds: Rc::new(Cell::new(None)),
        }
    }

    /// Whether the find bar is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the find bar (retaining any prior query so users can press `Ctrl+F` to refocus).
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Closes the find bar and resets query/matches so highlights drop to zero overhead.
    pub fn close(&mut self) {
        self.reset();
        self.open = false;
    }

    /// Current raw query string.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Lowercased needle cached from `query`.
    pub fn needle(&self) -> &str {
        &self.needle
    }

    /// Returns the non-empty query only while find is open (gates highlighting zero-cost).
    pub fn active_needle(&self) -> Option<&str> {
        (self.open && !self.needle.is_empty()).then_some(self.needle.as_str())
    }

    /// Current match list (capped at [`MAX_FIND_MATCHES`]).
    pub fn matches(&self) -> &[RailFindMatch] {
        &self.matches
    }

    /// Total collected matches (up to [`MAX_FIND_MATCHES`]).
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// Index of the active match inside [`Self::matches`], if any.
    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    /// The active [`RailFindMatch`], if any.
    pub fn active_match(&self) -> Option<&RailFindMatch> {
        self.active.and_then(|ix| self.matches.get(ix))
    }

    /// Whether collecting matches hit [`MAX_FIND_MATCHES`].
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Shared prepaint bounds slot populated by the active match's `canvas` probe.
    pub fn active_bounds(&self) -> ActiveMatchBounds {
        self.active_bounds.clone()
    }

    /// Whether the next frame should scroll to the active match's recorded bounds.
    pub fn pending_scroll(&self) -> bool {
        self.pending_scroll
    }

    /// Consumes and returns [`Self::pending_scroll`].
    pub fn take_pending_scroll(&mut self) -> bool {
        std::mem::take(&mut self.pending_scroll)
    }

    /// Replaces the query string and clears stale matches until recomputed.
    pub fn set_query(&mut self, query: impl Into<String>) {
        let next = query.into();
        let needle = next.to_lowercase();
        if self.query == next && self.needle == needle {
            return;
        }
        self.query = next;
        self.needle = needle;
        self.matches.clear();
        self.active = None;
        self.truncated = false;
        self.pending_scroll = false;
        self.active_bounds.set(None);
    }

    /// Stores precomputed matches (capped at [`MAX_FIND_MATCHES`]) and selects the first hit.
    pub fn set_matches(&mut self, mut matches: Vec<RailFindMatch>, truncated: bool) {
        let overflow = matches.len() > MAX_FIND_MATCHES;
        if overflow {
            matches.truncate(MAX_FIND_MATCHES);
        }
        self.truncated = truncated || overflow;
        self.matches = matches;
        self.active = (!self.matches.is_empty()).then_some(0);
        self.active_bounds.set(None);
        self.pending_scroll = self.active.is_some();
    }

    /// Scans `texts` in section order (`0..`) using [`Self::matches_in_text`] up to
    /// [`MAX_FIND_MATCHES`].
    pub fn recompute_in_texts<'a>(&mut self, texts: impl IntoIterator<Item = &'a str>) {
        if self.needle.is_empty() {
            self.set_matches(Vec::new(), false);
            return;
        }
        let mut out = Vec::new();
        let mut truncated = false;
        for (section, text) in texts.into_iter().enumerate() {
            let remaining = MAX_FIND_MATCHES.saturating_sub(out.len());
            if remaining == 0 {
                if !find_match_ranges(text, &self.needle, 1).0.is_empty() {
                    truncated = true;
                }
                break;
            }
            let (ranges, hit_cap) = find_match_ranges(text, &self.needle, remaining);
            for range in ranges {
                out.push(RailFindMatch { section, range });
            }
            if hit_cap {
                truncated = true;
                break;
            }
        }
        self.set_matches(out, truncated);
    }

    /// Advances to the next match (wrapping around) and arms scroll-to-active.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<usize> {
        self.step(1)
    }

    /// Moves to the previous match (wrapping around) and arms scroll-to-active.
    pub fn prev(&mut self) -> Option<usize> {
        self.step(-1)
    }

    fn step(&mut self, delta: i64) -> Option<usize> {
        let len = self.matches.len();
        if len == 0 {
            self.active = None;
            return None;
        }
        let base = self.active.unwrap_or(0) as i64;
        let next = (base + delta).rem_euclid(len as i64) as usize;
        self.active = Some(next);
        self.active_bounds.set(None);
        self.pending_scroll = true;
        Some(next)
    }

    /// Clears query, matches, active cursor, and recorded bounds (preserves `open`).
    pub fn reset(&mut self) {
        self.query.clear();
        self.needle.clear();
        self.matches.clear();
        self.active = None;
        self.truncated = false;
        self.pending_scroll = false;
        self.active_bounds.set(None);
    }

    /// Compact counter label (`"3 / 12"`, `"3 / 5000+"`, `"0 / 0"`).
    pub fn counter_label(&self) -> String {
        if self.needle.is_empty() {
            return String::new();
        }
        let total = self.matches.len();
        let suffix = if self.truncated { "+" } else { "" };
        match self.active {
            Some(ix) if ix < total => format!("{} / {total}{suffix}", ix + 1),
            _ => format!("0 / {total}{suffix}"),
        }
    }

    /// Builds a widget [`FindHighlight`] when find is open with a non-empty query; `None`
    /// otherwise (guaranteeing zero widget overhead when closed).
    pub fn to_highlight(&self) -> Option<FindHighlight> {
        let query = self.active_needle()?;
        Some(FindHighlight {
            query: SharedString::from(query.to_owned()),
            active_ordinal: self.active,
            active_bounds: Some(self.active_bounds.clone()),
        })
    }

    /// Finds all case-insensitive UTF-8-safe byte ranges in `text` matching `query` (capped at
    /// [`MAX_FIND_MATCHES`]).
    pub fn matches_in_text(text: &str, query: &str) -> Vec<Range<usize>> {
        find_match_ranges(text, query, MAX_FIND_MATCHES).0
    }
}

/// Computes the clamped `ScrollHandle` vertical offset needed to bring `target` inside `viewport`.
/// Returns `None` when the target is already comfortably visible or the viewport is unmeasured.
pub fn scroll_offset_to_reveal(
    viewport: Bounds<Pixels>,
    target: Bounds<Pixels>,
    current_offset_y: Pixels,
    max_offset_y: Pixels,
) -> Option<Pixels> {
    let vp_top = f32::from(viewport.top());
    let vp_bottom = f32::from(viewport.bottom());
    let vp_h = vp_bottom - vp_top;
    if vp_h <= 0.0 {
        return None;
    }
    let margin = 20.0_f32.min(vp_h * 0.2);
    let target_top = f32::from(target.top());
    let target_bottom = f32::from(target.bottom());
    if target_top >= vp_top + margin && target_bottom <= vp_bottom - margin {
        return None;
    }
    let max_y = f32::from(max_offset_y).max(0.0);
    let desired_top = vp_top + ((vp_h - (target_bottom - target_top)) * 0.35).max(margin);
    let delta_y = desired_top - target_top;
    let next_y = (f32::from(current_offset_y) + delta_y).clamp(-max_y, 0.0);
    ((next_y - f32::from(current_offset_y)).abs() > f32::EPSILON).then_some(px(next_y))
}

/// Schedules a one-shot `on_next_frame` scroll using the active match's prepaint bounds.
pub fn schedule_scroll_to_active(
    scroll_handle: ScrollHandle,
    active_bounds: ActiveMatchBounds,
    window: &Window,
) {
    window.on_next_frame(move |_window, _cx| {
        let Some(target) = active_bounds.get() else {
            return;
        };
        let viewport = scroll_handle.bounds();
        let current = scroll_handle.offset();
        let max_y = scroll_handle.max_offset().y;
        if let Some(next_y) = scroll_offset_to_reveal(viewport, target, current.y, max_y) {
            scroll_handle.set_offset(point(current.x, next_y));
        }
    });
}

/// Consumes `state.pending_scroll` and schedules one `on_next_frame` scroll on `scroll_handle`.
pub fn scroll_rail_find_on_next_frame(
    state: &mut RailFindState,
    scroll_handle: ScrollHandle,
    window: &Window,
) {
    if state.take_pending_scroll() {
        schedule_scroll_to_active(scroll_handle, state.active_bounds(), window);
    }
}

/// Props passed into [`render_rail_find_bar`] and [`super::rail_detail::RailDetailModel`].
pub struct RailFindView<'a> {
    pub state: &'a RailFindState,
    pub input: Entity<InlineInput>,
    pub on_step: UiArgCallback<i32>,
    pub on_close: UiCallback,
}

/// Renders the compact docked find bar placed below the rail detail header when open.
pub fn render_rail_find_bar(view: &RailFindView<'_>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let counter = view.state.counter_label();
    let none = !view.state.needle().is_empty() && view.state.match_count() == 0;
    let on_prev = view.on_step.clone();
    let on_next = view.on_step.clone();
    let on_key_prev = view.on_step.clone();
    let on_close = view.on_close.clone();

    div()
        .id("rail-find-bar")
        .px(theme.spacing.s8)
        .py(theme.spacing.s6)
        .border_b(theme.borders.thin)
        .border_color(theme.line)
        .bg(theme.surface)
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s4)
        .on_key_down(move |ev, window, cx| {
            let ks = &ev.keystroke;
            if ks.key == "enter" && ks.modifiers.shift {
                on_key_prev(-1, window, cx);
                cx.stop_propagation();
            }
        })
        .child(div().flex_1().min_w_0().child(view.input.clone()))
        .when(!counter.is_empty(), |this| {
            this.child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.fonts.mono.clone())
                    .text_size(theme.font_sizes.fs_11)
                    .text_color(if none { theme.red } else { theme.fg_dim })
                    .child(if none {
                        t!("transcript-find-no-match")
                    } else {
                        counter
                    }),
            )
        })
        .child(
            IconButton::new("rail-find-prev", arrow_up_icon(theme.fg_dim, px(12.0)))
                .small()
                .disabled(view.state.match_count() == 0)
                .tooltip(t!("shell-rail-find-prev"))
                .on_click(move |_, window, cx| on_prev(-1, window, cx)),
        )
        .child(
            IconButton::new("rail-find-next", arrow_down_icon(theme.fg_dim, px(12.0)))
                .small()
                .disabled(view.state.match_count() == 0)
                .tooltip(t!("shell-rail-find-next"))
                .on_click(move |_, window, cx| on_next(1, window, cx)),
        )
        .child(
            IconButton::new("rail-find-close", x_icon(theme.fg_dim, px(12.0)))
                .small()
                .tooltip(t!("shell-rail-find-close"))
                .on_click(move |_, window, cx| on_close(window, cx)),
        )
        .into_any_element()
}

#[cfg(test)]
#[path = "rail_find_tests.rs"]
mod rail_find_tests;
