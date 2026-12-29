//! Pure grouping, fuzzy search, and delete/rename state logic for [`super::SessionSwitcher`].

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use gpui::{Keystroke, SharedString};
use pled_harness_i18n::t;
use pled_harness_types::{SessionId, SessionMeta, SessionSearchHit, UsageTotals};

use super::super::common::{fuzzy_match_ranges, short_path};

/// Live execution status of a session shown in [`super::SessionSwitcher`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SessionStatus {
    Running,
    WaitingForInput,
    Failed,
    #[default]
    Idle,
}

impl SessionStatus {
    /// Whether this session is actively working or waiting for user input.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::WaitingForInput)
    }

    /// Human-readable status text shown in the preview metadata table.
    pub fn label(self) -> String {
        match self {
            Self::Running => t!("overlay-sessions-status-running"),
            Self::WaitingForInput => t!("overlay-sessions-status-waiting"),
            Self::Failed => t!("overlay-sessions-status-failed"),
            Self::Idle => t!("overlay-sessions-status-idle"),
        }
    }

    /// Compact inline prefix shown in the session row subtitle.
    pub fn row_prefix(self) -> Option<String> {
        let short = match self {
            Self::Running => t!("overlay-sessions-status-running-short"),
            Self::WaitingForInput => t!("overlay-sessions-status-waiting-short"),
            Self::Failed => t!("overlay-sessions-status-failed-short"),
            Self::Idle => return None,
        };
        Some(format!("{short} · "))
    }
}

/// Caller-supplied session entry rendered by [`super::SessionSwitcher`].
#[derive(Clone, Debug, PartialEq)]
pub struct SessionEntry {
    pub meta: SessionMeta,
    pub status: SessionStatus,
    pub is_current: bool,
    pub turns: Option<u32>,
    pub cost_usd: Option<f64>,
    pub estimated_api_cost_usd: Option<f64>,
    pub unpriced_requests: u32,
    pub last_messages: Vec<SharedString>,
    pub project_label: Option<String>,
    pub spoilered: bool,
}

impl SessionEntry {
    /// Creates an idle session entry wrapping `meta`.
    pub fn new(meta: SessionMeta) -> Self {
        Self {
            meta,
            status: SessionStatus::Idle,
            is_current: false,
            turns: None,
            cost_usd: None,
            estimated_api_cost_usd: None,
            unpriced_requests: 0,
            last_messages: Vec::new(),
            project_label: None,
            spoilered: false,
        }
    }

    /// Sets the live status badge.
    pub fn status(mut self, status: SessionStatus) -> Self {
        self.status = status;
        self
    }

    /// Marks this session as the currently attached one.
    pub fn current(mut self, is_current: bool) -> Self {
        self.is_current = is_current;
        self
    }

    /// Carries the priced subtotal and its coverage together until the row is drawn.
    pub fn usage(mut self, usage: &UsageTotals) -> Self {
        self.turns = Some(usage.turns);
        self.cost_usd = usage.cost_usd;
        self.estimated_api_cost_usd = usage.estimated_api_cost_usd;
        self.unpriced_requests = usage.unpriced_requests;
        self
    }

    pub(super) fn cost_label(&self) -> Option<String> {
        pled_harness_app::state::stats::session_cost_display(
            self.cost_usd,
            self.estimated_api_cost_usd,
            self.unpriced_requests,
            2,
        )
    }

    /// Supplies trailing message excerpts displayed in the preview pane.
    pub fn last_messages<S: Into<SharedString>>(
        mut self,
        messages: impl IntoIterator<Item = S>,
    ) -> Self {
        self.last_messages = messages.into_iter().map(Into::into).collect();
        self
    }

    /// Overrides the short project heading label derived from `meta.cwd`.
    pub fn project_label(mut self, label: impl Into<String>) -> Self {
        self.project_label = Some(label.into());
        self
    }

    /// Marks this session's title as masked under a spoiler cloud.
    pub fn spoilered(mut self, spoilered: bool) -> Self {
        self.spoilered = spoilered;
        self
    }

