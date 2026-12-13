//! The `Sessions` level (§5.6 — variant A+B): the resumable session list
//! grouped by recency — `today` / `this week` / `earlier` on the session's
//! `updated_at` — with a detail card per row. `enter` resumes through
//! `Attach::Resume`.
//!
//! `tab` switches between this project's sessions and all of them (the
//! daemon narrows by cwd); an `older sessions` row loads the next page. A
//! query of [`SESSION_SEARCH_MIN_CHARS`] or more also searches message text: the
//! sessions found there and not by title list under `in messages`. `ctrl+r`
//! renames in place, `ctrl+x` twice deletes. The requests behind the tab and
//! the search go out from [`wants`] (`session_ops`), not from timers.
//!
//! Spec gap: `SessionMeta` carries no turn count, context size, cost or
//! last-reply text — the card shows what the protocol sends today (§5.6
//! lists more than the wire has), and the first prompt fills the preview
//! slot, capped at three lines cut on char boundaries.

use std::path::PathBuf;

use chrono::{DateTime, Local, TimeZone};
use crossterm::event::{KeyCode, KeyModifiers};
use pled_harness_i18n::t;
use pled_harness_types::time::{format_duration_ms, now_ms};
use pled_harness_types::{Mode, Request, SESSION_SEARCH_MIN_CHARS, SessionMeta, SessionSearchHit};

use crate::binding::format_binding;
use crate::keys::Action;
use crate::state::AppState;
use crate::state::session_list::plain_snippet;
use crate::ui::overlays::{age_ago, short_path};

use super::model::{Detail, DetailLine, Mark, MenuRow, RowId, ValueKind};
use super::view::{
    EmptyState, FilterMode, KeyBinding, MenuAction, MenuId, MenuMode, MenuUiState, MenuView,
    StatusKind, StatusLine, Tab, Tabs,
};

pub(crate) use super::session_ops::{on_action, on_edit, on_row, resume, wants};

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod sessions_tests;

const DAY_MS: u64 = 86_400_000;
/// `this week` reaches this far back from the start of today — both bounds
/// are day-anchored, so a session never hops groups in the middle of a day.
const WEEK_MS: u64 = 7 * DAY_MS;
/// Lines of the prompt preview a detail card may show (§5.6: the reply is
/// capped at three lines).
const PREVIEW_MAX_LINES: usize = 3;
/// Characters a single preview line may hold — long first lines are cut on
/// a char boundary, not a byte one (§5.6).
const PREVIEW_LINE_CHARS: usize = 160;
/// One page of the list — the open hook's size and each `older sessions`.
pub(super) const LIST_LIMIT: u32 = 50;

/// `ui.tab` values, in strip order.
pub(crate) const TAB_PROJECT: usize = 0;
pub(crate) const TAB_ALL: usize = 1;

/// Row ids: a session row is the bare session id; a message-search row and
/// the paging row carry these prefixes so ids stay unique per view.
pub(super) const FTS_ROW: &str = "fts:";
pub(super) const MORE_ROW: &str = "more:";

/// `ctrl+r` / `ctrl+x` — the local filter owns the printable keys, and
/// `ctrl+d` quits the app before a menu sees it.
pub(crate) const RENAME_KEY: KeyBinding = KeyBinding {
    code: KeyCode::Char('r'),
    mods: KeyModifiers::CONTROL,
};
pub(crate) const DELETE_KEY: KeyBinding = KeyBinding {
    code: KeyCode::Char('x'),
    mods: KeyModifiers::CONTROL,
};

/// The recency bucket of one session, given the local-midnight boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    /// `updated` since the start of today.
    Today,
    /// The seven days before today.
    Week,
    /// Anything older.
    Earlier,
}

impl Group {
    fn label(self) -> String {
        match self {
            Self::Today => t!("tui-menu-sessions-group-today"),
            Self::Week => t!("tui-menu-sessions-group-week"),
            Self::Earlier => t!("tui-menu-sessions-group-earlier"),
        }
    }
}

fn group_of(updated_ms: u64, day_start_ms: u64) -> Group {
    if updated_ms >= day_start_ms {
        Group::Today
    } else if updated_ms >= day_start_ms.saturating_sub(WEEK_MS) {
        Group::Week
    } else {
        Group::Earlier
    }
}

/// Local midnight that starts the day containing `now_ms`, as epoch ms —
/// the user's wall clock, same convention as the `stats` lines. UTC
/// midnight is the fallback when the conversion cannot resolve.
fn day_start(now_ms: u64) -> u64 {
    DateTime::from_timestamp_millis(now_ms as i64)
        .and_then(|dt| {
            let date = dt.with_timezone(&Local).date_naive();
            Local
                .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
                .earliest()
        })
        .and_then(|dt| u64::try_from(dt.timestamp_millis()).ok())
        .unwrap_or(now_ms - now_ms % DAY_MS)
}

