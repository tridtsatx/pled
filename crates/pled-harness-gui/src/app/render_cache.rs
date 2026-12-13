//! Bounded GUI render/data caches wired into `pled-harness-app`'s [`TranscriptRender`] callbacks.
//!
//! Every cache here declares an explicit owner, cap, and invalidation rule:
//! - [`GuiTranscriptRender`]: owned by `ClientState::session.transcript` (and `panel.agent_transcript`),
//!   records pending cell invalidations capped at [`MAX_PENDING_INVALIDATIONS`] (overflowing promotes
//!   to a full `Cleared` signal so `TranscriptView` purges stale `MarkdownView` entities cleanly).
//! - [`ToolDetailsCache`]: owned by `AppModel`, capped at [`MAX_TOOL_DETAILS_CACHE`] entries in FIFO
//!   order, cleared on session switch / context clear / disconnect reset.
//! - [`SessionStatusMap`]: owned by `AppModel`, capped at [`MAX_SESSION_STATUSES`] entries, pruned
//!   when the session list refreshes.
//! - [`PeekTranscriptCache`]: owned by `AppModel`, holds at most 1 subagent's trailing
//!   [`MAX_PEEK_ITEMS`] items, cleared when the peek popover closes or switches agents.

use std::collections::{HashMap, HashSet, VecDeque};

use pled_harness_app::state::TranscriptRender;
use pled_harness_types::{
    AgentId, CallId, SessionId, SessionStatusKind, ToolCallDetails, TranscriptItem,
};

use crate::overlays::sessions::SessionStatus;
use crate::widgets::DiffDocument;

/// Maximum pending cell invalidation ids queued before promoting to a full clear.
pub const MAX_PENDING_INVALIDATIONS: usize = 2048;

/// Maximum durable `ToolCallDetails` payloads cached per active session.
pub const MAX_TOOL_DETAILS_CACHE: usize = 64;

/// Maximum concurrent in-flight `GetToolCall` fetches tracked for deduplication.
pub const MAX_TOOL_DETAILS_IN_FLIGHT: usize = 16;

/// Maximum per-session live status entries retained for sidebar and session switcher badges.
pub const MAX_SESSION_STATUSES: usize = 256;

/// Maximum trailing transcript items retained for the currently peeked subagent.
pub const MAX_PEEK_ITEMS: usize = 64;

/// Drained invalidation signal emitted by [`GuiTranscriptRender`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CacheInvalidation {
    None,
    Cells(Vec<u64>),
    Cleared,
}

/// GUI render-slot state attached to [`pled_harness_app::state::Transcript`].
///
/// `pled-harness-app` invokes [`TranscriptRender::clear`] on `Transcript::reset` and
/// [`TranscriptRender::invalidate_cell`] on eviction or expansion toggle. `TranscriptView`
/// drains those signals on every sync pass to drop evicted `MarkdownView` entities immediately.
#[derive(Clone, Debug, Default)]
pub struct GuiTranscriptRender {
    cleared: bool,
    invalidated: Vec<u64>,
    pub show_thinking: bool,
}

impl GuiTranscriptRender {
    /// Drains pending invalidations for `TranscriptView` to mirror into its entity map.
    pub fn take_invalidation(&mut self) -> CacheInvalidation {
        if self.cleared {
            self.cleared = false;
            self.invalidated.clear();
            return CacheInvalidation::Cleared;
        }
        if self.invalidated.is_empty() {
            return CacheInvalidation::None;
        }
        let ids = std::mem::take(&mut self.invalidated);
        CacheInvalidation::Cells(ids)
    }

    /// Returns `true` when any reset or cell eviction has not yet been drained.
    pub fn has_pending_invalidation(&self) -> bool {
        self.cleared || !self.invalidated.is_empty()
    }
}

impl TranscriptRender for GuiTranscriptRender {
    fn clear(&mut self) {
        self.cleared = true;
        self.invalidated.clear();
    }

    fn invalidate_cell(&mut self, cell_id: u64) {
        if self.cleared {
            return;
        }
        if self.invalidated.len() >= MAX_PENDING_INVALIDATIONS {
            self.cleared = true;
            self.invalidated.clear();
            return;
        }
        self.invalidated.push(cell_id);
    }

    fn thinking(&self) -> bool {
        self.show_thinking
    }
}

/// Pre-parsed diff payload stored inside `pled_harness_app::state::PanelDiff<GuiRenderedDiff>`.
///
/// Owner: `PanelState::diff` (cap = 1 active diff, dropped whenever the panel target changes).
#[derive(Clone, Debug, Default)]
pub struct GuiRenderedDiff {
    pub document: Option<DiffDocument>,
}

