//! Virtualized session timeline ([`TranscriptView`]) built on `gpui::list` with bottom
//! alignment, tail following, per-cell `MarkdownView` entity caching, inline prompts, and
//! history paging on scroll-to-top.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, FollowMode, ListAlignment, ListOffset,
    ListScrollEvent, ListState, Render, ScrollHandle, SharedString, Subscription, Window, div,
    list, px,
};
use pled_harness_app::state::PermExplain;
use pled_harness_app::state::activity::Phase;
use pled_harness_i18n::t;
use pled_harness_types::{
    CallId, PermissionDecision, PermissionId, QuestionAnswer, QuestionId, TaskId, ToastLevel,
};

use crate::app::{AppModel, CacheInvalidation};
use crate::icons::arrow_down_icon;
use crate::markdown::{MarkdownView, SelectionContextMenuEvent};
use crate::prompts::{InlineInput, PermissionCard, QuestionCard};
use crate::theme::ActiveTheme as _;
use crate::widgets::{Button, ButtonSize, ButtonVariant, Scrollbar, format_error_text};

use super::diff::{
    ScrollAnchorKey, TimelineOp, TimelinePatch, capture_anchor, diff_timeline, resolve_anchor,
};
use super::file_links::CellLinks;
use super::model::{TimelineBuildInput, TimelineEntry, TimelineEntryKind, build_timeline};
use super::navigate::FindState;
use super::reveal::RevealSet;
use super::thinking::{ThinkingExpansion, streaming_answer};
use super::thumb_cache::ThumbCache;
use super::tools::ToolRowStatus;
use super::view_images::OpenImage;
use super::view_render::{PlainStyle, sync_assistant_view, sync_plain_view};
use super::web_previews::WebPreviews;

/// Events emitted by [`TranscriptView`] up to the hosting shell.
#[derive(Clone, Debug, PartialEq)]
pub enum TranscriptViewEvent {
    SelectionContextMenu(SelectionContextMenuEvent),
    LinkClicked(SharedString),
    /// Open `url` in the live WebView preview in the Activity rail.
    PreviewUrl(String),
    /// A local file path to open (attached file chip or PDF/Office `Open`).
    OpenFile(PathBuf),
    PermissionDecision {
        id: PermissionId,
        decision: PermissionDecision,
        reason: Option<String>,
    },
    ExplainPermission(PermissionId),
    AnswerQuestion {
        id: QuestionId,
        answer: QuestionAnswer,
    },
    ShowToolDetails(CallId),
    /// `Show all` on a row whose output the row cuts: open the whole of it.
    ShowToolOutput(CallId),
    /// A background task's row was expanded: its output tail is wanted (retrying unavailable).
    ShowTaskTail(TaskId),
    /// An already-open finished background task row has no cached tail yet (passive fetch).
    EnsureTaskTail(TaskId),
    OpenTask(TaskId),
    LoadOlderHistory,
    OpenModelPicker,
    /// Create a branched session at `item_seq` (optionally exclusive with composer prefill).
    BranchFrom {
        item_seq: u64,
        exclusive: bool,
        prefill: Option<String>,
    },
    /// A lazily materialized assistant cell needs its file links resolved.
    SyncFileLinks,
    /// The find bar closed (Esc or its button): the host returns focus to the composer.
    FindClosed,
    /// The image lightbox closed: the host returns focus to the composer.
    LightboxClosed,
}

pub(super) const MAX_CACHED_MARKDOWN_VIEWS: usize = 48;
const EAGER_TAIL_MARKDOWN_VIEWS: usize = 12;
const VISIBLE_EVICT_PAD: usize = 4;

pub(super) struct CachedMarkdown {
    pub(super) version: u64,
    pub(super) last_used: u64,
    pub(super) entity: Entity<MarkdownView>,
    _sub: Subscription,
}

impl CachedMarkdown {
    pub(super) fn new(
        version: u64,
        last_used: u64,
        entity: Entity<MarkdownView>,
        sub: Subscription,
    ) -> Self {
        Self {
            version,
            last_used,
            entity,
            _sub: sub,
        }
    }
}