    /// Adapts a daemon `SessionSearchHit` into a [`SessionEntry`], stripping snippet markers.
    pub fn from_search_hit(
        hit: &SessionSearchHit,
        status: SessionStatus,
        is_current: bool,
    ) -> Self {
        let excerpt = pled_harness_app::state::session_list::plain_snippet(&hit.snippet);
        let mut entry = Self::new(hit.meta.clone())
            .status(status)
            .current(is_current);
        if !excerpt.trim().is_empty() {
            entry.last_messages.push(SharedString::from(excerpt));
        }
        entry
    }

    /// Human-readable project display name derived from `project_label` or `meta.cwd`.
    pub fn display_project(&self) -> String {
        if let Some(label) = &self.project_label
            && !label.trim().is_empty()
        {
            return label.clone();
        }
        self.meta
            .cwd
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| short_path(&self.meta.cwd))
    }
}

/// Sessions belonging to one project (`SessionMeta::cwd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSessionGroup {
    pub project_name: String,
    pub project_path: String,
    pub cwd: PathBuf,
    pub session_indices: Vec<usize>,
}

/// Flattened display item inside the session switcher list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRowItem {
    GroupHeader {
        project_name: String,
        project_path: String,
    },
    Session {
        entry_index: usize,
        title_highlights: Vec<Range<usize>>,
    },
}

/// Groups `entries` by `meta.cwd`, putting the active project first and ordering projects and
/// sessions by `updated_at_ms` descending.
pub fn group_sessions_by_project(entries: &[SessionEntry]) -> Vec<ProjectSessionGroup> {
    struct Bucket {
        project_name: String,
        project_path: String,
        cwd: PathBuf,
        has_current: bool,
        max_updated: u64,
        first_seen: usize,
        indices: Vec<usize>,
    }

    let mut by_cwd: HashMap<PathBuf, usize> = HashMap::new();
    let mut buckets: Vec<Bucket> = Vec::new();

    for (idx, entry) in entries.iter().enumerate() {
        let cwd = entry.meta.cwd.clone();
        if let Some(&bucket_ix) = by_cwd.get(&cwd) {
            let bucket = &mut buckets[bucket_ix];
            bucket.has_current |= entry.is_current;
            bucket.max_updated = bucket.max_updated.max(entry.meta.updated_at_ms);
            bucket.indices.push(idx);
        } else {
            let bucket_ix = buckets.len();
            by_cwd.insert(cwd.clone(), bucket_ix);
            buckets.push(Bucket {
                project_name: entry.display_project(),
                project_path: short_path(&cwd),
                cwd,
                has_current: entry.is_current,
                max_updated: entry.meta.updated_at_ms,
                first_seen: idx,
                indices: vec![idx],
            });
        }
    }

    buckets.sort_by(|a, b| {
        b.has_current
            .cmp(&a.has_current)
            .then_with(|| b.max_updated.cmp(&a.max_updated))
            .then_with(|| a.first_seen.cmp(&b.first_seen))
    });

    for bucket in &mut buckets {
        bucket.indices.sort_by(|&a, &b| {
            entries[b]
                .meta
                .updated_at_ms
                .cmp(&entries[a].meta.updated_at_ms)
                .then_with(|| a.cmp(&b))
        });
    }

    buckets
        .into_iter()
        .map(|bucket| ProjectSessionGroup {
            project_name: bucket.project_name,
            project_path: bucket.project_path,
            cwd: bucket.cwd,
            session_indices: bucket.indices,
        })
        .collect()
}

/// Builds display rows and selectable row indices (indices into the returned `Vec<SessionRowItem>`).
pub fn build_session_rows(
    entries: &[SessionEntry],
    query: &str,
) -> (Vec<SessionRowItem>, Vec<usize>) {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        let groups = group_sessions_by_project(entries);
        let mut rows = Vec::new();
        let mut selectable = Vec::new();
        for group in groups {
            rows.push(SessionRowItem::GroupHeader {
                project_name: group.project_name,
                project_path: group.project_path,
            });
            for entry_index in group.session_indices {
                selectable.push(rows.len());
                rows.push(SessionRowItem::Session {
                    entry_index,
                    title_highlights: Vec::new(),
                });
            }
        }
        return (rows, selectable);
    }

    let mut scored: Vec<(i32, usize, Vec<Range<usize>>)> = entries
        .iter()
        .enumerate()
        .filter_map(|(ix, entry)| {
            let (score, highlights) = score_session_entry(entry, trimmed)?;
            Some((score, ix, highlights))
        })
        .collect();

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| {
                entries[b.1]
                    .meta
                    .updated_at_ms
                    .cmp(&entries[a.1].meta.updated_at_ms)
            })
            .then_with(|| a.1.cmp(&b.1))
    });

    let rows: Vec<SessionRowItem> = scored
        .into_iter()
        .map(
            |(_, entry_index, title_highlights)| SessionRowItem::Session {
                entry_index,
                title_highlights,
            },
        )
        .collect();
    let selectable = (0..rows.len()).collect();
    (rows, selectable)
}

