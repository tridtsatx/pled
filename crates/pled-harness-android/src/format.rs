//! Display helpers: relative times, short paths, clipping, and where a new session starts.

use std::path::{Path, PathBuf};

use pled_harness_types::SessionMeta;

#[cfg(test)]
#[path = "format_tests.rs"]
mod format_tests;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
const DAY_MS: u64 = 24 * HOUR_MS;
const TWO_DAYS_MS: u64 = 2 * DAY_MS;

/// "just now", "5 min ago", "3 h ago", "yesterday", "4 d ago", "2 mo ago".
pub fn relative_time(now_ms: u64, then_ms: u64) -> String {
    let age = now_ms.saturating_sub(then_ms);
    match age {
        0..MINUTE_MS => "just now".to_string(),
        MINUTE_MS..HOUR_MS => format!("{} min ago", age / MINUTE_MS),
        HOUR_MS..DAY_MS => format!("{} h ago", age / HOUR_MS),
        DAY_MS..TWO_DAYS_MS => "yesterday".to_string(),
        _ if age < 30 * DAY_MS => format!("{} d ago", age / DAY_MS),
        _ => format!("{} mo ago", age / (30 * DAY_MS)),
    }
}

/// The last two components of a path, `…/zed/codeapp`; a short path is shown whole.
pub fn short_path(path: &Path) -> String {
    let parts: Vec<_> = path
        .components()
        .filter_map(|part| match part {
            std::path::Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        })
        .collect();
    match parts.as_slice() {
        [] => path.display().to_string(),
        [only] => format!("/{only}"),
        [parent, last] => format!("/{parent}/{last}"),
        [.., parent, last] => format!("…/{parent}/{last}"),
    }
}

/// The directory a new session starts in: the one of the most recently updated session.
pub fn new_session_cwd(sessions: &[SessionMeta]) -> Option<PathBuf> {
    sessions
        .iter()
        .max_by_key(|meta| meta.updated_at_ms)
        .map(|meta| meta.cwd.clone())
}

/// What `clip` kept of a text.
#[derive(Debug, PartialEq, Eq)]
pub struct Clip<'a> {
    pub text: &'a str,
    /// Lines (rounded up) that were left out; 0 when the text fits.
    pub hidden_lines: usize,
}

/// The head of `text`: at most `max_lines` lines and `max_chars` characters.
pub fn clip(text: &str, max_lines: usize, max_chars: usize) -> Clip<'_> {
    let mut lines = 0;
    let mut end = text.len();
    for (chars, (index, ch)) in text.char_indices().enumerate() {
        if chars == max_chars || (ch == '\n' && lines + 1 == max_lines) {
            end = index;
            break;
        }
        if ch == '\n' {
            lines += 1;
        }
    }
    let kept = &text[..end];
    let hidden = text[end..].trim_start_matches('\n');
    let hidden_lines = if hidden.is_empty() {
        0
    } else {
        hidden.lines().count().max(1)
    };
    Clip {
        text: kept.trim_end_matches('\n'),
        hidden_lines,
    }
}

/// Keeps the last `max_chars` characters of `text`.
pub fn keep_tail(text: &mut String, max_chars: usize) {
    let count = text.chars().count();
    if count > max_chars
        && let Some((start, _)) = text.char_indices().nth(count - max_chars)
    {
        text.drain(..start);
    }
}