/// Virtualized transcript timeline view.
///
/// Cache ownership & bounds:
/// - `markdown_views`: owner [`TranscriptView`]; bounded by `Transcript::max_cells`, drained via
///   [`crate::app::GuiTranscriptRender`] callbacks (`Cleared` / `Cells(ids)`) and reconciled
///   against live assistant cell ids on every [`Self::sync_from_app`].
/// - `permission_cards`: owner [`TranscriptView`]; bounded by currently pending permission cells,
///   dropped immediately once resolved or on reset.
/// - `question_card`: owner [`TranscriptView`]; at most 1 entity, dropped once answered or on reset.
/// - `thumbs`: owner [`TranscriptView`]; decoded image previews, LRU-capped by count and bytes
///   (see [`ThumbCache`]) and cleared on reset.
/// - `lightbox`: owner [`TranscriptView`]; at most one full-size texture, freed on close or reset.
pub struct TranscriptView {
    pub(super) list_state: ListState,
    pub(super) entries: Vec<TimelineEntry>,
    pub(super) markdown_views: HashMap<u64, CachedMarkdown>,
    pub(super) user_views: HashMap<u64, CachedMarkdown>,
    pub(super) notice_views: HashMap<u64, CachedMarkdown>,
    pub(super) view_lru_clock: u64,
    pub(super) last_visible_range: std::ops::Range<usize>,
    pub(super) pending_file_link_sync: bool,
    pub(super) permission_cards: HashMap<PermissionId, Entity<PermissionCard>>,
    pub(super) question_card: Option<(Vec<QuestionId>, Entity<QuestionCard>)>,
    pub(super) expanded_tools: HashSet<u64>,
    /// Tool rows opened while their call ran: the daemon writes a call's record when it
    /// finishes, so their details are fetched then (see [`take_finished`]).
    pub(super) details_after_finish: HashSet<u64>,
    pub(super) expanded_groups: HashSet<u64>,
    pub(super) thinking: ThinkingExpansion,
    /// Pins the auto-opened thinking preview (at most one) to its newest text.
    pub(super) thinking_scroll: ScrollHandle,
    /// Reveal cursors of the live thought and the streaming write preview.
    pub(super) reveal: RevealSet,
    /// The reveal frame timer is running (at most one).
    pub(super) reveal_ticking: bool,
    /// The view painted since the last reveal frame (the reveal's "on screen" test).
    pub(super) rendered: bool,
    /// A pointer drag selection is in progress in one of the message views.
    pub(super) selection_drag: bool,
    /// The drag autoscroll frame timer is running (at most one).
    pub(super) autoscroll_ticking: bool,
    pub(super) expanded_notices: HashSet<u64>,
    pub(super) dismissed_notices: HashSet<u64>,
    /// Most recently copied completed assistant cell `(cell_id, version)` for inline feedback.
    pub(super) copied_assistant: Option<(u64, u64)>,
    behind_tail: bool,
    has_unseen_output: bool,
    pub(super) turn_active: bool,
    can_load_history: bool,
    history_loading: bool,
    /// The find bar's state while it is open (`Ctrl+F`).
    pub(super) find: Option<FindState>,
    pub(super) find_input: Entity<InlineInput>,
    pub(super) thumbs: Entity<ThumbCache>,
    _thumbs_sub: Subscription,
    pub(super) lightbox: Option<OpenImage>,
    pub(super) lightbox_focus: FocusHandle,
    /// What each finished answer names: links, file cards, web links (see `file_links`).
    pub(super) file_links: HashMap<u64, CellLinks>,
    /// Screenshots of web pages taken on request; capped (see [`WebPreviews`]).
    pub(super) web_previews: Entity<WebPreviews>,
    _previews_sub: Subscription,
    /// The window drives a remote host: its files and its `localhost` are not here.
    pub(super) remote: bool,
    /// The session's folder: relative paths of tool calls resolve against it.
    pub(super) cwd: PathBuf,
    /// The daemon's upload store: files inside it came from a paired device and are only
    /// revealed in the file manager, never opened.
    pub(super) uploads_dir: PathBuf,
}

impl EventEmitter<TranscriptViewEvent> for TranscriptView {}

