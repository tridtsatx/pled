//! The main window's title: the product name and, as in some games, a line picked at random
//! each time the app starts. Docks and window lists show it; `APP_ID` ties the window to the
//! `pled.desktop` launcher entry.

use gpui::Window;
use pled_harness_i18n::{key, t, tr};

use crate::overlays::sessions::SessionStatus;

/// Wayland app_id / X11 WM_CLASS: the launcher entry's file name (`pled.desktop`).
pub const APP_ID: &str = "pled";

pub const PRODUCT: &str = "Pled Harness";

/// Maximum length (in Unicode scalar values) for a session title inside the OS window title.
pub const MAX_SESSION_TITLE_CHARS: usize = 64;

/// Maximum length (in Unicode scalar values) for the complete OS window title.
pub const MAX_WINDOW_TITLE_CHARS: usize = 120;

/// Status marker shown in the live OS window title when `ui.live_window_title` is enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowTitleStatus {
    Idle,
    Running,
    NeedsAttention,
    Failed,
}

impl From<SessionStatus> for WindowTitleStatus {
    fn from(status: SessionStatus) -> Self {
        match status {
            SessionStatus::Idle => Self::Idle,
            SessionStatus::Running => Self::Running,
            SessionStatus::WaitingForInput => Self::NeedsAttention,
            SessionStatus::Failed => Self::Failed,
        }
    }
}

/// Fluent keys of the lines that follow the product name, one picked per launch. The pool
/// size is the contract the tests check; the text lives only in the locale files.
const LINE_KEYS: &[&str] = &[
    key!("shell-window-line-0"),
    key!("shell-window-line-1"),
    key!("shell-window-line-2"),
    key!("shell-window-line-3"),
    key!("shell-window-line-4"),
    key!("shell-window-line-5"),
    key!("shell-window-line-6"),
    key!("shell-window-line-7"),
    key!("shell-window-line-8"),
    key!("shell-window-line-9"),
    key!("shell-window-line-10"),
    key!("shell-window-line-11"),
    key!("shell-window-line-12"),
    key!("shell-window-line-13"),
    key!("shell-window-line-14"),
    key!("shell-window-line-15"),
];

/// How many lines the pool holds.
pub const LINE_COUNT: usize = LINE_KEYS.len();

/// `Pled Harness: <line>`, the line chosen by `seed` (callers pass anything that varies per
/// launch; the clock is enough, this is no security boundary).
pub fn title(seed: u64) -> String {
    let line = tr(LINE_KEYS[(seed % LINE_KEYS.len() as u64) as usize]);
    format!("{PRODUCT}: {line}")
}

/// The title of a window that drives the remote host `name`: which machine it acts on comes
/// first, so docks and window lists tell it from a local window.
pub fn remote_title(name: &str) -> String {
    t!("shell-window-title-remote", name = name, product = PRODUCT)
}

/// [`title`] seeded from the clock.
pub fn launch_title() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    title(nanos)
}

/// Collapses ASCII control characters and newlines into single spaces, trims whitespace, and
/// caps the result to `max_chars` Unicode scalar values (appending `…` when truncated).
pub(crate) fn truncate_chars(input: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut normalized = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !prev_space {
                normalized.push(' ');
                prev_space = true;
            }
        } else {
            normalized.push(ch);
            prev_space = false;
        }
    }
    let trimmed = normalized.trim_end();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    if max_chars == 1 {
        return "…".to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// Computes the live OS window title when `enabled` (`ui.live_window_title`, default `false`).
/// Falls back to `base_title` when disabled or when no non-empty session title is active.
pub fn format_live_title(
    enabled: bool,
    base_title: &str,
    session_title: Option<&str>,
    status: WindowTitleStatus,
    remote_name: Option<&str>,
) -> String {
    if !enabled {
        return base_title.to_owned();
    }
    let Some(raw_session) = session_title else {
        return base_title.to_owned();
    };
    let session = truncate_chars(raw_session, MAX_SESSION_TITLE_CHARS);
    if session.is_empty() {
        return base_title.to_owned();
    }
    let marker = match status {
        WindowTitleStatus::Idle => "",
        WindowTitleStatus::Running => "● ",
        WindowTitleStatus::NeedsAttention => "! ",
        WindowTitleStatus::Failed => "× ",
    };
    let remote = remote_name
        .map(|name| truncate_chars(name, MAX_SESSION_TITLE_CHARS))
        .filter(|name| !name.is_empty());
    let body = match remote {
        Some(name) => t!(
            "shell-window-title-live-remote",
            session = session,
            name = name,
            product = PRODUCT
        ),
        None => t!(
            "shell-window-title-live",
            session = session,
            product = PRODUCT
        ),
    };
    truncate_chars(&format!("{marker}{body}"), MAX_WINDOW_TITLE_CHARS)
}

/// Updates `window`'s OS title only when `next_title` differs from `last_applied`.
/// Returns `true` when the platform title was updated.
pub fn apply_window_title(
    window: &mut Window,
    last_applied: &mut String,
    next_title: &str,
) -> bool {
    if last_applied == next_title {
        return false;
    }
    window.set_window_title(next_title);
    last_applied.clear();
    last_applied.push_str(next_title);
    true
}

#[cfg(test)]
#[path = "window_title_tests.rs"]
mod window_title_tests;
