//! Transcript cells with a bounded render cache and paced streaming.
//!
//! This module holds the transcript and how items land in it (`upsert`, the
//! client's own rows, permission prompts). The rest is split by concern:
//! `transcript_cell` (the cell types and their byte weight),
//! `transcript_evict` (cell and byte caps, history pages),
//! `transcript_stream` (paced reveal, tool output) and `transcript_view`
//! (scroll, rows under the pointer, expansion and exploration groups).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use pled_harness_render::{StreamBuffer, StreamKind};
use pled_harness_types::{
    ImageRef, PermissionId, PermissionRequest, TaskId, TaskOutcome, ToolStatus, TranscriptItem,
    TranscriptKind,
};

#[path = "cell_extent.rs"]
pub mod cell_extent;
#[path = "transcript_group.rs"]
pub mod group;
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
#[path = "transcript_view.rs"]
mod transcript_view;

pub use group::{GroupHead, Segment};
pub use tool_stream::{MAX_TOOL_STREAM_CHARS, MAX_TOOL_STREAMS, ToolStreamView, ToolStreams};
use transcript_cell::cell_bytes;
pub use transcript_cell::{
    BackgroundKind, BackgroundOutcome, BackgroundResult, Cell, CellKind, HeaderInfo, HeaderPlace,
    MascotKind, PermExplain, day_index, explain_level_name,
};

#[cfg(test)]
#[path = "transcript_tests.rs"]
mod transcript_tests;

pub type StableRevision = (u64, usize);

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

/// A reasoning block ends where the next daemon item starts: the head of the
/// block (`ui::cells`, under `ui.show_thinking`) reads that span. `next` is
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

/// Frontend-owned render cache attached to a [`Transcript`].
///
/// The default `()` implementation is a no-op for headless callers, tests and
/// frontends that keep their layout cache outside `Transcript`. `pled-harness-tui`
/// supplies its ratatui line cache, render profile and terminal image cache
/// here so `reset`, eviction, expansion toggles and history prepends keep them
/// synchronized without leaking ratatui types into `pled-harness-app`.
pub trait TranscriptRender: Default {
    /// Drop all cached rendering state (`Transcript::reset`).
    fn clear(&mut self) {}
    /// Invalidate cached output for `cell_id` (eviction or expansion toggle).
    fn invalidate_cell(&mut self, _cell_id: u64) {}
    /// Whether reasoning blocks are currently shown (controls exploration-group folding).
    fn thinking(&self) -> bool {
        false
    }
    /// Rendered line shift produced by prepending `prefix` cells at the front of `cells`.
    fn measure_prepend(
        &mut self,
        _cells: &VecDeque<Cell>,
        _prefix: usize,
        _expanded: &HashSet<u64>,
        _tool_streams: &ToolStreams,
    ) -> usize {
        0
    }
}

impl TranscriptRender for () {}

/// The images of the `Images` row that follows the user message at `index`
/// (the daemon writes it at the next seq), when there is one.
pub fn attached_images(cells: &VecDeque<Cell>, index: usize) -> Option<&[ImageRef]> {
    let user = cells.get(index)?;
    let next = cells.get(index.checked_add(1)?)?;
    let is_user = matches!(user.kind, CellKind::Item(TranscriptKind::User { .. }));
    if let CellKind::Item(TranscriptKind::Images { images }) = &next.kind
        && is_user
        && user.id.checked_add(1) == Some(next.id)
    {
        Some(images)
    } else {
        None
    }
}

