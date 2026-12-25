//! Transcript cells, streaming updates and cache invalidation.
//!
//! This module holds the transcript and how items land in it (`upsert`, the
//! client's own rows, permission prompts). The rest is split by concern:
//! `transcript_cell` (the cell types and their byte weight),
//! `transcript_evict` (cell and byte caps, history pages),
//! `transcript_stream` (deltas and tool output) and `transcript_tasks` (task outcomes).

use std::collections::{HashMap, VecDeque};

use pled_harness_types::{
    PermissionId, PermissionRequest, TaskId, TaskOutcome, ToolStatus, TranscriptItem,
    TranscriptKind,
};

#[path = "tool_stream.rs"]
mod tool_stream;
#[path = "transcript_cell.rs"]
mod transcript_cell;
#[path = "transcript_evict.rs"]
mod transcript_evict;
#[path = "transcript_stream.rs"]
mod transcript_stream;
#[path = "transcript_tasks.rs"]
mod transcript_tasks;

pub use tool_stream::{MAX_TOOL_STREAM_CHARS, MAX_TOOL_STREAMS, ToolStreamView, ToolStreams};
use transcript_cell::cell_bytes;
pub use transcript_cell::{
    BackgroundKind, BackgroundOutcome, BackgroundResult, Cell, CellKind, PermExplain,
    explain_level_name, is_persisted_item_seq, latest_persisted_item_seq,
};

#[cfg(test)]
#[path = "transcript_tests.rs"]
mod transcript_tests;

/// Ceiling on the bytes one transcript holds client-side. The cell cap counts
/// rows, not weight: a hundred tool calls with 2 MiB previews pass any cell cap
/// and still pin hundreds of megabytes. The daemon's own tail is capped at
/// 4 MiB per session, so this leaves room for a full session of growth before
/// the oldest cells start dropping.
pub const MAX_TRANSCRIPT_BYTES: usize = 16 * 1024 * 1024;

/// The high bit of a cell id marks it as the client's own. Daemon item seqs
/// are a per-session counter starting at zero; client rows (notices, gaps,
/// finished background jobs) used to be keyed by a wall clock or by an event
/// seq, and both alias that counter: two notices in the same millisecond
/// replaced each other, a permission row could land on top of a transcript
/// item, and one evicted client row pushed the eviction floor past every real
/// seq so later items were dropped as "already evicted".
const CLIENT_ID_TAG: u64 = 1 << 63;

fn is_client_id(id: u64) -> bool {
    id & CLIENT_ID_TAG != 0
}

/// A reasoning block ends where the next daemon item starts. `next` is
/// that daemon item; client rows before it (a notice can land mid-thought) are
/// walked past, never taken as the end. Set once; the version bump re-renders
/// the cached block.
fn seal_reasoning(cells: &mut VecDeque<Cell>, next: usize) {
    let Some(next_ts) = cells
        .get(next)
        .filter(|cell| !is_client_id(cell.id))
        .map(|cell| cell.ts_ms)
    else {
        return;
    };
    let Some(index) = (0..next).rev().find(|&i| !is_client_id(cells[i].id)) else {
        return;
    };
    if cells[index].stats.is_some()
        || !matches!(
            cells[index].kind,
            CellKind::Item(TranscriptKind::Reasoning { .. })
        )
    {
        return;
    }
    // A thought that opens the turn started when the user's message was sent:
    // providers that send their reasoning in one burst at the end (Devin) would
    // otherwise always read "Thought for 0s".
    let started = (0..index)
        .rev()
        .find(|&i| !is_client_id(cells[i].id))
        .filter(|&i| matches!(cells[i].kind, CellKind::Item(TranscriptKind::User { .. })))
        .map_or(cells[index].ts_ms, |i| {
            cells[i].ts_ms.min(cells[index].ts_ms)
        });
    let cell = &mut cells[index];
    let secs = next_ts.saturating_sub(started) / 1000;
    cell.stats = Some(crate::state::stats::CellStats::Reasoning(secs));
    cell.version = cell.version.wrapping_add(1);
}

/// Bytes of answer or reasoning text in `kind`: what the turn's token
/// estimate counts.
fn spoken_bytes(kind: &CellKind) -> usize {
    if let CellKind::Item(
        TranscriptKind::Reasoning { text, .. } | TranscriptKind::Assistant { text, .. },
    ) = kind
    {
        text.len()
    } else {
        0
    }
}

/// The GUI keeps its render cache synchronized with transcript eviction and resets.
pub trait TranscriptRender: Default {
    fn clear(&mut self) {}
    fn invalidate_cell(&mut self, _cell_id: u64) {}
}

