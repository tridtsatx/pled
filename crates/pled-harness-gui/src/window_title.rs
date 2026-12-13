//! The main window's title: the product name and, as in some games, a line picked at random
//! each time the app starts. Docks and window lists show it; `APP_ID` ties the window to the
//! `pled.desktop` launcher entry.

use pled_harness_i18n::{key, t, tr};

/// Wayland app_id / X11 WM_CLASS: the launcher entry's file name (`pled.desktop`).
pub const APP_ID: &str = "pled";

pub const PRODUCT: &str = "Pled Harness";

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

#[cfg(test)]
#[path = "window_title_tests.rs"]
mod window_title_tests;
