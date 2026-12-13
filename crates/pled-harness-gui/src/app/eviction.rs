//! One-time loop-transport LRU process-eviction popup state, message formatting,
//! and persisted GUI dismissal flag (`<state_dir>/gui_prefs.json`).

use pled_harness_config::Paths;
use pled_harness_i18n::t;
use serde_json::Value;

use super::gui_prefs::{load_gui_pref, save_gui_pref};

#[cfg(test)]
#[path = "eviction_tests.rs"]
mod eviction_tests;

const EVICTION_DISMISSED_KEY: &str = "transport_eviction_notice_dismissed";

/// Payload surfaced to the GUI the first time [`pled_harness_types::Event::TransportEvicted`] arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvictionNotice {
    pub provider: String,
    pub cap: usize,
}

/// Pure state machine tracking whether the one-time eviction dialog has already been
/// shown this run or permanently dismissed in GUI prefs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvictionNoticeState {
    persisted_dismissed: bool,
    shown_this_run: bool,
}

impl EvictionNoticeState {
    /// Initializes state from the persisted dismissal flag.
    pub fn new(persisted_dismissed: bool) -> Self {
        Self {
            persisted_dismissed,
            shown_this_run: false,
        }
    }

    pub fn is_persisted_dismissed(&self) -> bool {
        self.persisted_dismissed
    }

    pub fn has_shown_this_run(&self) -> bool {
        self.shown_this_run
    }

    /// Records an incoming `TransportEvicted` event. Returns `Some(EvictionNotice)` only on
    /// the first eviction when not previously dismissed; later evictions return `None`.
    pub fn on_evicted(&mut self, provider: String, cap: usize) -> Option<EvictionNotice> {
        if self.persisted_dismissed || self.shown_this_run {
            return None;
        }
        self.shown_this_run = true;
        Some(EvictionNotice { provider, cap })
    }

    /// Records dialog dismissal. Returns `true` if `persisted_dismissed` flipped from
    /// `false` to `true` and should be saved to disk.
    pub fn dismiss(&mut self, dont_show_again: bool) -> bool {
        if dont_show_again && !self.persisted_dismissed {
            self.persisted_dismissed = true;
            true
        } else {
            false
        }
    }
}

/// Reads the persisted `transport_eviction_notice_dismissed` flag (`false` when missing/invalid).
pub fn load_eviction_notice_dismissed(paths: &Paths) -> bool {
    load_gui_pref(paths, EVICTION_DISMISSED_KEY)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Persists `transport_eviction_notice_dismissed` into `<paths.state_dir>/gui_prefs.json`
/// while preserving any other keys in the file.
pub fn save_eviction_notice_dismissed(paths: &Paths, dismissed: bool) -> std::io::Result<()> {
    save_gui_pref(paths, EVICTION_DISMISSED_KEY, Some(Value::Bool(dismissed)))
}

/// Human-readable CLI name used in the eviction popup text.
pub fn eviction_provider_label(provider: &str) -> &str {
    match provider.trim().to_ascii_lowercase().as_str() {
        "claude-sub" | "claude-code" => "Claude Code",
        "antigravity" | "agy" => "Antigravity",
        _ => provider,
    }
}

/// Formats the exact explanatory body for the one-time eviction dialog.
pub fn format_eviction_message(provider: &str, cap: usize) -> String {
    let label = eviction_provider_label(provider);
    t!("shell-eviction-message", cap = cap, label = label)
}

impl super::AppModel {
    /// Persists dismissal of the one-time loop-transport eviction dialog when requested.
    pub fn dismiss_eviction_notice(&mut self, dont_show_again: bool) {
        if self.eviction_state.dismiss(dont_show_again) {
            let paths = self.core.paths.clone();
            self.rt_handle.spawn_blocking(move || {
                if let Err(err) = save_eviction_notice_dismissed(&paths, true) {
                    log::warn!("failed to persist transport_eviction_notice_dismissed: {err}");
                }
            });
        }
    }
}
