//! Anchored live subagent peek popover reusing `ToolRow` / `GroupRow`.

#[path = "peek/logic.rs"]
mod logic;
#[path = "peek/render.rs"]
mod render;

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Pixels,
    Render, ScrollHandle, Window, div, px,
};
use pled_harness_types::{AgentId, AgentInfo, TranscriptItem};

use crate::prompts::InlineInput;
use crate::theme::ActiveTheme as _;
use crate::widgets::{Popover, PopoverAlign, PopoverSide};

pub use logic::{
    AgentPeekData, DEFAULT_PEEK_ROWS, PeekEntry, PeekMessageKind, agent_status_label, agent_works,
    build_peek_entries, set_transcript_if_changed, upsert_transcript_item,
};

/// Keybinding context pushed on the popover body of [`AgentPeek`].
pub const AGENT_PEEK_KEY_CONTEXT: &str = "AgentPeek";

type AgentIdCallback = Rc<dyn Fn(&AgentId, &mut Window, &mut App)>;
type SteerCallback = Rc<dyn Fn(&AgentId, &str, &mut Window, &mut App)>;
type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Events emitted by [`AgentPeek`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentPeekEvent {
    /// User clicked `"Open"` to inspect full subagent detail in the rail.
    Open(AgentId),
    /// User clicked `"Stop"` on a live subagent.
    Stop(AgentId),
    /// User submitted a steer message to a live subagent.
    Steer { id: AgentId, message: String },
    /// Popover dismissed via `Esc`, close button, or outside click.
    Closed,
}

/// Anchored live popover showing subagent status, task, and trailing transcript rows.
pub struct AgentPeek {
    pub(super) open: bool,
    needs_focus: bool,
    anchor: Bounds<Pixels>,
    preferred_side: PopoverSide,
    preferred_align: PopoverAlign,
    pub(super) data: AgentPeekData,
    pub(super) entries: Vec<PeekEntry>,
    pub(super) omitted_count: usize,
    pub(super) steer_open: bool,
    pub(super) focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    pub(super) steer_input: Entity<InlineInput>,
    pub(super) scroll_handle: ScrollHandle,
    on_open: Option<AgentIdCallback>,
    on_stop: Option<AgentIdCallback>,
    on_steer: Option<SteerCallback>,
    on_close: Option<CloseCallback>,
}

impl EventEmitter<AgentPeekEvent> for AgentPeek {}

impl Focusable for AgentPeek {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AgentPeek {
    /// Creates an open peek popover anchored to `anchor` with initial `data`.
    pub fn new(
        anchor: Bounds<Pixels>,
        data: AgentPeekData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let previous_focus = window.focused(cx);
        let weak_submit = cx.weak_entity();
        let weak_cancel = weak_submit.clone();

        let steer_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("overlay-peek-steer-placeholder"),
                cx,
            )
            .on_submit(move |text, window, cx| {
                if let Some(entity) = weak_submit.upgrade() {
                    entity.update(cx, |this, cx| this.submit_steer(text, window, cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| this.close_steer(window, cx));
                }
            })
        });

        let (entries, omitted_count) = build_peek_entries(&data.transcript, data.max_rows);
        Self {
            open: true,
            needs_focus: true,
            anchor,
            preferred_side: PopoverSide::Bottom,
            preferred_align: PopoverAlign::End,
            data,
            entries,
            omitted_count,
            steer_open: false,
            focus_handle,
            previous_focus,
            steer_input,
            scroll_handle: ScrollHandle::new(),
            on_open: None,
            on_stop: None,
            on_steer: None,
            on_close: None,
        }
    }

    /// Sets the preferred vertical side relative to `anchor`.
    pub fn preferred_side(mut self, side: PopoverSide) -> Self {
        self.preferred_side = side;
        self
    }

    /// Sets the preferred horizontal alignment relative to `anchor`.
    pub fn preferred_align(mut self, align: PopoverAlign) -> Self {
        self.preferred_align = align;
        self
    }

    /// Registers a callback invoked when the user clicks `"Open"`.
    pub fn on_open(mut self, handler: impl Fn(&AgentId, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the user clicks `"Stop"`.
    pub fn on_stop(mut self, handler: impl Fn(&AgentId, &mut Window, &mut App) + 'static) -> Self {
        self.on_stop = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the user submits a steer message.
    pub fn on_steer(
        mut self,
        handler: impl Fn(&AgentId, &str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_steer = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the peek closes.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Opens or retargets an existing [`AgentPeek`] entity to `anchor` and `data`.
    pub fn open_for(
        &mut self,
        anchor: Bounds<Pixels>,
        data: AgentPeekData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.anchor = anchor;
        self.data = data;
        let (entries, omitted_count) =
            build_peek_entries(&self.data.transcript, self.data.max_rows);
        self.entries = entries;
        self.omitted_count = omitted_count;
        self.steer_open = false;
        self.steer_input
            .update(cx, |input, cx| input.clear(window, cx));
        if !self.open {
            self.previous_focus = window.focused(cx);
        }
        self.open = true;
        self.needs_focus = true;
        self.scroll_handle
            .set_offset(gpui::point(px(0.0), -self.scroll_handle.max_offset().y));
        cx.notify();
    }

    /// Updates the anchor bounds (for example if the underlying row shifted), re-rendering only on change.
    pub fn set_anchor(&mut self, anchor: Bounds<Pixels>, cx: &mut Context<Self>) -> bool {
        if self.anchor == anchor {
            return false;
        }
        self.anchor = anchor;
        cx.notify();
        true
    }

    /// Replaces the entire [`AgentPeekData`], re-rendering only if the state actually changed.
    pub fn update_data(&mut self, next: AgentPeekData, cx: &mut Context<Self>) -> bool {
        if self.data == next {
            return false;
        }
        let transcript_changed =
            self.data.transcript != next.transcript || self.data.max_rows != next.max_rows;
        self.data = next;
        if transcript_changed {
            self.rebuild_entries();
        }
        if !self.data.info.status.is_live() {
            self.steer_open = false;
        }
        cx.notify();
        true
    }

    /// Pushes updated [`AgentInfo`] and `now_ms`, re-rendering only if header/status/elapsed changed.
    pub fn push_agent_info(
        &mut self,
        info: AgentInfo,
        now_ms: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let elapsed_ms = info.duration_ms(now_ms);
        if self.data.info == info && self.data.elapsed_ms == elapsed_ms {
            return false;
        }
        self.data.info = info;
        self.data.elapsed_ms = elapsed_ms;
        if !self.data.info.status.is_live() {
            self.steer_open = false;
        }
        cx.notify();
        true
    }

    /// Pushes updated cost, re-rendering only if changed.
    pub fn push_cost(&mut self, cost_usd: Option<f64>, cx: &mut Context<Self>) -> bool {
        if self.data.cost_usd == cost_usd {
            return false;
        }
        self.data.cost_usd = cost_usd;
        cx.notify();
        true
    }

    /// Replaces the subagent transcript, re-rendering only if items changed.
    pub fn set_transcript(
        &mut self,
        transcript: Vec<TranscriptItem>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !set_transcript_if_changed(&mut self.data.transcript, transcript) {
            return false;
        }
        self.rebuild_entries();
        cx.notify();
        true
    }

    /// Upserts a single live transcript item by `seq`, re-rendering only if changed.
    pub fn push_transcript_item(&mut self, item: TranscriptItem, cx: &mut Context<Self>) -> bool {
        if !upsert_transcript_item(&mut self.data.transcript, item) {
            return false;
        }
        self.rebuild_entries();
        cx.notify();
        true
    }

    /// Closes the peek popover and restores prior focus.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.needs_focus = false;
        self.steer_open = false;
        self.restore_focus(window, cx);
        cx.emit(AgentPeekEvent::Closed);
        if let Some(cb) = self.on_close.clone() {
            cb(window, cx);
        }
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn agent_id(&self) -> &AgentId {
        &self.data.info.id
    }

    pub fn data(&self) -> &AgentPeekData {
        &self.data
    }

    pub fn entries(&self) -> &[PeekEntry] {
        &self.entries
    }

    fn rebuild_entries(&mut self) {
        let prev_len = self.entries.len();
        let (entries, omitted) = build_peek_entries(&self.data.transcript, self.data.max_rows);
        self.entries = entries;
        self.omitted_count = omitted;
        if self.entries.len() > prev_len {
            self.scroll_handle
                .set_offset(gpui::point(px(0.0), -self.scroll_handle.max_offset().y));
        }
    }

    pub(super) fn open_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.data.info.id.clone();
        self.open = false;
        self.needs_focus = false;
        self.steer_open = false;
        self.restore_focus(window, cx);
        cx.emit(AgentPeekEvent::Open(id.clone()));
        if let Some(cb) = self.on_open.clone() {
            cb(&id, window, cx);
        }
        cx.notify();
    }

    pub(super) fn stop_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.data.info.id.clone();
        cx.emit(AgentPeekEvent::Stop(id.clone()));
        if let Some(cb) = self.on_stop.clone() {
            cb(&id, window, cx);
        }
    }

    pub(super) fn open_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.data.info.status.is_live() {
            return;
        }
        self.steer_open = true;
        self.steer_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_steer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.steer_open = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn submit_steer(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let msg = raw.trim().to_owned();
        if msg.is_empty() {
            return;
        }
        let id = self.data.info.id.clone();
        self.steer_open = false;
        self.steer_input
            .update(cx, |input, cx| input.clear(window, cx));
        window.focus(&self.focus_handle, cx);
        cx.emit(AgentPeekEvent::Steer {
            id: id.clone(),
            message: msg.clone(),
        });
        if let Some(cb) = self.on_steer.clone() {
            cb(&id, &msg, window, cx);
        }
        cx.notify();
    }

    fn handle_popover_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.needs_focus = false;
        self.steer_open = false;
        self.previous_focus = None;
        cx.emit(AgentPeekEvent::Closed);
        if let Some(cb) = self.on_close.clone() {
            cb(window, cx);
        }
        cx.notify();
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(prev) = self.previous_focus.take()
            && self.focus_handle.contains_focused(window, cx)
        {
            window.focus(&prev, cx);
        }
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.steer_open {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                self.steer_open = false;
                window.focus(&self.focus_handle, cx);
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
            self.close(window, cx);
            cx.stop_propagation();
        }
    }
}

impl Render for AgentPeek {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let body = if self.open {
            if self.needs_focus {
                self.needs_focus = false;
                let handle = self.focus_handle.clone();
                window.on_next_frame(move |window, cx| {
                    window.focus(&handle, cx);
                });
            }
            self.render_peek_body(f32::from(crate::frame::size(window, cx).width), &theme, cx)
        } else {
            div().into_any_element()
        };

        let weak = cx.weak_entity();
        Popover::new(("agent-peek", cx.entity_id()), self.anchor, move |_, _| {
            body
        })
        .open(self.open)
        .preferred_side(self.preferred_side)
        .preferred_align(self.preferred_align)
        .offset(px(6.0))
        .padding(px(0.0))
        .focus_on_open(false)
        .priority(15)
        .on_close(move |window, cx| {
            if let Some(entity) = weak.upgrade() {
                entity.update(cx, |this, cx| {
                    this.handle_popover_close(window, cx);
                });
            }
        })
    }
}

#[cfg(test)]
#[path = "peek_tests.rs"]
mod peek_tests;
