//! Platform-aware rendering of shortcut labels. Labels are authored in the neutral
//! "Ctrl" form and mirror `secondary-` keybindings (Cmd on macOS, Ctrl elsewhere).

use std::borrow::Cow;

/// Translates one key token (`"Ctrl"`, `"Alt"`, `"Shift"`, anything else passes through)
/// for the given platform.
pub fn key_token(token: &str, mac: bool) -> Cow<'_, str> {
    if !mac {
        return Cow::Borrowed(token);
    }
    match token {
        "Ctrl" => Cow::Borrowed("⌘"),
        "Alt" => Cow::Borrowed("⌥"),
        "Shift" => Cow::Borrowed("⇧"),
        other => Cow::Borrowed(other),
    }
}

/// Translates a `+`-joined label such as `"Ctrl+Shift+C"`. On macOS modifiers become
/// glyphs joined without separators (`"⌘⇧C"`); elsewhere the label is returned unchanged.
pub fn platform_label(label: &str, mac: bool) -> Cow<'_, str> {
    if !mac {
        return Cow::Borrowed(label);
    }
    // A bare "+" key must not be split.
    if label == "+" {
        return Cow::Borrowed(label);
    }
    Cow::Owned(label.split('+').map(|t| key_token(t, true)).collect())
}

/// [`platform_label`] for the host OS.
pub fn host_label(label: &str) -> Cow<'_, str> {
    platform_label(label, cfg!(target_os = "macos"))
}

/// [`key_token`] for the host OS.
pub fn host_token(token: &str) -> Cow<'_, str> {
    key_token(token, cfg!(target_os = "macos"))
}

#[cfg(test)]
#[path = "key_label_tests.rs"]
mod key_label_tests;
