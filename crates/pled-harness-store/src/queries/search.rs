//! Full-text session search over `messages_fts` (`Request::SearchSessions`):
//! one hit per session, the session's best-ranked message as the excerpt.

use std::collections::HashSet;
use std::path::Path;

use pled_harness_types::{
    MAX_SESSION_SEARCH_HITS, SESSION_SEARCH_MIN_CHARS, SESSION_SNIPPET_MAX_CHARS, SessionId,
    SessionSearchHit,
};
use rusqlite::{Connection, OptionalExtension, params};

use super::session::get_session;
use crate::StoreError;

#[cfg(test)]
#[path = "search_tests.rs"]
mod search_tests;

/// Ranked message rows read while collecting distinct sessions: a session
/// with thousands of matching messages fills this before the rest are seen.
/// It bounds the rows read after ranking, not the ranking: FTS5 scores every
/// match before `ORDER BY rank LIMIT` returns its first row. What bounds that
/// is the time budget of the read-only connection the search runs on
/// (`Store::search_sessions`, `SEARCH_BUDGET`).
const SCAN_CAP: u32 = 2_000;

/// The user's text as an FTS5 query: every whitespace-separated word becomes a
/// quoted prefix term (`"soc"*`), all of them required. Quoting turns FTS5
/// syntax (`"`, `-`, `:`, `^`, `NEAR`, `OR`) into plain words, so no input is a
/// syntax error. `None` when no word is left.
pub(crate) fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split_whitespace()
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Sessions whose visible messages match `query`, best match first, at most
/// `limit` of them (`0` → [`MAX_SESSION_SEARCH_HITS`]); `cwd` keeps the
/// sessions created there. A query under [`SESSION_SEARCH_MIN_CHARS`] finds
/// nothing — whatever the client checked.
pub fn search_sessions(
    conn: &Connection,
    query: &str,
    cwd: Option<&Path>,
    limit: u32,
) -> Result<Vec<SessionSearchHit>, StoreError> {
    if query.trim().chars().count() < SESSION_SEARCH_MIN_CHARS {
        return Ok(Vec::new());
    }
    let Some(fts) = fts_query(query) else {
        return Ok(Vec::new());
    };
    let limit = match limit {
        0 => MAX_SESSION_SEARCH_HITS,
        n => n.min(MAX_SESSION_SEARCH_HITS),
    } as usize;
    let cwd = cwd.map(|c| c.to_string_lossy().into_owned());

    let mut best: Vec<(SessionId, i64)> = Vec::new();
    {
        let mut stmt = conn.prepare_cached(
            r#"
            SELECT m.session_id, m.id
            FROM messages_fts
            JOIN messages m ON m.id = messages_fts.rowid
            WHERE messages_fts MATCH ?1
              AND m.hidden = 0
              AND (?2 IS NULL OR m.session_id IN (SELECT id FROM sessions WHERE cwd = ?2))
            ORDER BY rank
            LIMIT ?3;
            "#,
        )?;
        let mut rows = stmt.query(params![fts, cwd, SCAN_CAP])?;
        let mut seen: HashSet<String> = HashSet::new();
        while let Some(row) = rows.next()? {
            let session: String = row.get(0)?;
            let message: i64 = row.get(1)?;
            if seen.insert(session.clone()) {
                best.push((SessionId::new(session), message));
                if best.len() == limit {
                    break;
                }
            }
        }
    }

    let mut snippet_stmt = conn.prepare_cached(
        "SELECT snippet(messages_fts, 0, char(1), char(2), '…', 12) FROM messages_fts
         WHERE messages_fts MATCH ?1 AND rowid = ?2;",
    )?;
    let mut hits = Vec::with_capacity(best.len());
    for (session, message) in best {
        // Deleted between the two reads: nothing to show for it.
        let Some(meta) = get_session(conn, &session)? else {
            continue;
        };
        let raw: Option<String> = snippet_stmt
            .query_row(params![fts, message], |row| row.get(0))
            .optional()?;
        hits.push(SessionSearchHit {
            meta,
            snippet: one_line(raw.as_deref().unwrap_or("")),
        });
    }
    Ok(hits)
}

/// Whitespace runs (line breaks included) folded to one space, capped at
/// [`SESSION_SNIPPET_MAX_CHARS`] with a trailing `…`.
fn one_line(text: &str) -> String {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if folded.chars().count() <= SESSION_SNIPPET_MAX_CHARS {
        return folded;
    }
    let mut cut: String = folded
        .chars()
        .take(SESSION_SNIPPET_MAX_CHARS.saturating_sub(1))
        .collect();
    cut.push('…');
    cut
}