pub struct Transcript<R: TranscriptRender = ()> {
    pub cells: VecDeque<Cell>,
    /// Non-persisted banner drawn above the first cell. Kept out of `cells` so a
    /// transcript item can never collide with it by seq.
    pub header: Option<HeaderInfo>,
    /// Bumped on every header change so the render cache can key on it.
    pub header_version: u32,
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
    /// `resolve_permission`); eviction never drops one (they are pinned). Read
    /// on every loop pass (`needs_anim_tick`), where a scan of the cells was.
    pending_permissions: usize,
    /// Scroll offset in rendered lines from the bottom; 0 = follow the tail.
    pub scroll_from_bottom: usize,
    /// Total rendered line count recorded by the most recent draw. `None` before first draw.
    pub rendered_lines: Option<usize>,
    /// Viewport height recorded by the most recent draw. `None` before first draw.
    pub viewport_height: Option<usize>,
    /// Index of the content line drawn at the top of the viewport by the most
    /// recent draw. Selection is anchored to content lines, so this is what maps
    /// a screen row to the line the reader actually clicked on.
    pub first_visible_line: usize,
    /// Cells whose output is shown in full instead of the first few lines.
    pub expanded: HashSet<u64>,
    /// Which content lines belong to which cell, from the most recent draw:
    /// `(cell id, first line, one past the last)`. This is how a click on a row
    /// finds the cell under it.
    pub cell_lines: Vec<(u64, usize, usize)>,
    /// The header rows of every exploration group of the most recent draw: a
    /// click there opens the whole group rather than one call of it.
    pub group_heads: Vec<GroupHead>,
    /// Line count of every block as last measured, so a frame lays the whole
    /// transcript out but renders only what overlaps the viewport; see
    /// `cell_extent` for cap and invalidation.
    pub extents: cell_extent::CellExtents,
    /// Blocks the most recent draw rendered or fetched (not answered from
    /// `extents`): what a frame costs beyond the layout pass.
    pub cells_laid_out: usize,
    pub stable_revisions: HashMap<u64, StableRevision>,
    pub cell_line_index: HashMap<u64, usize>,
    /// Monotonic source of client-allocated cell ids; survives `reset` so an id
    /// is never handed out twice in one session.
    next_client_id: u64,
    evicted_floor: Option<u64>,
    /// Opaque frontend-owned render cache (ratatui `LineCache` + `ImageCellCache`
    /// in `pled-harness-tui`; `()` or a GPUI cache in `pled-harness-gui`).
    pub render: R,
    /// Streaming reveal buffer for the live assistant cell (`live_cell`).
    pub stream: Option<StreamBuffer>,
    pub live_cell: Option<u64>,
    /// Output received so far for each running tool call, keyed by cell id.
    /// The wire item carries no partial output, so the live body of a running
    /// call lives here until that call's final item replaces it.
    pub tool_streams: ToolStreams,
    /// How each backgrounded task ended, for the tool rows that report it
    /// (`transcript_tasks`). Only finished tasks: a running one needs no entry.
    pub task_outcomes: HashMap<TaskId, TaskOutcome>,
    /// What those finished tasks printed, for the cards that show it
    /// (`transcript_tasks`). Capped; emptied by `reset`.
    pub task_tails: super::task_output::TaskOutputCache,
    /// Final item received while the paced reveal still has backlog: applied when the
    /// backlog drains so the tail of an answer does not pop in at once.
    pub pending_final: Option<TranscriptItem>,
    /// Hidden text that arrived but is not revealed yet is inside `stream`.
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
            header: None,
            header_version: 0,
            max_cells,
            max_bytes: MAX_TRANSCRIPT_BYTES,
            cell_bytes: HashMap::new(),
            bytes: 0,
            pending_permissions: 0,
            scroll_from_bottom: 0,
            rendered_lines: None,
            viewport_height: None,
            first_visible_line: 0,
            expanded: HashSet::new(),
            cell_lines: Vec::new(),
            group_heads: Vec::new(),
            extents: cell_extent::CellExtents::default(),
            cells_laid_out: 0,
            stable_revisions: HashMap::new(),
            cell_line_index: HashMap::new(),
            next_client_id: 0,
            evicted_floor: None,
            render: R::default(),
            stream: None,
            live_cell: None,
            tool_streams: ToolStreams::default(),
            task_outcomes: HashMap::new(),
            task_tails: super::task_output::TaskOutputCache::default(),
            pending_final: None,
            has_more_history: false,
            loading_history: false,
            turn_bytes: 0,
        }
    }

    /// Replace everything (snapshot).
    pub fn reset(&mut self, items: Vec<TranscriptItem>, has_more: bool) {
        self.cells.clear();
        self.render.clear();
        self.extents.clear();
        self.stable_revisions.clear();
        self.cell_line_index.clear();
        self.cell_bytes.clear();
        self.bytes = 0;
        self.turn_bytes = 0;
        self.pending_permissions = 0;
        self.evicted_floor = None;
        self.stream = None;
        self.live_cell = None;
        self.tool_streams.clear();
        self.task_tails.clear();
        self.pending_final = None;
        self.expanded.clear();
        self.cell_lines.clear();
        self.group_heads.clear();
        self.scroll_from_bottom = 0;
        self.first_visible_line = 0;
        self.loading_history = false;
        self.rendered_lines = None;
        self.viewport_height = None;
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

    /// An `Images` row landed at `seq`: the user message before it now draws
    /// without its bottom row (the images close the band), so its version bumps.
    pub(crate) fn link_images(&mut self, seq: u64) {
        let Some(user_seq) = seq.checked_sub(1) else {
            return;
        };
        if let Some(cell) = self.cells.iter_mut().find(|cell| {
            cell.id == user_seq && matches!(cell.kind, CellKind::Item(TranscriptKind::User { .. }))
        }) {
            cell.version = cell.version.wrapping_add(1);
        }
    }

    /// Hashes of the newest `n` images of this transcript, newest first:
    /// the ones drawn with real graphics (`[ui] images_live`).
    pub fn newest_image_hashes(&self, n: u16) -> Vec<String> {
        let n = usize::from(n);
        let mut out = Vec::with_capacity(n);
        for cell in self.cells.iter().rev() {
            if out.len() >= n {
                break;
            }
            if let CellKind::Item(TranscriptKind::Images { images }) = &cell.kind {
                for image in images.iter().rev() {
                    if out.len() < n && !out.contains(&image.hash) {
                        out.push(image.hash.clone());
                    }
                }
            }
        }
        out
    }

    /// Where a cell sits in `cells`. A scan rather than an id→position map:
    /// `cells` is a public deque, and every map that claimed to mirror it went
    /// stale the moment something else touched it — evicting one row and
    /// appending another leaves the length identical, and a lookup that trusted
    /// the stale map appended a second copy of a row already on screen.
    fn cell_index(&self, cell_id: u64) -> Option<usize> {
        self.cells.iter().position(|cell| cell.id == cell_id)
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
    /// writes and the stream reveal keep it), so the activity line reads it in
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

    /// Set or update the non-persisted header banner.
    pub fn set_header(&mut self, info: HeaderInfo) {
        if self.header.as_ref() == Some(&info) {
            return;
        }
        self.header = Some(info);
        self.header_version = self.header_version.wrapping_add(1);
    }

    /// `ItemAdded` / `ItemUpdated`: insert or replace by seq. Assistant/Reasoning items
    /// that are not complete become the live cell with an empty revealed text.
    pub fn upsert(&mut self, item: TranscriptItem, now: Instant) {
        let seq = item.seq;
        if self.is_evicted(seq) {
            return;
        }
        match item.kind {
            TranscriptKind::Assistant { text, complete } => {
                if !complete {
                    let kind = TranscriptKind::Assistant {
                        text: String::new(),
                        complete: false,
                    };
                    self.insert_or_replace(seq, kind, item.ts_ms);
                    self.set_live_cell(seq, now);
                    if !text.is_empty()
                        && let Some(sb) = self.stream.as_mut()
                    {
                        sb.push(StreamKind::Text, &text);
                    }
                } else {
                    if self.live_cell == Some(seq) && self.has_backlog() {
                        self.pending_final = Some(TranscriptItem {
                            seq,
                            agent: item.agent,
                            ts_ms: item.ts_ms,
                            kind: TranscriptKind::Assistant {
                                text,
                                complete: true,
                            },
                        });
                        return;
                    }
                    if self.live_cell == Some(seq) {
                        self.live_cell = None;
                        self.stream = None;
                    }
                    let kind = TranscriptKind::Assistant {
                        text,
                        complete: true,
                    };
                    self.insert_or_replace(seq, kind, item.ts_ms);
                }
            }
            TranscriptKind::Reasoning { text, complete } => {
                if !complete {
                    let kind = TranscriptKind::Reasoning {
                        text: String::new(),
                        complete: false,
                    };
                    self.insert_or_replace(seq, kind, item.ts_ms);
                    self.set_live_cell(seq, now);
                    if !text.is_empty()
                        && let Some(sb) = self.stream.as_mut()
                    {
                        sb.push(StreamKind::Reasoning, &text);
                    }
                } else {
                    if self.live_cell == Some(seq) && self.has_backlog() {
                        self.pending_final = Some(TranscriptItem {
                            seq,
                            agent: item.agent,
                            ts_ms: item.ts_ms,
                            kind: TranscriptKind::Reasoning {
                                text,
                                complete: true,
                            },
                        });
                        return;
                    }
                    if self.live_cell == Some(seq) {
                        self.live_cell = None;
                        self.stream = None;
                    }
                    let kind = TranscriptKind::Reasoning {
                        text,
                        complete: true,
                    };
                    self.insert_or_replace(seq, kind, item.ts_ms);
                }
            }
            other => {
                // A terminal cell must never land mid-reveal: the live cell can
                // still hold buffered text that precedes this item on the wire,
                // and appending first would split the answer around the tool.
                // Flushing preserves wire order. Updates to an existing cell
                // replace in place and cannot reorder, so they skip the flush.
                if self.cell_index(seq).is_none() {
                    self.flush_stream();
                }
                let images = matches!(other, TranscriptKind::Images { .. });
                self.insert_or_replace(seq, other, item.ts_ms);
                if images {
                    self.link_images(seq);
                }
            }
        }
        self.enforce_limits();
    }

    /// Append a row the client invented (a notice, a gap, a finished
    /// background job). Its identity is allocated here rather than taken from
    /// the caller: callers hand over a wall clock or an event seq, and keying a
    /// cell by either puts it in the daemon's seq space, where it can overwrite
    /// a transcript item.
    pub fn push_cell(&mut self, mut cell: Cell) {
        if self.has_backlog() || self.has_pending_final() {
            self.flush_stream();
        }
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

    /// Fold an `e`-key explanation state into every cell still carrying the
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
        let stable_len = self
            .cell_index(seq)
            .and_then(|index| self.cells.get(index))
            .and_then(Self::stable_prefix_len);
        self.refresh_stable_revision(seq, stable_len, true);
    }
}
