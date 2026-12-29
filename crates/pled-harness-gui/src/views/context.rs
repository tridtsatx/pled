//! Full-screen `ContextView` displaying window utilization, stacked composition bar
//! with `gpui::pattern_slash` hatching, cache breakpoint markers, prune callout, and
//! chunk table with Keep / Allow pruning toggles.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render, ScrollHandle, Window,
    div, px,
};

use crate::theme::ActiveTheme as _;
use crate::widgets::Scrollbar;

use super::context_logic::{ChunkSortOrder, ContextChunkId, ContextSnapshot, ContextViewEvent};
use super::context_math::{
    compute_gauge_geometry, effective_segments, effective_used_tokens, effective_window_tokens,
    pending_prune_chunk_ids, pending_prune_tokens, set_all_chunks_keep, set_chunk_keep,
};
use super::context_render::{render_composition, render_header, render_window_gauge};
use super::context_table::{render_callout, render_chunk_table};

/// Key context pushed on the root of [`ContextView`].
pub const CONTEXT_VIEW_KEY_CONTEXT: &str = "ContextView";

/// Full-screen context inspector view.
pub struct ContextView {
    pub(super) snapshot: ContextSnapshot,
    pub(super) sort_order: ChunkSortOrder,
    pub(super) bar_width_px: Rc<Cell<f32>>,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<ContextViewEvent> for ContextView {}

impl Focusable for ContextView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ContextView {
    /// Creates a new [`ContextView`] displaying `snapshot`.
    pub fn new(snapshot: ContextSnapshot, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            snapshot,
            sort_order: ChunkSortOrder::Conversation,
            bar_width_px: Rc::new(Cell::new(920.0)),
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Replaces the current context snapshot.
    pub fn set_snapshot(&mut self, snapshot: ContextSnapshot, cx: &mut Context<Self>) {
        self.snapshot = snapshot;
        cx.notify();
    }

    /// Returns the displayed snapshot.
    pub fn snapshot(&self) -> &ContextSnapshot {
        &self.snapshot
    }

    /// Returns the active chunk sort order.
    pub fn sort_order(&self) -> ChunkSortOrder {
        self.sort_order
    }

    /// Changes the chunk table sort order.
    pub fn set_sort_order(&mut self, order: ChunkSortOrder, cx: &mut Context<Self>) {
        if self.sort_order != order {
            self.sort_order = order;
            cx.notify();
        }
    }

    pub(super) fn toggle_keep(&mut self, id: ContextChunkId, keep: bool, cx: &mut Context<Self>) {
        if set_chunk_keep(&mut self.snapshot.chunks, &id, keep) {
            self.sync_explicit_segment_marks();
            cx.emit(ContextViewEvent::SetChunkKeep { id, keep });
            cx.notify();
        }
    }

    pub(super) fn keep_all(&mut self, cx: &mut Context<Self>) {
        if set_all_chunks_keep(&mut self.snapshot.chunks, true) {
            self.sync_explicit_segment_marks();
            cx.emit(ContextViewEvent::KeepAll);
            cx.notify();
        }
    }

    pub(super) fn allow_all_pruning(&mut self, cx: &mut Context<Self>) {
        if set_all_chunks_keep(&mut self.snapshot.chunks, false) {
            self.sync_explicit_segment_marks();
            cx.emit(ContextViewEvent::AllowAllPruning);
            cx.notify();
        }
    }

    pub(super) fn emit_prune_now(&mut self, cx: &mut Context<Self>) {
        let chunk_ids = pending_prune_chunk_ids(&self.snapshot.chunks);
        cx.emit(ContextViewEvent::PruneNow { chunk_ids });
    }

    fn sync_explicit_segment_marks(&mut self) {
        if self.snapshot.segments.is_empty() || self.snapshot.chunks.is_empty() {
            return;
        }
        for seg in &mut self.snapshot.segments {
            if let Some(chunk) = self.snapshot.chunks.iter().find(|c| c.id.0 == seg.id) {
                seg.marked_prune_tokens = if chunk.is_pending_prune() {
                    seg.tokens
                } else {
                    0
                };
            }
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            cx.emit(ContextViewEvent::Close);
            cx.stop_propagation();
        }
    }
}

impl Render for ContextView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entity_id = cx.entity_id();
        let narrow = f32::from(crate::frame::size(window, cx).width) < 620.0;

        let (segments, is_fallback) = effective_segments(&self.snapshot);
        let used_tokens = effective_used_tokens(&self.snapshot);
        let window_tokens = effective_window_tokens(&self.snapshot);
        let pending_prune = pending_prune_tokens(&self.snapshot.chunks, &segments);
        let gauge = compute_gauge_geometry(
            used_tokens,
            pending_prune,
            window_tokens,
            self.snapshot.compact_ceiling,
        );

        let header = render_header(self, used_tokens, window_tokens, &theme, cx);
        let window_gauge = render_window_gauge(gauge, &theme);
        let composition = render_composition(self, &segments, is_fallback, &theme);
        let callout = render_callout(self, pending_prune, &theme, cx);
        let table = render_chunk_table(self, narrow, &theme, cx);

        let body = div()
            .w_full()
            .min_w_0()
            .max_w(px(1080.0))
            .px(if narrow {
                theme.spacing.s16
            } else {
                theme.spacing.s24
            })
            .pt(theme.spacing.s20)
            .pb(theme.spacing.s48)
            .flex()
            .flex_col()
            .gap(theme.spacing.s20)
            .child(window_gauge)
            .child(composition)
            .child(callout)
            .child(table);

        div()
            .id(("context-view", entity_id))
            .key_context(CONTEXT_VIEW_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .id(("context-scroll", entity_id))
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .child(body),
                            ),
                    )
                    .child(Scrollbar::vertical(
                        ("context-scrollbar", entity_id),
                        self.scroll_handle.clone(),
                    )),
            )
    }
}
