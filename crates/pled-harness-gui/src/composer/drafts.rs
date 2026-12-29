//! Per-session composer draft store (bounded LRU keyed by [`SessionId`]) and
//! `Composer` stash/restore hooks invoked on `active_draft_session` transitions
//! **before** `update.prompt_insertions`.
//!
//! Image preview handles (`Arc<gpui::Image>`) are never retained inside stored
//! drafts: `stash` calls `preview.remove_asset(cx)` for every drained preview so
//! GPU/asset memory does not accumulate across sessions, and `restore` rebuilds
//! previews lazily from [`AttachmentKind::Image`] bytes.

use std::collections::VecDeque;
use std::ops::Range;

use gpui::Context;
use pled_harness_types::SessionId;

use super::Composer;
use super::chips::AttachmentList;
use super::types::ComposerImage;

/// Default maximum number of per-session drafts retained in [`SessionDraftStore`].
pub const MAX_DRAFTS: usize = 64;

/// Draft payload saved for one inactive session.
#[derive(Clone, Debug)]
pub struct SessionDraft {
    pub text: String,
    pub attachments: AttachmentList,
    pub cursor_range: Range<usize>,
}

impl SessionDraft {
    /// Creates a draft holding `text`, `attachments`, and `cursor_range`.
    pub fn new(text: String, attachments: AttachmentList, cursor_range: Range<usize>) -> Self {
        Self {
            text,
            attachments,
            cursor_range,
        }
    }

    /// Returns `true` when the draft carries neither text nor attachments.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.attachments.is_empty()
    }
}

/// Bounded LRU map of [`SessionId`] to [`SessionDraft`].
///
/// Entries are ordered least-recently-used at the front and most-recently-used
/// at the back. Stashing an empty draft removes any prior entry for that session
/// instead of retaining an empty slot.
#[derive(Clone, Debug)]
pub struct SessionDraftStore {
    entries: VecDeque<(SessionId, SessionDraft)>,
    max_entries: usize,
}

impl Default for SessionDraftStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionDraftStore {
    /// Creates a draft store bounded to [`MAX_DRAFTS`] entries.
    pub fn new() -> Self {
        Self::with_capacity(MAX_DRAFTS)
    }

    /// Creates a draft store bounded to `max_entries` (a cap of `0` retains nothing).
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            max_entries,
        }
    }

    /// Returns the number of stored drafts.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no drafts are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the configured LRU entry cap.
    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// Returns `true` if a draft is currently stored for `session_id`.
    pub fn contains(&self, session_id: &SessionId) -> bool {
        self.entries.iter().any(|(id, _)| id == session_id)
    }

    /// Borrows the stored draft for `session_id` without removing or reordering it.
    pub fn peek(&self, session_id: &SessionId) -> Option<&SessionDraft> {
        self.entries
            .iter()
            .find(|(id, _)| id == session_id)
            .map(|(_, draft)| draft)
    }

    /// Stores `draft` for `session_id` as the most-recently-used entry.
    ///
    /// If `draft.is_empty()` or `max_entries == 0`, any existing entry for
    /// `session_id` is dropped. If the store is at capacity, the least-recently-used
    /// entry is evicted.
    pub fn stash(&mut self, session_id: SessionId, draft: SessionDraft) {
        if let Some(pos) = self.entries.iter().position(|(id, _)| id == &session_id) {
            self.entries.remove(pos);
        }
        if draft.is_empty() || self.max_entries == 0 {
            return;
        }
        while self.entries.len() >= self.max_entries {
            self.entries.pop_front();
        }
        self.entries.push_back((session_id, draft));
    }

    /// Removes and returns the stored draft for `session_id`, if present.
    pub fn take(&mut self, session_id: &SessionId) -> Option<SessionDraft> {
        let pos = self.entries.iter().position(|(id, _)| id == session_id)?;
        self.entries.remove(pos).map(|(_, draft)| draft)
    }

    /// Removes any stored draft for `session_id` (e.g. when a session is deleted).
    pub fn remove(&mut self, session_id: &SessionId) -> Option<SessionDraft> {
        self.take(session_id)
    }

    /// Drops all stored drafts.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

impl Composer {
    /// Returns the session id whose draft is currently loaded in the composer.
    pub fn active_draft_session(&self) -> Option<&SessionId> {
        self.active_draft_session.as_ref()
    }