impl TranscriptRender for () {}

pub struct Transcript<R: TranscriptRender = ()> {
    pub cells: VecDeque<Cell>,
    pub max_cells: usize,
    /// Ceiling on the estimated resident bytes of the cells; see
    /// `MAX_TRANSCRIPT_BYTES`.
    pub max_bytes: usize,
    /// Estimated resident bytes per cell id, kept in step with `bytes` by every
    /// path that adds, replaces or drops a cell.
    cell_bytes: HashMap<u64, usize>,
    bytes: usize,
    /// Permission prompts among the cells, kept in step by every path that
    /// adds, replaces or resolves one (`append_indexed`, `prepend`,
    /// `resolve_permission`); eviction never drops one (they are pinned).
    pending_permissions: usize,
    /// Monotonic source of client-allocated cell ids; survives `reset` so an id
    /// is never handed out twice in one session.
    next_client_id: u64,
    evicted_floor: Option<u64>,
    pub render: R,
    /// The streaming row is pinned during history pagination and eviction.
    live_cell: Option<u64>,
    /// Output received so far for each running tool call, keyed by cell id.
    /// The wire item carries no partial output, so the live body of a running
    /// call lives here until that call's final item replaces it.
    pub tool_streams: ToolStreams,
    /// How each backgrounded task ended, for the tool rows that report it
    /// (`transcript_tasks`). Only finished tasks: a running one needs no entry.
    pub task_outcomes: HashMap<TaskId, TaskOutcome>,
    pub has_more_history: bool,
    /// Set while a `GetHistory` request is in flight.
    pub loading_history: bool,
    /// Reasoning and answer bytes since the last user message
    /// (`turn_output_tokens`).
    turn_bytes: usize,
}

impl<R: TranscriptRender> Transcript<R> {
    pub fn new(max_cells: usize) -> Self {
        Self {
            cells: VecDeque::new(),
            max_cells,
            max_bytes: MAX_TRANSCRIPT_BYTES,
            cell_bytes: HashMap::new(),
            bytes: 0,
            pending_permissions: 0,
            next_client_id: 0,
            evicted_floor: None,
            render: R::default(),
            live_cell: None,
            tool_streams: ToolStreams::default(),
            task_outcomes: HashMap::new(),
            has_more_history: false,
            loading_history: false,
            turn_bytes: 0,
        }
    }

    /// Replace everything (snapshot).
    pub fn reset(&mut self, items: Vec<TranscriptItem>, has_more: bool) {
        self.cells.clear();
        self.render.clear();
        self.cell_bytes.clear();
        self.bytes = 0;
        self.turn_bytes = 0;
        self.pending_permissions = 0;
        self.evicted_floor = None;
        self.live_cell = None;
        self.tool_streams.clear();
        self.task_outcomes.clear();
        self.loading_history = false;
        self.has_more_history = has_more;

        for item in items {
            self.append_indexed(Cell {
                id: item.seq,
                kind: CellKind::Item(item.kind),
                version: 0,
                ts_ms: item.ts_ms,
                stats: None,
                perm_explain: None,
            });
        }
        self.enforce_limits();
    }

    /// Estimated resident bytes of the cells on screen.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// An `Images` or `Files` row landed at `seq`: the user message before it (one row back,
    /// or two when the images sit between) now draws without its bottom row (the
    /// attachments close the band), so its version bumps.
    pub(crate) fn link_attachments(&mut self, seq: u64) {
        for back in 1..=2 {
            let Some(user_seq) = seq.checked_sub(back) else {
                return;
            };
            if let Some(cell) = self.cells.iter_mut().find(|cell| {
                cell.id == user_seq
                    && matches!(cell.kind, CellKind::Item(TranscriptKind::User { .. }))
            }) {
                cell.version = cell.version.wrapping_add(1);
                return;
            }
        }
    }

    /// Where a cell sits in `cells`. A scan rather than an id→position map:
    /// `cells` is a public deque, and every map that claimed to mirror it went
    /// stale the moment something else touched it — evicting one row and
    /// appending another leaves the length identical, and a lookup that trusted
    /// the stale map appended a second copy of a row already on screen.
    fn cell_index(&self, cell_id: u64) -> Option<usize> {
        self.cells.iter().rposition(|cell| cell.id == cell_id)
    }

    fn set_cell_bytes(&mut self, id: u64, size: usize) {
        self.bytes = self
            .bytes
            .saturating_sub(self.cell_bytes.remove(&id).unwrap_or(0))
            .saturating_add(size);
        self.cell_bytes.insert(id, size);
    }

