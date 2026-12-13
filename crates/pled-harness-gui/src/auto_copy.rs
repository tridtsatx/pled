//! Copy-on-select: whether a finished mouse selection is copied to the clipboard by itself
//! (`ui.auto_copy`, shared with the TUI, default on).
//!
//! The flag is a GPUI global the shell refreshes whenever the config changes, so selectable
//! views read it without holding the config themselves.

use gpui::{App, ClipboardItem, Global};

#[cfg(test)]
#[path = "auto_copy_tests.rs"]
mod auto_copy_tests;

/// Current `ui.auto_copy` value.
#[derive(Clone, Copy, Debug)]
pub struct AutoCopy(pub bool);

impl Global for AutoCopy {}

/// Sets the flag (startup and after every config reload).
pub fn set(enabled: bool, cx: &mut App) {
    cx.set_global(AutoCopy(enabled));
}

/// Whether finished selections are copied; on until the config says otherwise.
pub fn enabled(cx: &App) -> bool {
    cx.try_global::<AutoCopy>().is_none_or(|flag| flag.0)
}

/// The clipboard text for a finished selection: `None` when copying is off or nothing is selected.
pub fn text_to_copy(enabled: bool, selected: Option<String>) -> Option<String> {
    selected.filter(|text| enabled && !text.is_empty())
}

/// Copies a finished selection: the clipboard when auto-copy is on, and the primary selection
/// on Linux/FreeBSD either way (middle-click paste is that platform's selection contract).
pub fn copy_finished_selection(selected: Option<String>, cx: &mut App) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if let Some(text) = selected.as_ref().filter(|text| !text.is_empty()) {
        cx.write_to_primary(ClipboardItem::new_string(text.clone()));
    }
    if let Some(text) = text_to_copy(enabled(cx), selected) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}