/// The cwd the active tab lists, `None` for all projects.
pub(super) fn scope(state: &AppState, ui: &MenuUiState) -> Option<PathBuf> {
    (ui.tab != TAB_ALL).then(|| state.cwd())
}

/// The session a row stands for — a message-search row's id minus its prefix.
pub(super) fn session_of(row: &RowId) -> &str {
    row.as_str().strip_prefix(FTS_ROW).unwrap_or(row.as_str())
}

/// A session the level shows, from its list, the shared list or the
/// message search.
pub(super) fn find<'a>(state: &'a AppState, id: &str) -> Option<&'a SessionMeta> {
    state
        .session_list
        .rows
        .iter()
        .chain(&state.sessions)
        .chain(state.session_list.search.hits.iter().map(|h| &h.meta))
        .find(|s| s.id.as_str() == id)
}

/// The rows of `scope`: the level's own list once it holds that scope, else
/// what the shared all-projects list (attach refresh, disk cache) has of it
/// while the scoped page is on its way.
fn rows_of<'a>(state: &'a AppState, scope: Option<&std::path::Path>) -> Vec<&'a SessionMeta> {
    if state.session_list.holds(scope) {
        return state.session_list.rows.iter().collect();
    }
    state
        .sessions
        .iter()
        .filter(|s| scope.is_none_or(|cwd| s.cwd == cwd))
        .collect()
}

