//! Project-grouped fuzzy session switcher modal with preview pane and delete/rename events.

#[path = "sessions/logic.rs"]
mod logic;
#[path = "sessions/preview.rs"]
mod preview;
#[path = "sessions/render.rs"]
mod render;

use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    ScrollHandle, Window,
};
use pled_harness_types::SessionId;
use pled_harness_types::time::now_ms;

use crate::prompts::InlineInput;

use logic::{SessionKeyAction, map_session_key};

pub use logic::{
    DeleteAction, ProjectSessionGroup, SessionEntry, SessionRowItem, SessionStatus,
    apply_delete_request, build_session_rows, group_sessions_by_project,
};

/// Keybinding context pushed on the modal root of [`SessionSwitcher`].
pub const SESSION_SWITCHER_KEY_CONTEXT: &str = "SessionSwitcher";

type SessionIdCallback = Rc<dyn Fn(&SessionId, &mut Window, &mut App)>;
type RenameCallback = Rc<dyn Fn(&SessionId, &str, &mut Window, &mut App)>;
type SimpleCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Events emitted by [`SessionSwitcher`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionSwitcherEvent {
    /// Switch to the chosen session (`Enter` or click).
    Switch(SessionId),
    /// Start a new session (`Ctrl+N` or button).
    NewSession,
    /// Rename a session (`F2` / `Ctrl+R` or inline rename button).
    Rename { id: SessionId, name: String },
    /// Delete a session (`Ctrl+D` / `Ctrl+Del` or delete button).
    Delete(SessionId),
    /// Dismissed via `Esc` or outside scrim click.
    Closed,
}

/// Modal session switcher grouped by project with fuzzy filtering and live preview pane.
pub struct SessionSwitcher {
    pub(super) entries: Vec<SessionEntry>,
    pub(super) query: String,
    pub(super) rows: Vec<SessionRowItem>,
    pub(super) selectable_rows: Vec<usize>,
    pub(super) selected_pos: usize,
    pub(super) hovered_session_id: Option<SessionId>,
    pub(super) now_ms: u64,
    require_delete_confirmation: bool,
    pub(super) confirm_delete: Option<SessionId>,
    pub(super) renaming_id: Option<SessionId>,
    pub(super) focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    pub(super) search_input: Entity<InlineInput>,
    pub(super) rename_input: Entity<InlineInput>,
    pub(super) scroll_handle: ScrollHandle,
    pub(super) preview_scroll: ScrollHandle,
    on_switch: Option<SessionIdCallback>,
    on_new_session: Option<SimpleCallback>,
    on_rename: Option<RenameCallback>,
    on_delete: Option<SessionIdCallback>,
    on_close: Option<SimpleCallback>,
}

impl EventEmitter<SessionSwitcherEvent> for SessionSwitcher {}

impl Focusable for SessionSwitcher {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SessionSwitcher {
    /// Creates a session switcher over `entries` and focuses the search field.
    pub fn new(entries: Vec<SessionEntry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let previous_focus = window.focused(cx);

        let weak_change = cx.weak_entity();
        let weak_submit = weak_change.clone();
        let weak_cancel = weak_change.clone();
        let search_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("overlay-sessions-search-placeholder"),
                cx,
            )
            .on_change(move |text, _window, cx| {
                if let Some(entity) = weak_change.upgrade() {
                    entity.update(cx, |this, cx| this.apply_query(text, cx));
                }
            })
            .on_submit(move |_text, window, cx| {
                if let Some(entity) = weak_submit.upgrade() {
                    entity.update(cx, |this, cx| this.switch_selected(window, cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_cancel.upgrade() {
                    entity.update(cx, |this, cx| this.close(window, cx));
                }
            })
        });

        let weak_rename_submit = cx.weak_entity();
        let weak_rename_cancel = weak_rename_submit.clone();
        let rename_input = cx.new(|cx| {
            InlineInput::localized(
                pled_harness_i18n::key!("overlay-sessions-rename-placeholder"),
                cx,
            )
            .max_chars(pled_harness_types::state::NAME_MAX_CHARS)
            .on_submit(move |text, window, cx| {
                if let Some(entity) = weak_rename_submit.upgrade() {
                    entity.update(cx, |this, cx| this.commit_rename(text, window, cx));
                }
            })
            .on_cancel(move |window, cx| {
                if let Some(entity) = weak_rename_cancel.upgrade() {
                    entity.update(cx, |this, cx| this.cancel_rename(window, cx));
                }
            })
        });

        search_input.focus_handle(cx).focus(window, cx);

        let (rows, selectable_rows) = build_session_rows(&entries, "");
        Self {
            entries,
            query: String::new(),
            rows,
            selectable_rows,
            selected_pos: 0,
            hovered_session_id: None,
            now_ms: now_ms(),
            require_delete_confirmation: true,
            confirm_delete: None,
            renaming_id: None,
            focus_handle,
            previous_focus,
            search_input,
            rename_input,
            scroll_handle: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            on_switch: None,
            on_new_session: None,
            on_rename: None,
            on_delete: None,
            on_close: None,
        }
    }

    /// Configures whether deleting requires a second confirmation press/click (default `true`).
    pub fn require_delete_confirmation(mut self, required: bool) -> Self {
        self.require_delete_confirmation = required;
        self
    }

    /// Registers a callback invoked when the user switches to a session.
    pub fn on_switch(
        mut self,
        handler: impl Fn(&SessionId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_switch = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the user triggers `Ctrl+N` / `New session`.
    pub fn on_new_session(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_new_session = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the user commits a session rename.
    pub fn on_rename(
        mut self,
        handler: impl Fn(&SessionId, &str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_rename = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the user confirms deleting a session.
    pub fn on_delete(
        mut self,
        handler: impl Fn(&SessionId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_delete = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the switcher closes.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Replaces the displayed sessions and refreshes rows if anything changed.
    pub fn set_sessions(&mut self, entries: Vec<SessionEntry>, cx: &mut Context<Self>) {
        self.entries = entries;
        self.now_ms = now_ms();
        self.recompute(false, cx);
    }

    /// Focuses the search field.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.search_input.focus_handle(cx).focus(window, cx);
    }

    /// Returns the currently highlighted [`SessionEntry`], if any.
    pub fn selected_entry(&self) -> Option<&SessionEntry> {
        let row_ix = *self.selectable_rows.get(self.selected_pos)?;
        match self.rows.get(row_ix)? {
            SessionRowItem::Session { entry_index, .. } => self.entries.get(*entry_index),
            SessionRowItem::GroupHeader { .. } => None,
        }
    }

    /// Number of visible matching sessions.
    pub fn visible_count(&self) -> usize {
        self.selectable_rows.len()
    }

    fn apply_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.query != query {
            self.query = query.to_owned();
            self.recompute(true, cx);
        }
    }

    fn recompute(&mut self, reset_selection: bool, cx: &mut Context<Self>) {
        let previous_id = self.selected_entry().map(|e| e.meta.id.clone());
        let (rows, selectable) = build_session_rows(&self.entries, &self.query);
        self.rows = rows;
        self.selectable_rows = selectable;
        self.confirm_delete = None;

        if reset_selection || self.selectable_rows.is_empty() {
            self.selected_pos = 0;
        } else if let Some(prev_id) = previous_id
            && let Some(pos) = self.selectable_rows.iter().position(|&row_ix| {
                matches!(
                    self.rows.get(row_ix),
                    Some(SessionRowItem::Session { entry_index, .. })
                        if self.entries.get(*entry_index).is_some_and(|e| e.meta.id == prev_id)
                )
            })
        {
            self.selected_pos = pos;
        } else {
            self.selected_pos = self
                .selected_pos
                .min(self.selectable_rows.len().saturating_sub(1));
        }

        if let Some(&row_ix) = self.selectable_rows.get(self.selected_pos) {
            self.scroll_handle.scroll_to_item(row_ix);
        }
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.selectable_rows.len();
        if len == 0 {
            return;
        }
        let next = if delta == 1 {
            (self.selected_pos + 1) % len
        } else if delta == -1 {
            (self.selected_pos + len - 1) % len
        } else {
            (self.selected_pos as isize + delta).clamp(0, (len - 1) as isize) as usize
        };
        if next != self.selected_pos {
            self.selected_pos = next;
            self.confirm_delete = None;
            let row_ix = self.selectable_rows[next];
            self.scroll_handle.scroll_to_item(row_ix);
            cx.notify();
        }
    }

    pub(super) fn select_row_pos(&mut self, pos: usize, cx: &mut Context<Self>) {
        if pos < self.selectable_rows.len() && self.selected_pos != pos {
            self.selected_pos = pos;
            self.confirm_delete = None;
            cx.notify();
        }
    }

    pub(super) fn switch_to(&mut self, id: SessionId, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_focus(window, cx);
        cx.emit(SessionSwitcherEvent::Switch(id.clone()));
        if let Some(cb) = self.on_switch.clone() {
            cb(&id, window, cx);
        }
    }

    fn switch_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_entry().map(|e| e.meta.id.clone()) else {
            return;
        };
        self.switch_to(id, window, cx);
    }

    pub(super) fn trigger_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_focus(window, cx);
        cx.emit(SessionSwitcherEvent::NewSession);
        if let Some(cb) = self.on_new_session.clone() {
            cb(window, cx);
        }
    }

    pub(super) fn begin_rename(
        &mut self,
        id: SessionId,
        current_title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_delete = None;
        self.renaming_id = Some(id);
        self.rename_input
            .update(cx, |input, cx| input.set_text(current_title, window, cx));
        self.rename_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn commit_rename(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.renaming_id.take() else {
            return;
        };
        let trimmed = text.trim().to_owned();
        self.search_input.focus_handle(cx).focus(window, cx);
        if !trimmed.is_empty() {
            cx.emit(SessionSwitcherEvent::Rename {
                id: id.clone(),
                name: trimmed.clone(),
            });
            if let Some(cb) = self.on_rename.clone() {
                cb(&id, &trimmed, window, cx);
            }
        }
        cx.notify();
    }

    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming_id = None;
        self.search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn request_delete(
        &mut self,
        id: SessionId,
        is_current: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match apply_delete_request(
            &mut self.confirm_delete,
            &id,
            is_current,
            self.require_delete_confirmation,
        ) {
            DeleteAction::RejectedCurrent | DeleteAction::Armed => {
                cx.notify();
            }
            DeleteAction::Confirmed(confirmed_id) => {
                cx.emit(SessionSwitcherEvent::Delete(confirmed_id.clone()));
                if let Some(cb) = self.on_delete.clone() {
                    cb(&confirmed_id, window, cx);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.restore_focus(window, cx);
        cx.emit(SessionSwitcherEvent::Closed);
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

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.renaming_id.is_some() {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                self.cancel_rename(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        match map_session_key(&event.keystroke) {
            SessionKeyAction::NewSession => {
                self.trigger_new_session(window, cx);
                cx.stop_propagation();
            }
            SessionKeyAction::RenameSelected => {
                if let Some(entry) = self.selected_entry() {
                    let id = entry.meta.id.clone();
                    let title = entry.meta.title();
                    self.begin_rename(id, &title, window, cx);
                }
                cx.stop_propagation();
            }
            SessionKeyAction::DeleteSelected => {
                if let Some(entry) = self.selected_entry() {
                    let id = entry.meta.id.clone();
                    let is_current = entry.is_current;
                    self.request_delete(id, is_current, window, cx);
                }
                cx.stop_propagation();
            }
            SessionKeyAction::MoveSelection(delta) => {
                self.move_selection(delta, cx);
                cx.stop_propagation();
            }
            SessionKeyAction::SwitchSelected => {
                self.switch_selected(window, cx);
                cx.stop_propagation();
            }
            SessionKeyAction::Close => {
                self.close(window, cx);
                cx.stop_propagation();
            }
            SessionKeyAction::None => {}
        }
    }
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod sessions_tests;