impl TranscriptView {
    /// Creates an empty bottom-aligned, tail-following [`TranscriptView`].
    pub fn new(cx: &mut Context<Self>) -> Self {
        let list_state = ListState::new(0, ListAlignment::Bottom, px(800.0));
        list_state.set_follow_mode(FollowMode::Tail);

        let weak = cx.weak_entity();
        list_state.set_scroll_handler(move |ev: &ListScrollEvent, _window, cx| {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |this, cx| this.on_list_scroll(ev, cx));
            }
        });

        let w_change = cx.weak_entity();
        let w_submit = w_change.clone();
        let w_cancel = w_change.clone();
        let find_input = cx.new(|cx| {
            InlineInput::localized(pled_harness_i18n::key!("transcript-find-placeholder"), cx)
                .max_chars(200)
                .on_change(move |text, _window, cx| {
                    if let Some(view) = w_change.upgrade() {
                        view.update(cx, |this, cx| this.set_find_query(text, cx));
                    }
                })
                .on_submit(move |_, _window, cx| {
                    if let Some(view) = w_submit.upgrade() {
                        view.update(cx, |this, cx| this.find_step(1, cx));
                    }
                })
                .on_cancel(move |window, cx| {
                    if let Some(view) = w_cancel.upgrade() {
                        view.update(cx, |this, cx| {
                            this.close_find(window, cx);
                            cx.emit(TranscriptViewEvent::FindClosed);
                        });
                    }
                })
        });

        let web_previews = cx.new(|_| WebPreviews::default());
        // A shot starting or landing changes the height of the strips that show it.
        let previews_sub = cx.observe(&web_previews, |this, _, cx| this.remeasure_strips(cx));
        let thumbs = cx.new(|_| ThumbCache::default());
        // A preview landing repaints the visible rows; its box is the placeholder's, so no remeasure.
        let thumbs_sub = cx.observe(&thumbs, |_, _, cx| cx.notify());

        Self {
            list_state,
            entries: Vec::new(),
            markdown_views: HashMap::new(),
            user_views: HashMap::new(),
            notice_views: HashMap::new(),
            view_lru_clock: 0,
            last_visible_range: 0..0,
            pending_file_link_sync: false,
            permission_cards: HashMap::new(),
            question_card: None,
            expanded_tools: HashSet::new(),
            details_after_finish: HashSet::new(),
            expanded_groups: HashSet::new(),
            thinking: ThinkingExpansion::default(),
            thinking_scroll: ScrollHandle::new(),
            reveal: RevealSet::default(),
            reveal_ticking: false,
            rendered: false,
            selection_drag: false,
            autoscroll_ticking: false,
            expanded_notices: HashSet::new(),
            dismissed_notices: HashSet::new(),
            copied_assistant: None,
            behind_tail: false,
            has_unseen_output: false,
            turn_active: false,
            can_load_history: false,
            history_loading: false,
            find: None,
            find_input,
            thumbs,
            _thumbs_sub: thumbs_sub,
            lightbox: None,
            lightbox_focus: cx.focus_handle(),
            file_links: HashMap::new(),
            web_previews,
            _previews_sub: previews_sub,
            remote: false,
            cwd: PathBuf::new(),
            uploads_dir: PathBuf::new(),
        }
    }

    /// Sets the daemon's upload store path so sent file chips inside it are revealed in the
    /// file manager rather than opened.
    pub fn set_uploads_dir(&mut self, uploads_dir: PathBuf) {
        self.uploads_dir = uploads_dir;
    }

    /// The screenshots taken of web pages (the rail's file viewer shows an HTML file's).
    pub fn web_previews(&self) -> &Entity<WebPreviews> {
        &self.web_previews
    }

    /// Re-measures the answers that show a link strip: a preview starting or landing changed
    /// their height.
    fn remeasure_strips(&mut self, cx: &mut Context<Self>) {
        for (ix, entry) in self.entries.iter().enumerate() {
            if let TimelineEntryKind::Assistant { cell_id, .. } = &entry.kind
                && self
                    .file_links
                    .get(cell_id)
                    .is_some_and(CellLinks::has_strip)
            {
                self.list_state.remeasure_items(ix..ix + 1);
            }
        }
        cx.notify();
    }

    /// Returns the cell id of the most recently copied assistant reply, if any.
    pub fn copied_assistant_cell(&self) -> Option<u64> {
        self.copied_assistant.map(|(cell_id, _)| cell_id)
    }

    /// Returns `true` when there are no timeline entries rendered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Rebuilds the projected timeline from `app`, drains render-slot invalidations, updates
    /// cached entities in place, and applies the minimal `ListState` patch.
    pub fn sync_from_app(
        &mut self,
        app: &mut AppModel,
        force_reset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let invalidation = app.core.session.transcript.render.take_invalidation();
        let reset = force_reset || matches!(invalidation, CacheInvalidation::Cleared);
        match invalidation {
            CacheInvalidation::None => {}
            CacheInvalidation::Cleared => self.clear_caches(cx),
            CacheInvalidation::Cells(ids) => {
                for id in ids {
                    self.markdown_views.remove(&id);
                    self.file_links.remove(&id);
                    self.user_views.remove(&id);
                    self.notice_views.remove(&id);
                    self.expanded_tools.remove(&id);
                    self.details_after_finish.remove(&id);
                    self.expanded_groups.remove(&id);
                    self.thinking.remove(id);
                    self.expanded_notices.remove(&id);
                    if self
                        .copied_assistant
                        .is_some_and(|(copied_id, _)| copied_id == id)
                    {
                        self.copied_assistant = None;
                    }
                }
            }
        }
        if force_reset {
            self.clear_caches(cx);
        }

        let wait_label = app
            .core
            .session
            .provider_wait
            .as_ref()
            .map(|wait| wait.label(app.core.session.phase_elapsed_ms));
        let working_label = app
            .core
            .session
            .phase
            .as_ref()
            .map(|(phase, _)| match phase {
                Phase::Thinking => t!("transcript-phase-thinking"),
                Phase::Responding => t!("transcript-phase-responding"),
                Phase::Tool(title) => title.clone(),
                Phase::Waiting(wait) => wait.label(app.core.session.phase_elapsed_ms),
            })
            .or_else(|| wait_label.clone());
        let build_input = TimelineBuildInput {
            transcript: &app.core.session.transcript,
            tool_details: &app.tool_details,
            task_tails: &app.task_tails,
            pending_questions: &app.core.session.questions,
            turn_active: app.core.session.turn_active,
            working_label: working_label.as_deref(),
            wait_label: wait_label.as_deref(),
            turn_started_at: app.core.session.turn_started_at,
            effort: app
                .core
                .session
                .meta
                .as_ref()
                .map(|meta| meta.effort.as_str()),
            rail_tasks: &app.core.session.rail.tasks,
        };
        let mut next_entries = build_timeline(&build_input);
        if !self.dismissed_notices.is_empty() {
            next_entries.retain(|e| {
                !matches!(
                    e.kind,
                    TimelineEntryKind::Notice { cell_id, .. }
                        | TimelineEntryKind::WarnBlock { cell_id, .. }
                        if self.dismissed_notices.contains(&cell_id)
                )
            });
        }

        self.can_load_history = app.core.session.transcript.has_more_history;
        self.history_loading = app.core.session.transcript.loading_history;
        self.turn_active = app.core.session.turn_active;

        self.remote = app.remote().is_some();
        self.cwd = app.core.cwd();
        self.uploads_dir = app.core.paths.uploads_dir();
        for call_id in take_finished(&mut self.details_after_finish, &next_entries) {
            cx.emit(TranscriptViewEvent::ShowToolDetails(call_id));
        }
        for entry in &next_entries {
            if let TimelineEntryKind::Tool { cell_id, row, .. } = &entry.kind
                && self.expanded_tools.contains(cell_id)
                && let Some(task) = &row.background_task
                && task
                    .outcome
                    .is_some_and(|o| o.status != pled_harness_types::TaskStatus::Running)
                && task.tail.is_none()
            {
                cx.emit(TranscriptViewEvent::EnsureTaskTail(TaskId::new(&task.id)));
            }
        }
        let patch = diff_timeline(&self.entries, &next_entries, reset);
        let anchor = (!self.list_state.is_following_tail()
            && matches!(
                patch,
                TimelinePatch::Splice { .. } | TimelinePatch::Batch(_)
            ))
        .then(|| {
            let top = self.list_state.logical_scroll_top();
            capture_anchor(&self.entries, top.item_ix).map(|key| (key, top.offset_in_item))
        })
        .flatten();
        let mut caret_flips = self.sync_entities(&next_entries, reset, window, cx);
        self.entries = next_entries;
        let streaming = streaming_answer(&self.entries, self.turn_active);
        caret_flips.extend(self.sync_file_links(app, streaming, cx));
        // `ui.show_thinking` decides whether a streaming thought opens by
        // itself; the block is always there and can be expanded by hand.
        self.thinking
            .auto_open_enabled(app.core.config.ui.show_thinking);
        let mut thinking_ixs = self.follow_streaming_thought();
        // An answer's caret turned on or off: its row changed height without a new version.
        thinking_ixs.extend(self.entries.iter().enumerate().filter_map(|(ix, entry)| {
            matches!(entry.kind, TimelineEntryKind::Assistant { cell_id, .. } if caret_flips.contains(&cell_id))
                .then_some(ix)
        }));
        self.track_reveals(cx);

        let mut spliced = false;
        match patch {
            TimelinePatch::Noop if thinking_ixs.is_empty() => return,
            TimelinePatch::Noop => {}
            TimelinePatch::Reset(count) => {
                self.list_state.reset_with_uniform_height(count, px(64.0));
                self.list_state.set_follow_mode(FollowMode::Tail);
                self.behind_tail = false;
                self.has_unseen_output = false;
            }
            TimelinePatch::Remeasure(range) => {
                self.list_state.remeasure_items(range);
                if self.behind_tail {
                    self.has_unseen_output = true;
                }
            }
            TimelinePatch::Splice {
                old_range,
                new_count,
            } => {
                self.list_state.splice(old_range, new_count);
                spliced = true;
                if self.behind_tail {
                    self.has_unseen_output = true;
                }
            }
            TimelinePatch::Batch(ops) => {
                for op in ops {
                    match op {
                        TimelineOp::Remeasure(range) => self.list_state.remeasure_items(range),
                        TimelineOp::Splice {
                            old_range,
                            new_count,
                        } => {
                            self.list_state.splice(old_range, new_count);
                            spliced = true;
                        }
                    }
                }
                if self.behind_tail {
                    self.has_unseen_output = true;
                }
            }
        }
        if spliced
            && let Some((saved, offset_in_item)) = anchor
            && let Some(new_ix) = resolve_anchor(&saved, &self.entries)
        {
            let after = self.list_state.logical_scroll_top();
            let is_banner = matches!(saved, ScrollAnchorKey::AfterBanner(_));
            let target_off = if is_banner { px(0.0) } else { offset_in_item };
            if is_banner || after.item_ix != new_ix || after.offset_in_item != target_off {
                self.list_state.scroll_to(ListOffset {
                    item_ix: new_ix,
                    offset_in_item: target_off,
                });
            }
        }
        for ix in thinking_ixs {
            self.list_state.remeasure_items(ix..ix + 1);
        }
        cx.notify();
    }

    /// Scrolls smoothly back to the tail and re-enables tail following.
    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.list_state.set_follow_mode(FollowMode::Tail);
        self.list_state.scroll_to_end();
        self.behind_tail = false;
        self.has_unseen_output = false;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn set_behind_tail_for_test(&mut self, cx: &mut Context<Self>) {
        self.behind_tail = true;
        self.has_unseen_output = true;
        cx.notify();
    }

    fn clear_caches(&mut self, cx: &mut Context<Self>) {
        self.thumbs.update(cx, |thumbs, cx| thumbs.clear(cx));
        self.web_previews
            .update(cx, |previews, cx| previews.clear(cx));
        self.file_links.clear();
        self.drop_lightbox(cx);
        self.markdown_views.clear();
        self.user_views.clear();
        self.notice_views.clear();
        self.view_lru_clock = 0;
        self.last_visible_range = 0..0;
        self.pending_file_link_sync = false;
        self.permission_cards.clear();
        self.question_card = None;
        self.expanded_tools.clear();
        self.details_after_finish.clear();
        self.expanded_groups.clear();
        self.thinking.clear();
        self.expanded_notices.clear();
        self.dismissed_notices.clear();
        self.copied_assistant = None;
        self.selection_drag = false;
        self.has_unseen_output = false;
        self.thinking_scroll
            .set_offset(gpui::point(gpui::px(0.0), gpui::px(0.0)));
        if let Some(find) = &mut self.find {
            find.current = None;
        }
    }

    pub(super) fn next_view_tick(&mut self) -> u64 {
        self.view_lru_clock = self.view_lru_clock.wrapping_add(1);
        self.view_lru_clock
    }

    pub(super) fn evict_lru_views(
        map: &mut HashMap<u64, CachedMarkdown>,
        entries: &[TimelineEntry],
        visible: &std::ops::Range<usize>,
        streaming_id: Option<u64>,
        keep_id: u64,
        kind_id: fn(&TimelineEntryKind) -> Option<u64>,
    ) {
        if map.len() <= MAX_CACHED_MARKDOWN_VIEWS {
            return;
        }
        let protected: HashSet<u64> = if visible.is_empty() {
            HashSet::new()
        } else {
            let start = visible.start.saturating_sub(VISIBLE_EVICT_PAD);
            let end = visible
                .end
                .saturating_add(VISIBLE_EVICT_PAD)
                .min(entries.len());
            entries
                .get(start..end)
                .unwrap_or(&[])
                .iter()
                .filter_map(|e| kind_id(&e.kind))
                .collect()
        };
        while map.len() > MAX_CACHED_MARKDOWN_VIEWS {
            let victim = map
                .iter()
                .filter(|(id, _)| {
                    **id != keep_id && streaming_id != Some(**id) && !protected.contains(id)
                })
                .min_by_key(|(_, cached)| cached.last_used)
                .map(|(id, _)| *id);
            let Some(victim) = victim else {
                break;
            };
            map.remove(&victim);
        }
    }

    pub(crate) fn flush_pending_file_links(&mut self, app: &mut AppModel, cx: &mut Context<Self>) {
        self.pending_file_link_sync = false;
        let streaming = streaming_answer(&self.entries, self.turn_active);
        let resized = self.sync_file_links(app, streaming, cx);
        if !resized.is_empty() {
            for (ix, entry) in self.entries.iter().enumerate() {
                if matches!(entry.kind, TimelineEntryKind::Assistant { cell_id, .. } if resized.contains(&cell_id))
                {
                    self.list_state.remeasure_items(ix..ix + 1);
                }
            }
            cx.notify();
        }
    }

    /// Syncs the cached entities with `next`; returns the assistant cells whose
    /// streaming caret just turned on or off.
    fn sync_entities(
        &mut self,
        next: &[TimelineEntry],
        reset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<u64> {
        let theme = cx.theme().clone();
        let streaming_answer = streaming_answer(next, self.turn_active);
        let eager_all_tail = reset || self.markdown_views.is_empty();
        let mut eager_md_ids = HashSet::new();
        let mut eager_user_ids = HashSet::new();
        let mut eager_notice_ids = HashSet::new();
        if let Some(sid) = streaming_answer {
            eager_md_ids.insert(sid);
        }
        if eager_all_tail {
            for entry in next.iter().rev() {
                match &entry.kind {
                    TimelineEntryKind::Assistant { cell_id, .. }
                        if eager_md_ids.len() < EAGER_TAIL_MARKDOWN_VIEWS =>
                    {
                        eager_md_ids.insert(*cell_id);
                    }
                    TimelineEntryKind::User { cell_id, text, .. }
                        if !text.is_empty() && eager_user_ids.len() < EAGER_TAIL_MARKDOWN_VIEWS =>
                    {
                        eager_user_ids.insert(*cell_id);
                    }
                    TimelineEntryKind::Notice { cell_id, .. }
                        if eager_notice_ids.len() < EAGER_TAIL_MARKDOWN_VIEWS =>
                    {
                        eager_notice_ids.insert(*cell_id);
                    }
                    _ => {}
                }
            }
        }
        let tick = self.next_view_tick();
        let mut caret_flips = Vec::new();
        let mut live_md_ids = HashSet::new();
        let mut live_user_ids = HashSet::new();
        let mut live_notice_ids = HashSet::new();
        let mut live_perm_ids = HashSet::new();
        let mut pending_questions: Option<&[pled_harness_types::Question]> = None;

        for entry in next {
            match &entry.kind {
                TimelineEntryKind::User { cell_id, text, .. } if !text.is_empty() => {
                    live_user_ids.insert(*cell_id);
                    sync_plain_view(
                        &mut self.user_views,
                        ("transcript-user-md", *cell_id),
                        *cell_id,
                        entry.version,
                        text,
                        PlainStyle {
                            color: theme.fg_strong,
                            text_size: theme.font_sizes.fs_14,
                            line_height: px(22.0),
                        },
                        eager_user_ids.contains(cell_id),
                        tick,
                        cx,
                    );
                }
                TimelineEntryKind::Notice {
                    cell_id,
                    level,
                    text,
                } => {
                    live_notice_ids.insert(*cell_id);
                    if self.notice_views.contains_key(cell_id) || eager_notice_ids.contains(cell_id)
                    {
                        let formatted = format_error_text(text);
                        let fg = match level {
                            ToastLevel::Info => theme.fg_dim,
                            ToastLevel::Success => theme.green,
                            ToastLevel::Warn => theme.yellow,
                            ToastLevel::Error => theme.red,
                        };
                        let display_text = match &formatted.hint {
                            Some(hint) => format!("{}\n{hint}", formatted.summary),
                            None => formatted.summary,
                        };
                        sync_plain_view(
                            &mut self.notice_views,
                            ("transcript-notice-md", *cell_id),
                            *cell_id,
                            entry.version,
                            &display_text,
                            PlainStyle {
                                color: fg,
                                text_size: theme.font_sizes.fs_12,
                                line_height: px(18.0),
                            },
                            true,
                            tick,
                            cx,
                        );
                    }
                }
                TimelineEntryKind::Assistant { cell_id, text, .. } => {
                    live_md_ids.insert(*cell_id);
                    if sync_assistant_view(
                        &mut self.markdown_views,
                        *cell_id,
                        entry.version,
                        text,
                        streaming_answer == Some(*cell_id),
                        eager_md_ids.contains(cell_id),
                        tick,
                        cx,
                    ) {
                        caret_flips.push(*cell_id);
                    }
                }
                TimelineEntryKind::Permission {
                    request, explain, ..
                } => {
                    live_perm_ids.insert(request.id.clone());
                    if let Some(card) = self.permission_cards.get(&request.id) {
                        let req_clone = (**request).clone();
                        let exp_clone = explain.clone();
                        card.update(cx, |card, cx| {
                            if card.request() != &req_clone {
                                card.set_request(req_clone, window, cx);
                            }
                            match exp_clone {
                                None => card.clear_explanation(cx),
                                Some(PermExplain::Requested) => card.set_explain_requested(cx),
                                Some(PermExplain::Done { text, level }) => {
                                    card.set_explanation(text, level, cx);
                                }
                            }
                        });
                    } else {
                        let weak_dec = cx.weak_entity();
                        let weak_exp = cx.weak_entity();
                        let req_clone = (**request).clone();
                        let exp_clone = explain.clone();
                        let card = cx.new(|cx| {
                            let mut card = PermissionCard::new(req_clone, window, cx)
                                .on_decision(move |id, decision, reason, _, cx| {
                                    if let Some(view) = weak_dec.upgrade() {
                                        view.update(cx, |_, cx| {
                                            cx.emit(TranscriptViewEvent::PermissionDecision {
                                                id: id.clone(),
                                                decision,
                                                reason,
                                            });
                                        });
                                    }
                                })
                                .on_explain(move |id, _, cx| {
                                    if let Some(view) = weak_exp.upgrade() {
                                        view.update(cx, |_, cx| {
                                            cx.emit(TranscriptViewEvent::ExplainPermission(
                                                id.clone(),
                                            ));
                                        });
                                    }
                                });
                            match exp_clone {
                                None => {}
                                Some(PermExplain::Requested) => card.set_explain_requested(cx),
                                Some(PermExplain::Done { text, level }) => {
                                    card.set_explanation(text, level, cx);
                                }
                            }
                            card
                        });
                        self.permission_cards.insert(request.id.clone(), card);
                    }
                }
                TimelineEntryKind::PendingQuestions { questions } => {
                    pending_questions = Some(questions.as_slice());
                }
                TimelineEntryKind::HistoryBanner { .. }
                | TimelineEntryKind::User { .. }
                | TimelineEntryKind::Thinking { .. }
                | TimelineEntryKind::Tool { .. }
                | TimelineEntryKind::ToolGroup { .. }
                | TimelineEntryKind::AnsweredQuestion { .. }
                | TimelineEntryKind::WarnBlock { .. }
                | TimelineEntryKind::BackgroundResult { .. }
                | TimelineEntryKind::AgentMessage { .. }
                | TimelineEntryKind::TurnEnd { .. }
                | TimelineEntryKind::Working { .. } => {}
            }
        }

        self.markdown_views.retain(|id, _| live_md_ids.contains(id));
        self.user_views.retain(|id, _| live_user_ids.contains(id));
        self.notice_views
            .retain(|id, _| live_notice_ids.contains(id));
        self.permission_cards
            .retain(|id, _| live_perm_ids.contains(id));

        match pending_questions {
            None => self.question_card = None,
            Some(qs) => {
                let ids: Vec<QuestionId> = qs.iter().map(|q| q.id.clone()).collect();
                let reuse = self
                    .question_card
                    .as_ref()
                    .is_some_and(|(existing_ids, _)| *existing_ids == ids);
                if !reuse {
                    if let Some((_, existing)) = &self.question_card {
                        existing.update(cx, |card, cx| {
                            card.set_questions(qs.to_vec(), window, cx);
                        });
                        self.question_card = Some((ids, existing.clone()));
                    } else {
                        let weak_ans = cx.weak_entity();
                        let qs_vec = qs.to_vec();
                        let card = cx.new(|cx| {
                            QuestionCard::new(qs_vec, window, cx).on_answer(
                                move |id, answer, _, cx| {
                                    if let Some(view) = weak_ans.upgrade() {
                                        view.update(cx, |_, cx| {
                                            cx.emit(TranscriptViewEvent::AnswerQuestion {
                                                id: id.clone(),
                                                answer: answer.clone(),
                                            });
                                        });
                                    }
                                },
                            )
                        });
                        self.question_card = Some((ids, card));
                    }
                }
            }
        }
        caret_flips
    }

    fn on_list_scroll(&mut self, ev: &ListScrollEvent, cx: &mut Context<Self>) {
        self.last_visible_range = ev.visible_range.clone();
        let mut changed = false;
        let next_behind = !ev.is_following_tail && ev.is_scrolled;
        if self.behind_tail != next_behind {
            self.behind_tail = next_behind;
            if !next_behind {
                self.has_unseen_output = false;
            }
            changed = true;
        }
        if ev.visible_range.start == 0
            && ev.is_scrolled
            && self.can_load_history
            && !self.history_loading
        {
            self.history_loading = true;
            cx.emit(TranscriptViewEvent::LoadOlderHistory);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }
}

impl Render for TranscriptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rendered = true;
        self.ensure_drag_autoscroll(window, cx);
        let find_bar = self.render_find_bar(cx);
        let show_new_output = self.behind_tail && (self.has_unseen_output || self.turn_active);
        let weak_jump = cx.weak_entity();
        let entity = cx.entity().clone();
        let lightbox = self.render_image_lightbox(window, cx);
        let theme = cx.theme();

        div()
            .id("transcript-timeline-root")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        list(self.list_state.clone(), move |ix, _window, cx| {
                            entity.update(cx, |this, cx| this.render_entry(ix, cx))
                        })
                        .size_full()
                        .py(theme.spacing.s12),
                    )
                    .child(Scrollbar::vertical(
                        "transcript-v-scrollbar",
                        self.list_state.clone(),
                    )),
            )
            .children(find_bar)
            .children(lightbox)
            .when(show_new_output, |this| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .w_full()
                        .py(theme.spacing.s6)
                        .border_t(theme.borders.thin)
                        .border_color(theme.line)
                        .bg(theme.bg)
                        .flex()
                        .justify_center()
                        .child(
                            Button::new("transcript-new-output-pill", t!("transcript-new-output"))
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Sm)
                                .leading_icon(arrow_down_icon(theme.on_accent, px(12.0)))
                                .on_click(move |_, _, cx| {
                                    if let Some(view) = weak_jump.upgrade() {
                                        view.update(cx, |this, cx| this.scroll_to_bottom(cx));
                                    }
                                }),
                        ),
                )
            })
    }
}