    fn forget_bytes(&mut self, id: u64) -> usize {
        let size = self.cell_bytes.remove(&id).unwrap_or(0);
        self.bytes = self.bytes.saturating_sub(size);
        size
    }

    /// A client id no daemon item could carry: monotonic, and never handed out
    /// twice in one session.
    fn allocate_client_id(&mut self) -> u64 {
        loop {
            self.next_client_id = self.next_client_id.wrapping_add(1) & !CLIENT_ID_TAG;
            if self.next_client_id != 0 {
                return CLIENT_ID_TAG | self.next_client_id;
            }
        }
    }

    fn append_indexed(&mut self, cell: Cell) {
        let size = cell_bytes(&cell);
        if let Some(index) = self.cell_index(cell.id) {
            self.set_cell_bytes(cell.id, size);
            self.count_permission(&cell.kind, true);
            self.turn_bytes = self.turn_bytes.saturating_add(spoken_bytes(&cell.kind));
            let old = std::mem::replace(&mut self.cells[index], cell);
            self.turn_bytes = self.turn_bytes.saturating_sub(spoken_bytes(&old.kind));
            self.count_permission(&old.kind, false);
            return;
        }
        self.set_cell_bytes(cell.id, size);
        self.count_permission(&cell.kind, true);
        self.turn_bytes = if matches!(cell.kind, CellKind::Item(TranscriptKind::User { .. })) {
            0
        } else {
            self.turn_bytes.saturating_add(spoken_bytes(&cell.kind))
        };
        self.cells.push_back(cell);
        let last = self.cells.len() - 1;
        seal_reasoning(&mut self.cells, last);
    }

    /// Estimated output tokens of the turn on screen: bytes/4 of the reasoning
    /// and answer text since the last user message. A running total (cell
    /// writes and deltas keep it), so the activity line reads it in
    /// O(1) every frame; the provider reports real usage only at turn end.
    pub fn turn_output_tokens(&self) -> u64 {
        self.turn_bytes.div_ceil(4) as u64
    }

    /// Keep `pending_permissions` in step with a cell of `kind` coming in
    /// (`added`) or going out.
    pub(super) fn count_permission(&mut self, kind: &CellKind, added: bool) {
        if !matches!(kind, CellKind::Item(TranscriptKind::Permission(_))) {
            return;
        }
        self.pending_permissions = if added {
            self.pending_permissions.saturating_add(1)
        } else {
            self.pending_permissions.saturating_sub(1)
        };
    }

    /// Permission prompts still waiting for a verdict.
    pub fn pending_permissions(&self) -> usize {
        self.pending_permissions
    }

    /// The verdict on `permission` landed: its prompt turns into the notice
    /// `notice` makes of the request. False when no prompt carries it.
    pub fn resolve_permission(
        &mut self,
        permission: &PermissionId,
        notice: impl FnOnce(&PermissionRequest) -> (pled_harness_types::ToastLevel, String),
    ) -> bool {
        let Some(index) = self.permission_cell_index(permission) else {
            return false;
        };
        let cell = &mut self.cells[index];
        let CellKind::Item(TranscriptKind::Permission(req)) = &cell.kind else {
            return false;
        };
        let (level, text) = notice(req);
        cell.kind = CellKind::Item(TranscriptKind::Notice { level, text });
        cell.perm_explain = None;
        cell.version = cell.version.wrapping_add(1);
        self.pending_permissions = self.pending_permissions.saturating_sub(1);
        true
    }

    /// `ItemAdded` / `ItemUpdated`: insert or replace by seq.
    pub fn upsert(&mut self, item: TranscriptItem) {
        let seq = item.seq;
        if self.is_evicted(seq) {
            return;
        }
        if let TranscriptKind::Assistant { complete, .. }
        | TranscriptKind::Reasoning { complete, .. } = &item.kind
        {
            if !complete {
                self.live_cell = Some(seq);
            } else if self.live_cell == Some(seq) {
                self.live_cell = None;
            }
        }
        let attachment = matches!(
            item.kind,
            TranscriptKind::Images { .. } | TranscriptKind::Files { .. }
        );
        self.insert_or_replace(seq, item.kind, item.ts_ms);
        if attachment {
            self.link_attachments(seq);
        }
        self.enforce_limits();
    }