fn score_session_entry(entry: &SessionEntry, query: &str) -> Option<(i32, Vec<Range<usize>>)> {
    let title = entry.meta.title();
    if let Some((score, ranges)) = fuzzy_match_ranges(query, &title) {
        return Some((score.saturating_mul(100).saturating_add(10_000), ranges));
    }
    let project = entry.display_project();
    if let Some((score, _)) = fuzzy_match_ranges(query, &project) {
        return Some((score.saturating_mul(10).saturating_add(500), Vec::new()));
    }
    let path_str = short_path(&entry.meta.cwd);
    if let Some((score, _)) = fuzzy_match_ranges(query, &path_str) {
        return Some((score.saturating_mul(10).saturating_add(400), Vec::new()));
    }
    if let Some(branch) = &entry.meta.git_branch
        && let Some((score, _)) = fuzzy_match_ranges(query, branch)
    {
        return Some((score.saturating_mul(10).saturating_add(300), Vec::new()));
    }
    let model = entry.meta.model.display_name();
    if let Some((score, _)) = fuzzy_match_ranges(query, &model) {
        return Some((score.saturating_mul(10).saturating_add(100), Vec::new()));
    }
    for msg in &entry.last_messages {
        if let Some((score, _)) = fuzzy_match_ranges(query, msg.as_ref()) {
            return Some((score, Vec::new()));
        }
    }
    if let Some(prompt) = &entry.meta.first_prompt
        && let Some((score, _)) = fuzzy_match_ranges(query, prompt)
    {
        return Some((score, Vec::new()));
    }
    None
}

/// Outcome of requesting deletion of a session in [`super::SessionSwitcher`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteAction {
    RejectedCurrent,
    Armed,
    Confirmed(SessionId),
}

/// Evaluates two-step (or immediate) delete confirmation for `target`.
pub fn apply_delete_request(
    confirm_delete: &mut Option<SessionId>,
    target: &SessionId,
    is_current: bool,
    require_confirmation: bool,
) -> DeleteAction {
    if is_current {
        *confirm_delete = None;
        return DeleteAction::RejectedCurrent;
    }
    if !require_confirmation || confirm_delete.as_ref() == Some(target) {
        *confirm_delete = None;
        DeleteAction::Confirmed(target.clone())
    } else {
        *confirm_delete = Some(target.clone());
        DeleteAction::Armed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SessionKeyAction {
    MoveSelection(isize),
    NewSession,
    RenameSelected,
    DeleteSelected,
    SwitchSelected,
    Close,
    None,
}

pub(super) fn map_session_key(keystroke: &Keystroke) -> SessionKeyAction {
    let mods = &keystroke.modifiers;
    let key = keystroke.key.as_str();

    if mods.control && !mods.alt && !mods.shift {
        match key {
            "n" => return SessionKeyAction::NewSession,
            "r" => return SessionKeyAction::RenameSelected,
            "d" | "delete" => return SessionKeyAction::DeleteSelected,
            _ => {}
        }
    }

    match key {
        "up" => SessionKeyAction::MoveSelection(-1),
        "down" => SessionKeyAction::MoveSelection(1),
        "pageup" => SessionKeyAction::MoveSelection(-6),
        "pagedown" => SessionKeyAction::MoveSelection(6),
        "f2" if !mods.modified() => SessionKeyAction::RenameSelected,
        "delete" if !mods.modified() => SessionKeyAction::DeleteSelected,
        "enter" => SessionKeyAction::SwitchSelected,
        "escape" => SessionKeyAction::Close,
        _ => SessionKeyAction::None,
    }
}