/// Removes from `pending` the tool rows of `entries` whose call is no longer running and
/// returns their call ids, so each one's details are fetched once, now that its record exists.
fn take_finished(pending: &mut HashSet<u64>, entries: &[TimelineEntry]) -> Vec<CallId> {
    if pending.is_empty() {
        return Vec::new();
    }
    entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            TimelineEntryKind::Tool {
                cell_id,
                call_id: Some(call_id),
                row,
            } if row.status != ToolRowStatus::Running && pending.remove(cell_id) => {
                Some(call_id.clone())
            }
            TimelineEntryKind::HistoryBanner { .. }
            | TimelineEntryKind::User { .. }
            | TimelineEntryKind::Assistant { .. }
            | TimelineEntryKind::Thinking { .. }
            | TimelineEntryKind::Tool { .. }
            | TimelineEntryKind::ToolGroup { .. }
            | TimelineEntryKind::Permission { .. }
            | TimelineEntryKind::PendingQuestions { .. }
            | TimelineEntryKind::AnsweredQuestion { .. }
            | TimelineEntryKind::Notice { .. }
            | TimelineEntryKind::WarnBlock { .. }
            | TimelineEntryKind::BackgroundResult { .. }
            | TimelineEntryKind::AgentMessage { .. }
            | TimelineEntryKind::TurnEnd { .. }
            | TimelineEntryKind::Working { .. } => None,
        })
        .collect()
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod view_tests;
