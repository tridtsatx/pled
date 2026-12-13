//! The Sessions level's own list and the message search, apart from
//! `AppState::sessions` — the all-projects list that attach refreshes, the
//! disk cache and the Shift Shift sessions source read, which a project tab
//! must never narrow. Here: the level's rows of one scope, the next page's
//! cursor, the armed delete and the search hits, plus folding replies.
//!
//! Requests go out from wants (`ui::menu::sessions::wants`, run on the
//! deferred pass after a key or a reply): each want remembers what it last
//! asked for, so a repeated loop pass sends nothing and a failed reply is not
//! re-asked in a loop. The search keeps one request in flight; keystrokes
//! made meanwhile collapse into the latest query, sent when the answer lands.
//! No timer is involved.

use std::path::{Path, PathBuf};

use pled_harness_i18n::t;
use pled_harness_types::state::ToastLevel;
use pled_harness_types::{
    BulkSessionFailure, BulkSessionOp, QUERY_MAX_CHARS, SESSION_SEARCH_MIN_CHARS,
    SNIPPET_MATCH_END, SNIPPET_MATCH_START, SessionCursor, SessionId, SessionMeta,
    SessionSearchHit,
};

#[cfg(test)]
#[path = "session_list_tests.rs"]
mod session_list_tests;

/// Sessions the level holds after paging: a page past this ends the paging,
/// so scrolling back years cannot grow the list without bound. The search
/// reaches older sessions anyway.
pub const MAX_LOADED: usize = 1_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionList {
    /// The level's rows: one scope's pages, newest first.
    pub rows: Vec<SessionMeta>,
    /// The scope `rows` hold: all projects (`None`) or the sessions created
    /// in one directory.
    pub scope: Option<PathBuf>,
    /// Cursor of the page after the held ones; `None` on the last page.
    pub next: Option<SessionCursor>,
    /// Scope of the level's last first-page request; only its answer fills
    /// `rows`, and a want fires only for a scope not asked for yet.
    pub requested: Option<Option<PathBuf>>,
    /// The session a second delete key press deletes; armed by the first.
    pub confirm_delete: Option<SessionId>,
    pub search: SessionSearch,
}

/// The message search: the last key asked for and the answer to it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionSearch {
    /// `(query, cwd)` of the last search sent.
    requested: Option<(String, Option<PathBuf>)>,
    /// A search is on its way; the next one waits for its answer.
    in_flight: bool,
    /// The query the held hits answer.
    query: String,
    pub hits: Vec<SessionSearchHit>,
    /// Why the last answer carries no hits, when it failed.
    pub failed: Option<String>,
}

impl SessionList {
    /// The level asked for the first page of `scope`.
    pub fn asked(&mut self, scope: Option<PathBuf>) {
        self.requested = Some(scope);
    }

    /// The connection dropped (reconnect, resync): whatever was asked and
    /// not answered is lost. The wants ask again for what is on screen —
    /// otherwise a search lost in a daemon restart would hold the one
    /// search slot forever.
    pub fn connection_lost(&mut self) {
        self.requested = None;
        self.search.in_flight = false;
        self.search.requested = None;
    }

    /// Fold one `Reply::Sessions` page into `rows`. A first page replaces
    /// them when it answers the level's latest first-page request (an older
    /// one of another scope answering late, or an attach refresh, does not);
    /// a later page appends only when it continues exactly the list held —
    /// same scope, the cursor the held list ended on — and the paging stops
    /// at [`MAX_LOADED`].
    pub fn apply_page(
        &mut self,
        page: Vec<SessionMeta>,
        cwd: Option<PathBuf>,
        before: Option<SessionCursor>,
        next: Option<SessionCursor>,
    ) {
        match before {
            None if self.requested.as_ref() != Some(&cwd) => return,
            None => {
                self.rows = page;
                self.scope = cwd;
            }
            Some(before) => {
                if self.scope != cwd || self.next.as_ref() != Some(&before) {
                    return;
                }
                for meta in page {
                    if !self.rows.iter().any(|r| r.id == meta.id) {
                        self.rows.push(meta);
                    }
                }
            }
        }
        self.rows.truncate(MAX_LOADED);
        self.next = next.filter(|_| self.rows.len() < MAX_LOADED);
    }

    /// Whether `rows` are the list of `scope`.
    pub fn holds(&self, scope: Option<&Path>) -> bool {
        self.requested.is_some() && self.scope.as_deref() == scope
    }