    /// Transitions the composer's active draft session from the current session
    /// to `next`.
    ///
    /// Wave C2b should invoke this on every `active_draft_session` transition
    /// **before** applying `update.prompt_insertions`, so:
    /// 1. The previous session's draft is stashed (and its GPU image previews
    ///    are released via `preview.remove_asset(cx)`).
    /// 2. `next`'s saved draft (if any) is restored into the composer (otherwise
    ///    the composer is cleared).
    /// 3. Subsequent `prompt_insertions` land inside `next`'s draft.
    pub fn switch_draft_session(&mut self, next: Option<SessionId>, cx: &mut Context<Self>) {
        if self.active_draft_session.as_ref() == next.as_ref() {
            return;
        }
        let mut store = std::mem::take(&mut self.drafts);
        if let Some(prev) = self.active_draft_session.take() {
            self.stash_draft(&prev, &mut store, cx);
        }
        self.active_draft_session = next.clone();
        match next {
            Some(target) => {
                let _ = self.restore_draft(&target, &mut store, cx);
            }
            None => {
                self.reset_draft_state(cx);
            }
        }
        self.drafts = store;
        cx.notify();
    }

    /// Removes a stored draft (e.g. after deleting or closing a session).
    /// Does not modify the currently active composer buffer.
    pub fn remove_session_draft(&mut self, session_id: &SessionId) -> Option<SessionDraft> {
        self.drafts.remove(session_id)
    }

    /// Stashes the current composer draft into `store` under `session_id`,
    /// releases all GPU image preview assets with `preview.remove_asset(cx)`,
    /// and clears the live draft state.
    pub fn stash_draft(
        &mut self,
        session_id: &SessionId,
        store: &mut SessionDraftStore,
        cx: &mut Context<Self>,
    ) {
        let draft = SessionDraft::new(
            self.input.text().to_owned(),
            std::mem::take(&mut self.attachments),
            self.input.selected_range(),
        );
        self.drain_image_previews(cx);
        self.input.clear(None);
        self.clear_transient_draft_state();
        store.stash(session_id.clone(), draft);
        cx.notify();
    }

    /// Takes the draft for `session_id` from `store` and loads it into the
    /// composer (rebuilding image previews from raw bytes). Clears the composer
    /// when no draft exists. Returns `true` if a non-empty draft was restored.
    pub fn restore_draft(
        &mut self,
        session_id: &SessionId,
        store: &mut SessionDraftStore,
        cx: &mut Context<Self>,
    ) -> bool {
        self.drain_image_previews(cx);
        self.clear_transient_draft_state();
        let Some(draft) = store.take(session_id) else {
            self.attachments.drain_all();
            self.input.clear(None);
            self.sync_active_menu(true);
            cx.notify();
            return false;
        };
        self.input.set_text(&draft.text, None);
        self.attachments = draft.attachments;
        for chip in self.attachments.items() {
            if let Some(preview) = chip.as_image().and_then(ComposerImage::to_gpui_image) {
                self.image_previews.insert(chip.id, preview);
            }
        }
        self.sync_active_menu(true);
        cx.notify();
        true
    }

    /// Clears the live composer draft and releases image preview assets without
    /// modifying `self.drafts`.
    fn reset_draft_state(&mut self, cx: &mut Context<Self>) {
        self.attachments.drain_all();
        self.drain_image_previews(cx);
        self.input.clear(None);
        self.clear_transient_draft_state();
        self.sync_active_menu(true);
    }

    fn drain_image_previews(&mut self, cx: &mut Context<Self>) {
        for (_, preview) in self.image_previews.drain() {
            preview.remove_asset(cx);
        }
    }

    fn clear_transient_draft_state(&mut self) {
        self.voice_span = None;
        self.lightbox_chip_id = None;
        self.editing_paste_chip_id = None;
        self.menu_state.reset();
        self.popup_items = None;
        self.popup_selected = 0;
        self.esc_armed_at = None;
        self.ctrl_enter_armed_at = None;
    }

    /// Exposes a preview rebuild check helper for tests.
    #[cfg(test)]
    pub(super) fn image_preview_count(&self) -> usize {
        self.image_previews.len()
    }

    /// Exposes the stored draft count for tests.
    #[cfg(test)]
    pub(super) fn stored_draft_count(&self) -> usize {
        self.drafts.len()
    }

    /// Returns whether any chip matches `pred` (test helper).
    #[cfg(test)]
    pub(super) fn draft_has_chip(
        &self,
        pred: impl Fn(&super::chips::AttachmentChip) -> bool,
    ) -> bool {
        self.attachments.items().iter().any(pred)
    }
}

#[cfg(test)]
#[path = "drafts_tests.rs"]
mod drafts_tests;