/// The view — rebuilt per frame from the level's list ([`rows_of`]; §8.2
/// seeds the shared one from the disk cache before the first frame; `lists`
/// owns the badge) and the held message-search hits.
pub fn view(state: &AppState, ui: &MenuUiState) -> MenuView {
    let mut view = MenuView::new(MenuId::Sessions);
    view.filter = Some(FilterMode::Local);
    let scope = scope(state, ui);
    let project = state.cwd();
    // What each tab would list right now — the loaded rows, not the store's
    // totals.
    view.tabs = Some(Tabs {
        items: vec![
            Tab {
                label: t!("tui-menu-sessions-tab-project"),
                count: rows_of(state, Some(&project)).len(),
            },
            Tab {
                label: t!("tui-menu-sessions-tab-all"),
                count: rows_of(state, None).len(),
            },
        ],
    });

    let now = now_ms();
    let today_start = day_start(now);
    // The daemon answers `updated_at DESC`; the sort keeps that true for a
    // list that arrived scrambled (a stale or hand-written cache file). A
    // list held for another scope shows the rows of this one it has.
    let mut sorted = rows_of(state, scope.as_deref());
    sorted.sort_by_key(|meta| std::cmp::Reverse(meta.updated_at_ms));

    let query = ui.query.to_lowercase();
    let mut grouped: [Vec<MenuRow>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let mut by_title: Vec<&str> = Vec::new();
    for s in sorted {
        let bucket = match group_of(s.updated_at_ms, today_start) {
            Group::Today => &mut grouped[0],
            Group::Week => &mut grouped[1],
            Group::Earlier => &mut grouped[2],
        };
        let row = session_row(state, s, now);
        if !query.is_empty() && row.matches(&query) {
            by_title.push(s.id.as_str());
        }
        bucket.push(row);
    }
    let mut rows = Vec::new();
    for (group, bucket) in [Group::Today, Group::Week, Group::Earlier]
        .into_iter()
        .zip(grouped)
    {
        if bucket.is_empty() {
            continue;
        }
        rows.push(MenuRow::section(group.label()));
        rows.extend(bucket);
    }
    if ui.query.is_empty()
        && state.session_list.holds(scope.as_deref())
        && state.session_list.next.is_some()
    {
        rows.push(more_row());
    }
    let searching = ui.query.trim().chars().count() >= SESSION_SEARCH_MIN_CHARS;
    if searching {
        let found: Vec<MenuRow> = state
            .session_list
            .search
            .hits
            .iter()
            .filter(|h| scope.as_ref().is_none_or(|cwd| &h.meta.cwd == cwd))
            .filter(|h| !by_title.contains(&h.meta.id.as_str()))
            .map(|h| message_row(state, h, &ui.query, now))
            .collect();
        if !found.is_empty() {
            rows.push(MenuRow::section(t!("tui-menu-sessions-in-messages")));
            rows.extend(found);
        }
    }
    if matches!(ui.mode, MenuMode::Edit { .. })
        && let Some(edited) =
            super::model::resolve_cursor(&rows, &ui.cursor).and_then(|i| rows[i].id().cloned())
    {
        rows = rows
            .into_iter()
            .map(|row| editing_row(state, row, &edited))
            .collect();
    }
    view.rows = rows;

    let selected = super::model::resolve_cursor(&view.rows, &ui.cursor)
        .and_then(|i| view.rows[i].id())
        .map(session_of)
        .and_then(|id| find(state, id));
    let current = |s: &SessionMeta| {
        state
            .meta
            .as_ref()
            .is_some_and(|m| m.id.as_str() == s.id.as_str())
    };
    view.status = ui
        .status
        .clone()
        .or_else(|| confirm_status(state, selected))
        .or_else(|| {
            let search = &state.session_list.search;
            search
                .failed
                .as_ref()
                .filter(|_| searching && search.query() == ui.query.trim())
                .map(|why| StatusLine {
                    kind: StatusKind::Warn,
                    text: t!("tui-menu-sessions-search-error", reason = why),
                })
        })
        .or_else(
            || match state.lists.badge(crate::cache::ListKind::Sessions) {
                Some(crate::cache::Badge::Loading) => Some(StatusLine::loading()),
                Some(crate::cache::Badge::OfflineCopy) => Some(StatusLine::offline_copy()),
                None => None,
            },
        );

    view.empty = if view.rows.is_empty() && state.lists.sessions.in_flight {
        EmptyState::new(
            t!("tui-menu-empty-loading"),
            t!("tui-menu-sessions-loading-hint"),
        )
    } else if !ui.query.is_empty() {
        EmptyState::new(
            t!("tui-menu-sessions-empty-filtered"),
            t!("tui-menu-sessions-empty-filtered-hint"),
        )
    } else if ui.tab == TAB_PROJECT {
        EmptyState::new(
            t!("tui-menu-sessions-empty-project"),
            t!("tui-menu-sessions-empty-project-hint"),
        )
    } else {
        EmptyState::new(
            t!("tui-menu-sessions-empty"),
            t!("tui-menu-sessions-empty-hint"),
        )
    };
    view.with_actions(vec![
        MenuAction::new(RENAME_KEY, t!("tui-menu-sessions-action-rename"))
            .enabled(selected.is_some()),
        // The daemon refuses an attached session anyway; this one is ours.
        MenuAction::new(DELETE_KEY, t!("tui-menu-sessions-action-delete"))
            .enabled(selected.is_some_and(|s| !current(s))),
    ])
}

/// The armed delete's warning, while the cursor still rests on that session.
fn confirm_status(state: &AppState, selected: Option<&SessionMeta>) -> Option<StatusLine> {
    let s = selected?;
    (state.session_list.confirm_delete.as_ref() == Some(&s.id)).then(|| StatusLine {
        kind: StatusKind::Warn,
        text: t!(
            "tui-menu-sessions-confirm-delete",
            key = format_binding(&DELETE_KEY),
            title = s.title()
        ),
    })
}

/// The paging row under the list.
fn more_row() -> MenuRow {
    let label = t!("tui-menu-sessions-more");
    MenuRow::Item {
        id: RowId::new(MORE_ROW),
        mark: Mark::None,
        label: label.clone(),
        right: None,
        detail: Detail {
            title: label,
            lines: vec![DetailLine::Text(t!(
                "tui-menu-sessions-more-hint",
                count = LIST_LIMIT
            ))],
            actions: Vec::new(),
            search: Vec::new(),
        },
    }
}

/// A session found in its messages: its card plus the matching excerpt. The
/// local filter keeps it by the excerpt, or by the query itself while the
/// hits answer exactly that query.
fn message_row(state: &AppState, hit: &SessionSearchHit, query: &str, now: u64) -> MenuRow {
    let excerpt = plain_snippet(&hit.snippet);
    let mut detail = session_detail(&hit.meta);
    detail
        .lines
        .insert(0, field(&t!("tui-menu-field-match"), excerpt.clone()));
    detail.search.push(excerpt);
    if state.session_list.search.query() == query.trim() {
        detail.search.push(query.to_string());
    }
    let id = RowId::new(format!("{FTS_ROW}{}", hit.meta.id));
    session_item(state, &hit.meta, now, id, detail)
}

/// While renaming, the row under the cursor becomes an editable `Value` so
/// the base draws the edit box on it; every other row stays as built.
fn editing_row(state: &AppState, row: MenuRow, cursor: &RowId) -> MenuRow {
    match row {
        MenuRow::Item {
            id, label, detail, ..
        } if &id == cursor && find(state, session_of(&id)).is_some() => MenuRow::Value {
            id,
            label,
            value: String::new(),
            kind: ValueKind::Text,
            modified: false,
            detail,
        },
        other => other,
    }
}

/// One row: title on the left, `branch · age` on the right (§5.6). The
/// currently attached session wears the live mark.
fn session_row(state: &AppState, s: &SessionMeta, now: u64) -> MenuRow {
    session_item(state, s, now, RowId::new(s.id.as_str()), session_detail(s))
}

fn session_item(state: &AppState, s: &SessionMeta, now: u64, id: RowId, detail: Detail) -> MenuRow {
    let age = age_ago(s.updated_at_ms, now);
    let right = match &s.git_branch {
        Some(branch) => format!("{branch} · {age}"),
        None => age,
    };
    let current = state
        .meta
        .as_ref()
        .is_some_and(|m| m.id.as_str() == s.id.as_str());
    MenuRow::Item {
        id,
        mark: if current { Mark::Active } else { Mark::None },
        label: s.title(),
        right: Some(right),
        detail,
    }
}

/// The detail card (§5.6): id, path and branch, the session's lifetime as
/// its duration, model and mode, then the first prompt as the preview —
/// capped at [`PREVIEW_MAX_LINES`] lines, each cut on a char boundary.
fn session_detail(s: &SessionMeta) -> Detail {
    let mut lines = vec![
        field(&t!("tui-menu-field-id"), s.id.as_str()),
        field(&t!("tui-menu-field-path"), short_path(&s.cwd)),
    ];
    if let Some(branch) = &s.git_branch {
        lines.push(field(&t!("tui-menu-field-branch"), branch));
    }
    lines.push(field(
        &t!("tui-menu-field-duration"),
        format_duration_ms(s.updated_at_ms.saturating_sub(s.created_at_ms)),
    ));
    let model = s.model.to_string();
    let effort = s.effort.as_str();
    lines.push(field(
        &t!("tui-menu-field-model"),
        format!("{model} · {effort}"),
    ));
    let mode = match s.mode {
        Mode::Build => t!("tui-mode-name-build"),
        Mode::Auto => t!("tui-mode-name-auto"),
        Mode::Plan => t!("tui-mode-name-plan"),
        Mode::Bypass => t!("tui-mode-name-bypass"),
    };
    lines.push(field(&t!("tui-menu-field-mode"), mode));
    if s.zdr {
        lines.push(field("zdr", t!("common-on")));
    }
    if let Some(prompt) = &s.first_prompt {
        let mut preview = cap_lines(prompt, PREVIEW_MAX_LINES).into_iter();
        if let Some(first) = preview.next() {
            lines.push(field(&t!("tui-menu-field-first-prompt"), first));
            lines.extend(preview.map(DetailLine::Text));
        }
    }
    Detail {
        title: s.title(),
        lines,
        actions: Vec::new(),
        // The local filter finds a session by its id without the row
        // having to show it (§5.6: "by title and id").
        search: vec![s.id.as_str().to_string()],
    }
}

fn field(label: &str, value: impl Into<String>) -> DetailLine {
    DetailLine::Field {
        label: label.to_string(),
        value: value.into(),
    }
}

/// At most `max` lines of `text`: its own line breaks are kept, each line
/// is capped at [`PREVIEW_LINE_CHARS`] chars (`.chars()` — the cut lands on
/// a boundary, never mid-UTF-8), and a trailing `…` marks either cut.
fn cap_lines(text: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cut_off = false;
    for line in text.lines() {
        if out.len() == max {
            cut_off = true;
            break;
        }
        let shown: String = line.chars().take(PREVIEW_LINE_CHARS).collect();
        if shown.len() < line.len() {
            out.push(format!("{shown}…"));
        } else {
            out.push(shown);
        }
    }
    if cut_off
        && let Some(last) = out.last_mut()
        && !last.ends_with('…')
    {
        last.push('…');
    }
    out
}

/// Refresh-on-open — the first page of the default tab (this project);
/// `lists` turns the in-flight flag into the `loading…` badge (§8.2).
pub fn on_open(state: &mut AppState) -> Vec<Action> {
    let scope = Some(state.cwd());
    state.session_list.asked(scope.clone());
    vec![Action::Send(list_request(scope, None))]
}

/// A `ListSessions` page of `scope`.
pub(super) fn list_request(
    scope: Option<PathBuf>,
    before: Option<pled_harness_types::SessionCursor>,
) -> Request {
    Request::ListSessions {
        limit: LIST_LIMIT,
        cwd: scope,
        before,
    }
}
