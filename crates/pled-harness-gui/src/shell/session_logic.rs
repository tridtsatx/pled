//! Pure focus-return stack, live session-title synchronization, and the `/new`
//! empty-session reuse decision for [`super::Shell`].

use std::path::Path;

use pled_harness_types::{SessionId, SessionMeta};

use crate::overlays::sessions::SessionStatus;

/// Tracks the keyboard focus handle captured before opening an overlay so closing it
/// restores focus cleanly even when one overlay replaces another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusReturnStack<H> {
    stack: Vec<Option<H>>,
}

impl<H> Default for FocusReturnStack<H> {
    fn default() -> Self {
        Self { stack: Vec::new() }
    }
}

impl<H: Clone> FocusReturnStack<H> {
    /// Records `captured` when opening an overlay. When `replacing_existing` is `true`
    /// and a prior focus entry is already saved, the underlying entry is preserved so the
    /// outgoing overlay's ephemeral handle does not clobber the workspace focus target.
    pub fn push_open(&mut self, replacing_existing: bool, captured: Option<H>) {
        if replacing_existing && !self.stack.is_empty() {
            return;
        }
        self.stack.push(captured);
    }

    /// Pops and returns the saved focus target when an overlay closes.
    /// Returns `None` when no overlay focus entry was recorded.
    pub fn pop_close(&mut self) -> Option<Option<H>> {
        self.stack.pop()
    }

    /// Returns the number of saved focus frames currently on the stack.
    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// Returns `true` when no saved focus frames are pending.
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
}

/// Returns the authoritative [`SessionMeta`] for a listed session, merging live
/// `session.meta` updates (such as generated titles and first prompt) so the sidebar
/// never lags behind the topbar.
pub fn resolve_live_session_meta(listed: &SessionMeta, live: Option<&SessionMeta>) -> SessionMeta {
    let Some(live) = live.filter(|m| m.id == listed.id) else {
        return listed.clone();
    };
    let mut merged = live.clone();
    if merged.name.is_none() {
        merged.name = listed.name.clone();
    }
    if merged.first_prompt.is_none() {
        merged.first_prompt = listed.first_prompt.clone();
    }
    merged.updated_at_ms = merged.updated_at_ms.max(listed.updated_at_ms);
    // The list carries the stored pin; the live header only knows it from when it was opened.
    merged.pinned = listed.pinned;
    merged
}

/// Returns `true` when `meta` still represents an unused empty session without a name
/// or initial prompt.
pub fn is_session_meta_empty(meta: &SessionMeta) -> bool {
    meta.name.as_deref().is_none_or(|s| s.trim().is_empty())
        && meta
            .first_prompt
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
}

/// Decision for handling a "New session" trigger without creating duplicate empty sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewSessionAction {
    /// Already attached to an empty session in the target directory.
    StayOnCurrent,
    /// Switch to an existing idle empty session in the target directory.
    SwitchTo(SessionId),
    /// No reusable empty session exists; create a new one.
    CreateNew,
}

/// Decides whether "New session" can reuse the current or an existing empty session in `cwd`.
pub fn decide_new_session_action(
    current_meta: Option<&SessionMeta>,
    current_transcript_empty: bool,
    current_turn_active: bool,
    sessions: &[SessionMeta],
    cwd: &Path,
    status_of: impl Fn(&SessionId) -> SessionStatus,
) -> NewSessionAction {
    if let Some(meta) = current_meta
        && meta.cwd == cwd
        && is_session_meta_empty(meta)
        && current_transcript_empty
        && !current_turn_active
    {
        return NewSessionAction::StayOnCurrent;
    }

    let current_id = current_meta.map(|m| &m.id);
    if let Some(existing) = sessions
        .iter()
        .filter(|meta| {
            Some(&meta.id) != current_id
                && meta.cwd == cwd
                && is_session_meta_empty(meta)
                && status_of(&meta.id) == SessionStatus::Idle
        })
        .max_by_key(|meta| (meta.updated_at_ms, meta.created_at_ms))
    {
        return NewSessionAction::SwitchTo(existing.id.clone());
    }

    NewSessionAction::CreateNew
}