    /// A delete landed: the session leaves every list that shows it,
    /// `global` (`AppState::sessions`) included.
    pub fn remove(&mut self, global: &mut Vec<SessionMeta>, id: &SessionId) {
        global.retain(|s| &s.id != id);
        self.rows.retain(|s| &s.id != id);
        self.search.hits.retain(|h| &h.meta.id != id);
        if self.confirm_delete.as_ref() == Some(id) {
            self.confirm_delete = None;
        }
    }

    /// A rename landed: the stored meta replaces every held copy.
    pub fn replace(&mut self, global: &mut [SessionMeta], meta: &SessionMeta) {
        let held = global
            .iter_mut()
            .chain(self.rows.iter_mut())
            .chain(self.search.hits.iter_mut().map(|h| &mut h.meta));
        for row in held.filter(|r| r.id == meta.id) {
            *row = meta.clone();
        }
    }
}

impl SessionSearch {
    /// The query the held hits answer.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The search a surface wants for its live `query`: `Some((query, cwd))`
    /// to send when it is long enough, fits the wire cap, is not the one last
    /// sent, and no search is in flight. A query too short drops the held
    /// hits (and their memory) with the want; one over [`QUERY_MAX_CHARS`]
    /// (the filter line holds more) is never sent — the daemon would refuse
    /// it — and says so in `failed`.
    pub fn want(&mut self, query: &str, cwd: Option<PathBuf>) -> Option<(String, Option<PathBuf>)> {
        let query = query.trim();
        let chars = query.chars().count();
        if chars < SESSION_SEARCH_MIN_CHARS {
            self.clear();
            return None;
        }
        if chars > QUERY_MAX_CHARS {
            self.clear();
            self.query = query.to_string();
            self.failed = Some(t!("app-sessions-search-too-long", max = QUERY_MAX_CHARS));
            return None;
        }
        let key = (query.to_string(), cwd);
        if self.in_flight || self.requested.as_ref() == Some(&key) {
            return None;
        }
        self.requested = Some(key.clone());
        self.in_flight = true;
        Some(key)
    }

    /// Nothing on screen searches: forget the hits and the last request. A
    /// reply still on its way then lands on nothing; the in-flight marker
    /// stays until it does, so no second search goes out beside it.
    pub fn clear(&mut self) {
        *self = Self {
            in_flight: self.in_flight,
            ..Self::default()
        };
    }

    /// Fold a `Reply::SessionSearch` (each search gets one, a failed one
    /// too, which is what frees the slot for the next). `true` when the hits
    /// changed.
    pub fn apply(
        &mut self,
        query: String,
        cwd: Option<PathBuf>,
        hits: Vec<SessionSearchHit>,
        failed: Option<String>,
    ) -> bool {
        self.in_flight = false;
        let key = (query, cwd);
        if self.requested.as_ref() != Some(&key) {
            return false;
        }
        self.query = key.0;
        self.hits = hits;
        self.failed = failed;
        true
    }
}

/// One notice for a finished `BulkSessions`: how many went through and, when some
/// did not, the first reason. All refused reads as an error, a mix as a warning.
pub fn bulk_summary(
    op: BulkSessionOp,
    done: usize,
    failed: &[BulkSessionFailure],
) -> (ToastLevel, String) {
    let Some(first) = failed.first() else {
        let text = match op {
            BulkSessionOp::Archive => t!("app-sessions-bulk-archive-ok", done = done),
            BulkSessionOp::Delete => t!("app-sessions-bulk-delete-ok", done = done),
        };
        return (ToastLevel::Success, text);
    };
    let n = failed.len();
    if done == 0 {
        let text = match op {
            BulkSessionOp::Archive => {
                t!(
                    "app-sessions-bulk-archive-failed",
                    failed = n,
                    reason = &first.message
                )
            }
            BulkSessionOp::Delete => {
                t!(
                    "app-sessions-bulk-delete-failed",
                    failed = n,
                    reason = &first.message
                )
            }
        };
        return (ToastLevel::Error, text);
    }
    let text = match op {
        BulkSessionOp::Archive => t!(
            "app-sessions-bulk-archive-mixed",
            done = done,
            failed = n,
            reason = &first.message
        ),
        BulkSessionOp::Delete => t!(
            "app-sessions-bulk-delete-mixed",
            done = done,
            failed = n,
            reason = &first.message
        ),
    };
    (ToastLevel::Warn, text)
}

/// An excerpt without its match markers — the text shown, filtered and
/// fuzzy-matched.
pub fn plain_snippet(snippet: &str) -> String {
    snippet
        .chars()
        .filter(|c| *c != SNIPPET_MATCH_START && *c != SNIPPET_MATCH_END)
        .collect()
}