/// Bounded cache of durable [`ToolCallDetails`] fetched on demand via `Request::GetToolCall`.
///
/// Owner: `AppModel`.
/// Cap: [`MAX_TOOL_DETAILS_CACHE`] entries (FIFO eviction) and [`MAX_TOOL_DETAILS_IN_FLIGHT`]
/// in-flight dedup keys.
/// Invalidation: cleared on session switch (`on_leave_active_slot`), context clear, and reset.
#[derive(Clone, Debug, Default)]
pub struct ToolDetailsCache {
    entries: HashMap<CallId, ToolCallDetails>,
    order: VecDeque<CallId>,
    in_flight: HashSet<CallId>,
    version: u64,
}

impl ToolDetailsCache {
    pub fn get(&self, call_id: &CallId) -> Option<&ToolCallDetails> {
        self.entries.get(call_id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Monotonic counter bumped whenever an entry is inserted or cleared.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Marks `call_id` as in-flight if not already cached or requested; returns `true` when the
    /// caller should send `Request::GetToolCall`.
    pub fn begin_fetch(&mut self, call_id: &CallId) -> bool {
        if self.entries.contains_key(call_id) || self.in_flight.contains(call_id) {
            return false;
        }
        if self.in_flight.len() >= MAX_TOOL_DETAILS_IN_FLIGHT {
            return false;
        }
        self.in_flight.insert(call_id.clone());
        true
    }

    /// Releases an in-flight marker after a failed or empty response.
    pub fn fail_fetch(&mut self, call_id: &CallId) {
        self.in_flight.remove(call_id);
    }

    /// Inserts `details`, evicting the oldest entry if the cache is at capacity.
    pub fn insert(&mut self, details: ToolCallDetails) {
        let call_id = details.call_id.clone();
        self.in_flight.remove(&call_id);
        if let std::collections::hash_map::Entry::Occupied(mut entry) =
            self.entries.entry(call_id.clone())
        {
            entry.insert(details);
            self.version = self.version.wrapping_add(1);
            return;
        }
        while self.entries.len() >= MAX_TOOL_DETAILS_CACHE {
            let Some(oldest) = self.order.pop_front() else {
                self.entries.clear();
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(call_id.clone());
        self.entries.insert(call_id, details);
        self.version = self.version.wrapping_add(1);
    }

    /// Drops all cached tool details and in-flight markers.
    pub fn clear(&mut self) {
        if !self.entries.is_empty() || !self.in_flight.is_empty() {
            self.version = self.version.wrapping_add(1);
        }
        self.entries.clear();
        self.order.clear();
        self.in_flight.clear();
    }
}

/// Maps wire [`SessionStatusKind`] to the GUI [`SessionStatus`] badge.
pub fn map_session_status(kind: SessionStatusKind) -> SessionStatus {
    match kind {
        SessionStatusKind::Idle | SessionStatusKind::Done => SessionStatus::Idle,
        SessionStatusKind::Working => SessionStatus::Running,
        SessionStatusKind::NeedsInput => SessionStatus::WaitingForInput,
    }
}

/// Bounded map of per-session live status badges observed from `Event::SessionStatus` and
/// active session state.
///
/// Owner: `AppModel`.
/// Cap: [`MAX_SESSION_STATUSES`] entries (FIFO eviction of idle entries first, then oldest).
/// Invalidation: updated on `Event::SessionStatus`, `TurnEnded`, and pruned on `ListSessions`.
#[derive(Clone, Debug, Default)]
pub struct SessionStatusMap {
    statuses: HashMap<SessionId, SessionStatus>,
    order: VecDeque<SessionId>,
}

impl SessionStatusMap {
    pub fn get(&self, id: &SessionId) -> SessionStatus {
        self.statuses
            .get(id)
            .copied()
            .unwrap_or(SessionStatus::Idle)
    }

    pub fn len(&self) -> usize {
        self.statuses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.statuses.is_empty()
    }

    pub fn set(&mut self, id: SessionId, status: SessionStatus) {
        if status == SessionStatus::Idle {
            if self.statuses.remove(&id).is_some() {
                self.order.retain(|existing| existing != &id);
            }
            return;
        }
        if let std::collections::hash_map::Entry::Occupied(mut entry) =
            self.statuses.entry(id.clone())
        {
            entry.insert(status);
            return;
        }
        while self.statuses.len() >= MAX_SESSION_STATUSES {
            let Some(oldest) = self.order.pop_front() else {
                self.statuses.clear();
                break;
            };
            self.statuses.remove(&oldest);
        }
        self.order.push_back(id.clone());
        self.statuses.insert(id, status);
    }

    pub fn apply_wire_status(&mut self, id: SessionId, kind: SessionStatusKind) {
        self.set(id, map_session_status(kind));
    }

    pub fn remove(&mut self, id: &SessionId) {
        if self.statuses.remove(id).is_some() {
            self.order.retain(|existing| existing != id);
        }
    }

    /// Retains only entries present in `known` (or currently non-idle live sessions).
    pub fn prune_to(&mut self, known: &HashSet<SessionId>) {
        self.statuses.retain(|id, status| {
            known.contains(id)
                || matches!(
                    status,
                    SessionStatus::Running | SessionStatus::WaitingForInput
                )
        });
        self.order.retain(|id| self.statuses.contains_key(id));
    }

    pub fn clear(&mut self) {
        self.statuses.clear();
        self.order.clear();
    }
}

/// Bounded trailing transcript cache for the currently open [`crate::overlays::peek::AgentPeek`].
///
/// Owner: `AppModel`.
/// Cap: 1 subagent, at most [`MAX_PEEK_ITEMS`] items.
/// Invalidation: cleared when peek closes, switches agent, or the session resets.
#[derive(Clone, Debug, Default)]
pub struct PeekTranscriptCache {
    agent: Option<AgentId>,
    items: Vec<TranscriptItem>,
    version: u64,
}

impl PeekTranscriptCache {
    pub fn agent(&self) -> Option<&AgentId> {
        self.agent.as_ref()
    }

    pub fn items(&self) -> &[TranscriptItem] {
        &self.items
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn open(&mut self, agent: AgentId) {
        if self.agent.as_ref() != Some(&agent) {
            self.agent = Some(agent);
            self.items.clear();
            self.version = self.version.wrapping_add(1);
        }
    }

    pub fn set_items(&mut self, agent: &AgentId, mut items: Vec<TranscriptItem>) {
        if self.agent.as_ref() != Some(agent) {
            return;
        }
        if items.len() > MAX_PEEK_ITEMS {
            let drain = items.len() - MAX_PEEK_ITEMS;
            items.drain(0..drain);
        }
        self.items = items;
        self.version = self.version.wrapping_add(1);
    }

    pub fn upsert_item(&mut self, item: &TranscriptItem) -> bool {
        if self.agent.as_ref() != Some(&item.agent) {
            return false;
        }
        if let Some(slot) = self
            .items
            .iter_mut()
            .find(|existing| existing.seq == item.seq)
        {
            *slot = item.clone();
        } else {
            self.items.push(item.clone());
            if self.items.len() > MAX_PEEK_ITEMS {
                let drain = self.items.len() - MAX_PEEK_ITEMS;
                self.items.drain(0..drain);
            }
        }
        self.version = self.version.wrapping_add(1);
        true
    }

    pub fn append_delta(
        &mut self,
        agent: &AgentId,
        item_seq: u64,
        delta: &str,
        reasoning: bool,
    ) -> bool {
        if self.agent.as_ref() != Some(agent) || delta.is_empty() {
            return false;
        }
        let Some(slot) = self
            .items
            .iter_mut()
            .find(|existing| existing.seq == item_seq)
        else {
            return false;
        };
        match &mut slot.kind {
            pled_harness_types::TranscriptKind::Assistant { text, .. } if !reasoning => {
                text.push_str(delta);
                self.version = self.version.wrapping_add(1);
                true
            }
            pled_harness_types::TranscriptKind::Reasoning { text, .. } if reasoning => {
                text.push_str(delta);
                self.version = self.version.wrapping_add(1);
                true
            }
            pled_harness_types::TranscriptKind::User { .. }
            | pled_harness_types::TranscriptKind::Assistant { .. }
            | pled_harness_types::TranscriptKind::Reasoning { .. }
            | pled_harness_types::TranscriptKind::ToolCall { .. }
            | pled_harness_types::TranscriptKind::Notice { .. }
            | pled_harness_types::TranscriptKind::Permission(_)
            | pled_harness_types::TranscriptKind::Question { .. }
            | pled_harness_types::TranscriptKind::Images { .. }
            | pled_harness_types::TranscriptKind::BashCommand { .. }
            | pled_harness_types::TranscriptKind::AgentMessage { .. } => false,
        }
    }

    pub fn clear(&mut self) {
        if self.agent.is_some() || !self.items.is_empty() {
            self.version = self.version.wrapping_add(1);
        }
        self.agent = None;
        self.items.clear();
    }
}