    /// Append a row the client invented (a notice, a gap, a finished
    /// background job). Its identity is allocated here rather than taken from
    /// the caller: callers hand over a wall clock or an event seq, and keying a
    /// cell by either puts it in the daemon's seq space, where it can overwrite
    /// a transcript item.
    pub fn push_cell(&mut self, mut cell: Cell) {
        cell.id = self.allocate_client_id();
        self.append_indexed(cell);
        self.enforce_limits();
    }

    /// Index of the prompt row carrying `permission`, if it is still on screen.
    fn permission_cell_index(&self, permission: &PermissionId) -> Option<usize> {
        self.cells.iter().position(|cell| {
            matches!(
                &cell.kind,
                CellKind::Item(TranscriptKind::Permission(existing)) if &existing.id == permission
            )
        })
    }

    fn refresh_permission_cell(&mut self, index: usize, req: PermissionRequest, ts_ms: u64) {
        let cell = &mut self.cells[index];
        cell.kind = CellKind::Item(TranscriptKind::Permission(req));
        cell.version = cell.version.wrapping_add(1);
        cell.ts_ms = ts_ms;
    }

    /// Insert or refresh the pending-permission prompt for `req`, keyed on the
    /// permission id rather than a seq: the daemon emits the same request
    /// twice (`PermissionRequested`, then an `ItemAdded` transcript item) and
    /// a snapshot repeats it via `pending_permissions`. The first write keeps
    /// the slot — later writes refresh the request in place, so the prompt
    /// never renders twice and any `perm_explain` state survives the
    /// duplicate. A prompt that arrives as an event has no transcript item seq
    /// to key on, so it is filed under a client id (see `push_cell`).
    pub fn upsert_permission(&mut self, req: PermissionRequest, ts_ms: u64, _fallback_id: u64) {
        if let Some(index) = self.permission_cell_index(&req.id) {
            self.refresh_permission_cell(index, req, ts_ms);
            return;
        }
        self.push_cell(Cell {
            id: 0,
            kind: CellKind::Item(TranscriptKind::Permission(req)),
            version: 0,
            ts_ms,
            stats: None,
            perm_explain: None,
        });
    }

    /// Fold a permission explanation into every cell still carrying the
    /// pending request — the `PermissionRequested` row and the transcript
    /// item share the request's id. Returns true when at least one live
    /// prompt took it; false means the request already resolved and its
    /// prompt is gone.
    pub fn set_perm_explain(&mut self, permission: &PermissionId, explain: &PermExplain) -> bool {
        let mut landed = false;
        for cell in &mut self.cells {
            if matches!(
                &cell.kind,
                CellKind::Item(TranscriptKind::Permission(req)) if req.id == *permission
            ) {
                cell.perm_explain = Some(explain.clone());
                cell.version = cell.version.wrapping_add(1);
                landed = true;
            }
        }
        landed
    }

    fn insert_or_replace(&mut self, seq: u64, kind: TranscriptKind, ts_ms: u64) {
        // A call that is no longer running owns its body: the daemon's final
        // preview replaces the live bytes, and keeping them would hold output
        // that is no longer on screen.
        if matches!(
            kind,
            TranscriptKind::ToolCall {
                status: ToolStatus::Ok
                    | ToolStatus::Error
                    | ToolStatus::Backgrounded
                    | ToolStatus::Denied,
                ..
            }
        ) {
            self.tool_streams.remove(seq);
        }

        // A permission item is the same prompt `PermissionRequested` already
        // rendered — keyed by request id so the daemon's double emission
        // lands on one cell instead of prompting twice. When the prompt is not
        // on screen yet, the item's own seq is the right key: a history page
        // that repeats this item has to find the cell it already made.
        if let TranscriptKind::Permission(req) = kind {
            if let Some(index) = self.permission_cell_index(&req.id) {
                self.refresh_permission_cell(index, req, ts_ms);
                return;
            }
            if self.is_evicted(seq) {
                return;
            }
            self.append_indexed(Cell {
                id: seq,
                kind: CellKind::Item(TranscriptKind::Permission(req)),
                version: 0,
                ts_ms,
                stats: None,
                perm_explain: None,
            });
            return;
        }
        if self.is_evicted(seq) {
            return;
        }
        let (version, stats, perm_explain) = self
            .cell_index(seq)
            .map(|index| {
                let existing = &self.cells[index];
                (
                    existing.version.wrapping_add(1),
                    existing.stats,
                    existing.perm_explain.clone(),
                )
            })
            .unwrap_or((0, None, None));
        self.append_indexed(Cell {
            id: seq,
            kind: CellKind::Item(kind),
            version,
            ts_ms,
            stats,
            perm_explain,
        });
    }
}
